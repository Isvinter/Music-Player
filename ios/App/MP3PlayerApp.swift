import SwiftUI

@main
struct MP3PlayerApp: App {
    @State private var startup = Startup()

    var body: some Scene {
        WindowGroup {
            Group {
                switch startup.result {
                case .success(let model):
                    RootView().environment(model)
                case .failure(let error):
                    ContentUnavailableView(
                        "Start nicht möglich",
                        systemImage: "exclamationmark.triangle",
                        description: Text(Wording.text(for: error))
                    )
                }
            }
            .preferredColorScheme(.dark)
            .tint(Theme.accent)
        }
    }
}

/// Opens the library once; fails for example when the storage is full.
@MainActor
private final class Startup {
    let result: Result<PlayerModel, Error>

    init() {
        #if DEBUG
        if let test = Self.uiTestModel() {
            result = test
            return
        }
        #endif
        result = Result { try PlayerModel(folders: .standard()) }
    }

    #if DEBUG
    /// For UI tests: starts with empty data and one playlist holding the
    /// files named in UITEST_IMPORT, because tests cannot drive the
    /// system's file picker reliably.
    private static func uiTestModel() -> Result<PlayerModel, Error>? {
        guard let files = ProcessInfo.processInfo.environment["UITEST_IMPORT"] else { return nil }
        return Result {
            let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
            let model = try PlayerModel(
                folders: Folders(
                    documents: root.appending(path: "Documents"), data: root.appending(path: "Data")))
            model.createPlaylist(named: "Test")
            let playlist = model.playlists[0].id
            let items = files.split(separator: ":").map { path in
                let url = URL(filePath: String(path))
                return ImportItem(url: url, isFolder: false, root: url.deletingLastPathComponent())
            }
            model.startImport(items, to: .playlist(id: playlist))
            return model
        }
    }
    #endif
}
