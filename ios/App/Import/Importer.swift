import Foundation

struct ImportProgress: Equatable, Sendable {
    var done = 0
    var total = 0
}

struct ImportSummary {
    var added = 0
    var skipped = 0
    /// Were already in their playlist.
    var present = 0
    var playlists = 0
    var cancelled = false
    /// Set if the import ended early, e.g. because the storage is full.
    var stoppedBy: Error?
}

struct NotEnoughSpace: Error, Equatable {
    let needed: Int64
    let available: Int64
}

/// Copies MP3 files into the app's music folder and adds them to playlists.
/// Blocks, so it belongs on a background thread.
struct Importer {
    let folders: Folders
    /// Free storage in bytes; replaced in tests.
    var availableSpace: () -> Int64?
    var isCancelled: () -> Bool = { false }

    /// Stays free for the system and the app's own files.
    private static let reserve: Int64 = 500_000_000
    /// How many files are added to a playlist at once. Every time, all
    /// playlists are saved.
    private static let batch = 25

    private let manager = FileManager.default

    init(folders: Folders) {
        self.folders = folders
        availableSpace = {
            try? folders.documents
                .resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
                .volumeAvailableCapacityForImportantUsage
        }
    }

    /// `add` puts files into the playlist of a group.
    func run(
        _ groups: [ImportGroup],
        onProgress: (ImportProgress) -> Void = { _ in },
        add: (ImportGroup, [String]) throws -> AddResult
    ) -> ImportSummary {
        var progress = ImportProgress(total: groups.reduce(0) { $0 + $1.files.count })
        var summary = ImportSummary()
        onProgress(progress)
        do {
            try checkSpace(for: groups)
            for group in groups {
                let before = summary.added
                defer { if summary.added > before { summary.playlists += 1 } }
                if isCancelled() { break }
                var rest = group.files[...]
                while !rest.isEmpty {
                    try importBatch(
                        rest.prefix(Self.batch), of: group, add: add, summary: &summary
                    ) {
                        progress.done += 1
                        onProgress(progress)
                    }
                    if isCancelled() { break }
                    rest = rest.dropFirst(Self.batch)
                }
            }
        } catch {
            summary.stoppedBy = error
        }
        summary.cancelled = isCancelled()
        return summary
    }

    /// Throws only what would make every following file fail as well.
    private func importBatch(
        _ files: ArraySlice<ImportFile>, of group: ImportGroup,
        add: (ImportGroup, [String]) throws -> AddResult,
        summary: inout ImportSummary, onFile: () -> Void
    ) throws {
        var ready: [String] = []
        var copies: Set<String> = []
        var stop: Error?
        for file in files {
            if isCancelled() { break }
            do {
                let (path, isNew) = try provide(file)
                ready.append(path)
                if isNew { copies.insert(path) }
            } catch where Self.isStorageFull(error) {
                stop = error
                break
            } catch {
                summary.skipped += 1
            }
            onFile()
        }
        // What was copied is added even if the import ends here.
        if !ready.isEmpty {
            do {
                let result = try add(group, ready)
                let skipped = result.skipped.count
                summary.added += Int(result.added)
                summary.skipped += skipped
                summary.present += ready.count - Int(result.added) - skipped
                result.skipped.filter(copies.contains).forEach(remove)
            } catch {
                copies.forEach(remove)
                throw stop ?? error
            }
        }
        if let stop { throw stop }
    }

    private func remove(_ path: String) {
        try? manager.removeItem(atPath: path)
        folders.removeEmptyFolders(above: URL(filePath: path))
    }

    private func checkSpace(for groups: [ImportGroup]) throws {
        guard let available = availableSpace() else { return }
        var needed: Int64 = 0
        for file in groups.lazy.flatMap(\.files) {
            if isCancelled() { return }
            if !isInDocuments(file.url), !isUnchanged(file.url, target(for: file)) {
                needed += Int64(size(of: file.url) ?? 0)
            }
        }
        if needed > 0, needed + Self.reserve > available {
            throw NotEnoughSpace(needed: needed, available: max(0, available - Self.reserve))
        }
    }

    /// The file inside the app, copied there if necessary.
    private func provide(_ file: ImportFile) throws -> (path: String, isNew: Bool) {
        if isInDocuments(file.url) { return (file.url.path, false) }
        let wanted = target(for: file)
        // Spares reading the file again when an import is continued.
        if isUnchanged(file.url, wanted) { return (wanted.path, false) }

        let folder = wanted.deletingLastPathComponent()
        try manager.createDirectory(at: folder, withIntermediateDirectories: true)
        // Copied under a temporary name first, so that an interrupted
        // import never leaves half a track behind under its real name.
        let temporary = folders.music.appending(path: ".import-\(UUID().uuidString)")
        defer { try? manager.removeItem(at: temporary) }
        do {
            try coordinatedCopy(from: file.url, to: temporary)
        } catch {
            folders.removeEmptyFolders(above: wanted)
            throw error
        }

        let name = wanted.deletingPathExtension().lastPathComponent
        var target = wanted
        var number = 1
        while manager.fileExists(atPath: target.path) {
            if manager.contentsEqual(atPath: temporary.path, andPath: target.path) {
                return (target.path, false)
            }
            number += 1
            target = folder.appending(path: "\(name) \(number).mp3")
        }
        try manager.moveItem(at: temporary, to: target)
        return (target.path, true)
    }

    private func target(for file: ImportFile) -> URL {
        file.path.reduce(folders.music) { $0.appending(path: $1) }
    }

    private func isUnchanged(_ source: URL, _ copy: URL) -> Bool {
        guard let copied = try? manager.attributesOfItem(atPath: copy.path),
            let original = try? manager.attributesOfItem(atPath: source.path),
            let date = original[.modificationDate] as? Date
        else { return false }
        return original[.size] as? Int == copied[.size] as? Int
            && date == copied[.modificationDate] as? Date
    }

    private func size(of file: URL) -> Int? {
        try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize
    }

    private func isInDocuments(_ file: URL) -> Bool {
        // iOS reports its folders both as /var/… and /private/var/….
        let root = folders.documents.resolvingSymlinksInPath().path
        return file.resolvingSymlinksInPath().path.hasPrefix(root + "/")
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

    private static func isStorageFull(_ error: Error) -> Bool {
        if let error = error as? CocoaError, error.code == .fileWriteOutOfSpace { return true }
        let underlying = (error as NSError).userInfo[NSUnderlyingErrorKey] as? NSError
        return [error as NSError, underlying].contains {
            $0?.domain == NSPOSIXErrorDomain && $0?.code == Int(ENOSPC)
        }
    }
}
