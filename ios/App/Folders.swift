import Foundation

/// Where the app keeps its files.
struct Folders: Sendable {
    /// Visible in the Files app.
    let documents: URL
    /// Playlists, stations and settings.
    let data: URL

    /// Imported tracks.
    var music: URL { documents.appending(path: "Musik", directoryHint: .isDirectory) }

    /// Removes the folders `file` was in, up to the music folder, as far as
    /// they are empty.
    func removeEmptyFolders(above file: URL) {
        let root = music.resolvingSymlinksInPath().path + "/"
        var folder = file.deletingLastPathComponent().resolvingSymlinksInPath()
        // rmdir refuses folders that are not empty.
        while folder.path.hasPrefix(root), rmdir(folder.path) == 0 {
            folder.deleteLastPathComponent()
        }
    }

    static func standard() throws -> Folders {
        let manager = FileManager.default
        let folders = Folders(
            documents: try manager.url(
                for: .documentDirectory, in: .userDomainMask, appropriateFor: nil, create: true),
            data: try manager.url(
                for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil,
                create: true)
        )
        // Created early, so that the folder shows up in the Files app.
        try manager.createDirectory(at: folders.music, withIntermediateDirectories: true)
        return folders
    }
}
