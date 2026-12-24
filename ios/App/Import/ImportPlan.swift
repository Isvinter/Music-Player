import Foundation

/// A file or folder chosen for import.
struct ImportItem: Hashable, Sendable {
    let url: URL
    let isFolder: Bool
    /// The shared folder it was found in. The path below it (usually
    /// artist and album) names playlists and copies.
    let root: URL
    /// Names playlists of files directly in the root.
    let rootName: String

    init(url: URL, isFolder: Bool, root: URL, rootName: String? = nil) {
        self.url = url
        self.isFolder = isFolder
        self.root = root
        self.rootName = rootName ?? root.visibleName ?? "Importiert"
    }
}

extension URL {
    /// The folder's name as the Files app shows it. `nil` for the folder of
    /// another app: that is always called "Documents", and iOS does not
    /// tell which app it belongs to.
    var visibleName: String? {
        switch lastPathComponent {
        case "Documents" where path.contains("/Containers/Data/Application/"): nil
        case "File Provider Storage": "Auf meinem iPhone"
        case "com~apple~CloudDocs": "iCloud Drive"
        default: lastPathComponent
        }
    }
}

enum ImportTarget: Hashable, Sendable {
    /// Everything into one existing playlist.
    case playlist(id: String)
    /// One playlist for every album folder.
    case perAlbum
    /// One playlist for every chosen folder.
    case perSelection
}

struct ImportFile: Equatable, Sendable {
    let url: URL
    /// Folders below the root and the file name.
    let path: [String]
}

/// Files that end up in the same playlist.
struct ImportGroup: Equatable, Sendable {
    /// `nil` stands for the playlist of the target.
    let playlist: String?
    var files: [ImportFile]
}

enum ImportPlan {
    /// Searches the chosen folders for MP3 files and sorts these into
    /// playlists. Slow for large folders.
    static func groups(
        for items: [ImportItem], target: ImportTarget, isCancelled: () -> Bool = { false }
    ) -> [ImportGroup] {
        var groups: [ImportGroup] = []
        var indices: [String?: Int] = [:]
        for item in items {
            for file in files(in: item, isCancelled: isCancelled) {
                let name: String?
                switch target {
                case .playlist: name = nil
                case .perSelection where item.isFolder:
                    name = playlistName(folders: path(of: item.url, below: item.root), rootName: item.rootName)
                case .perAlbum, .perSelection:
                    name = playlistName(folders: albumFolders(file.path.dropLast()), rootName: item.rootName)
                }
                if let index = indices[name] {
                    groups[index].files.append(file)
                } else {
                    indices[name] = groups.count
                    groups.append(ImportGroup(playlist: name, files: [file]))
                }
            }
        }
        return groups
    }

    static func isMP3(_ url: URL) -> Bool {
        url.pathExtension.lowercased() == "mp3"
    }

    private static func files(in item: ImportItem, isCancelled: () -> Bool) -> [ImportFile] {
        guard item.isFolder else {
            return [ImportFile(url: item.url, path: path(of: item.url, below: item.root))]
        }
        guard
            let enumerator = FileManager.default.enumerator(
                at: item.url, includingPropertiesForKeys: nil, options: .skipsHiddenFiles)
        else { return [] }
        var found: [ImportFile] = []
        for case let url as URL in enumerator {
            if isCancelled() { return [] }
            if isMP3(url) {
                found.append(ImportFile(url: url, path: path(of: url, below: item.root)))
            }
        }
        return found.sorted { inOrder($0.path, $1.path) }
    }

    /// Compares folder by folder, with numbers in natural order.
    private static func inOrder(_ first: [String], _ second: [String]) -> Bool {
        for (a, b) in zip(first, second) where a != b {
            let order = a.localizedStandardCompare(b)
            return order == .orderedSame ? a < b : order == .orderedAscending
        }
        return first.count < second.count
    }

    private static func path(of url: URL, below root: URL) -> [String] {
        // iOS reports its folders both as /var/… and /private/var/….
        let all = url.resolvingSymlinksInPath().pathComponents
        let base = root.resolvingSymlinksInPath().pathComponents
        guard all.count > base.count, all.starts(with: base) else {
            return all == base ? [] : [url.lastPathComponent]
        }
        return Array(all.dropFirst(base.count))
    }

    /// The parts of a multi-disc album belong together: "Album/CD 1" is
    /// "Album".
    private static func albumFolders(_ folders: ArraySlice<String>) -> [String] {
        let isDisc =
            folders.last?.range(
                of: #"^(cd|dis[ck]|dvd)[ _-]*\d+\b"#,
                options: [.regularExpression, .caseInsensitive]) != nil
        return Array(isDisc && folders.count > 1 ? folders.dropLast() : folders)
    }

    /// "Artist – Album" from the last two folders.
    private static func playlistName(folders: [String], rootName: String) -> String {
        folders.isEmpty ? rootName : folders.suffix(2).joined(separator: " – ")
    }
}
