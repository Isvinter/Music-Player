import Foundation

struct ImportProgress: Equatable, Sendable {
    var done = 0
    var total = 0
}

struct ImportSummary {
    var added = 0
    var skipped = 0
    /// Set if the import ended early, e.g. because the storage is full.
    var stoppedBy: Error?
}

/// Copies MP3 files into the app's music folder and adds them to a
/// playlist. Blocks, so it belongs on a background thread.
struct Importer {
    let folders: Folders
    /// Adds files to the playlist, see `Library.addTracks`.
    let add: ([String]) throws -> AddResult

    private let manager = FileManager.default

    init(folders: Folders, add: @escaping ([String]) throws -> AddResult) {
        self.folders = folders
        self.add = add
    }

    /// `picked` are files or folders; folders are searched recursively.
    func run(_ picked: [URL], onProgress: (ImportProgress) -> Void = { _ in }) -> ImportSummary {
        // Files outside the app are only readable between these calls.
        let accessed = picked.filter { $0.startAccessingSecurityScopedResource() }
        defer { accessed.forEach { $0.stopAccessingSecurityScopedResource() } }

        let files = picked.flatMap(mp3Files)
        var progress = ImportProgress(total: files.count)
        var summary = ImportSummary()
        onProgress(progress)
        for file in files {
            do {
                if try importFile(file) {
                    summary.added += 1
                } else {
                    summary.skipped += 1
                }
            } catch let error where Self.stopsImport(error) {
                summary.stoppedBy = error
                break
            } catch {
                summary.skipped += 1
            }
            progress.done += 1
            onProgress(progress)
        }
        return summary
    }

    /// Returns whether the file was playable.
    private func importFile(_ file: URL) throws -> Bool {
        if isInDocuments(file) {
            return try add([file.path]).added > 0
        }
        let (copy, isNew) = try copyToMusic(file)
        do {
            let playable = try add([copy.path]).added > 0
            if !playable && isNew { try? manager.removeItem(at: copy) }
            return playable
        } catch {
            if isNew { try? manager.removeItem(at: copy) }
            throw error
        }
    }

    private func mp3Files(at url: URL) -> [URL] {
        var isDirectory: ObjCBool = false
        guard manager.fileExists(atPath: url.path, isDirectory: &isDirectory),
            isDirectory.boolValue
        else { return [url] }
        let found = manager.enumerator(
            at: url, includingPropertiesForKeys: nil, options: .skipsHiddenFiles)
        return (found?.compactMap { $0 as? URL } ?? [])
            .filter { $0.pathExtension.lowercased() == "mp3" }
            .sorted { $0.path.localizedStandardCompare($1.path) == .orderedAscending }
    }

    private func isInDocuments(_ file: URL) -> Bool {
        // iOS reports its folders both as /var/… and /private/var/….
        let root = folders.documents.resolvingSymlinksInPath().path
        return file.resolvingSymlinksInPath().path.hasPrefix(root + "/")
    }

    /// Copies `file`, reusing an identical copy from an earlier import.
    private func copyToMusic(_ file: URL) throws -> (copy: URL, isNew: Bool) {
        try manager.createDirectory(at: folders.music, withIntermediateDirectories: true)
        // Copied under a temporary name first, so that an interrupted
        // import never leaves half a track behind under its real name.
        let temporary = folders.music.appending(path: ".import-\(UUID().uuidString)")
        defer { try? manager.removeItem(at: temporary) }
        try coordinatedCopy(from: file, to: temporary)

        let name = file.deletingPathExtension().lastPathComponent
        var number = 1
        while true {
            let suffix = number == 1 ? "" : " \(number)"
            let target = folders.music.appending(path: "\(name)\(suffix).mp3")
            if !manager.fileExists(atPath: target.path) {
                try manager.moveItem(at: temporary, to: target)
                return (target, true)
            }
            if manager.contentsEqual(atPath: temporary.path, andPath: target.path) {
                return (target, false)
            }
            number += 1
        }
    }

    /// Downloads the file first if it only exists in iCloud.
    private func coordinatedCopy(from source: URL, to target: URL) throws {
        var coordinationError: NSError?
        var copyError: Error?
        NSFileCoordinator().coordinate(readingItemAt: source, error: &coordinationError) { url in
            do { try manager.copyItem(at: url, to: target) } catch { copyError = error }
        }
        if let error = copyError ?? coordinationError { throw error }
    }

    /// Whether every following file would fail as well.
    private static func stopsImport(_ error: Error) -> Bool {
        if error is AppError { return true }
        if let error = error as? CocoaError, error.code == .fileWriteOutOfSpace { return true }
        let underlying = (error as NSError).userInfo[NSUnderlyingErrorKey] as? NSError
        return [error as NSError, underlying].contains {
            $0?.domain == NSPOSIXErrorDomain && $0?.code == Int(ENOSPC)
        }
    }
}
