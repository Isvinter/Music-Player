import SwiftUI

struct PlaylistsView: View {
    @Environment(PlayerModel.self) private var model
    @State private var path: [String] = []
    @State private var naming: Naming?
    @State private var name = ""
    @State private var search = ""
    @State private var showsBrowser = false
    @State private var deleting: PlaylistInfo?

    private enum Naming {
        case new
        case rename(String)
    }

    var body: some View {
        NavigationStack(path: $path) {
            List(shown, id: \.id) { playlist in
                NavigationLink(value: playlist.id) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(playlist.name)
                        Text(playlist.trackCount == 1 ? "1 Titel" : "\(playlist.trackCount) Titel")
                            .font(.caption)
                            .foregroundStyle(Theme.secondaryText)
                    }
                }
                .blackRow()
                .swipeActions {
                    deleteButton(playlist)
                    renameButton(playlist).tint(Theme.separator)
                }
                .contextMenu {
                    renameButton(playlist)
                    deleteButton(playlist)
                }
            }
            .listStyle(.plain)
            .blackBackground()
            .overlay {
                if model.playlists.isEmpty {
                    ContentUnavailableView(
                        "Keine Playlists", systemImage: "music.note.list",
                        description: Text("Lege mit + eine Playlist an oder importiere ganze Alben."))
                }
            }
            .navigationTitle("Playlists")
            .navigationDestination(for: String.self) { PlaylistView(id: $0) }
            .toolbar {
                Menu("Hinzufügen", systemImage: "plus") {
                    Button("Neue Playlist", systemImage: "music.note.list") {
                        name = ""
                        naming = .new
                    }
                    Button("Alben importieren", systemImage: "square.and.arrow.down") {
                        showsBrowser = true
                    }
                    .disabled(model.importProgress != nil)
                }
            }
            .searchable(text: $search, prompt: "Playlists durchsuchen")
        }
        .sheet(isPresented: $showsBrowser) { MusicBrowser(playlist: nil) }
        .alert(
            isNew ? "Neue Playlist" : "Playlist umbenennen",
            isPresented: Binding(get: { naming != nil }, set: { if !$0 { naming = nil } }),
            presenting: naming
        ) { naming in
            TextField("Name", text: $name)
            Button("Abbrechen", role: .cancel) {}
            Button("Sichern") {
                switch naming {
                case .new: model.createPlaylist(named: name)
                case .rename(let id): model.renamePlaylist(id, to: name)
                }
            }
        }
        .alert(
            "Playlist löschen?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            presenting: deleting
        ) { playlist in
            Button("Löschen", role: .destructive) { model.deletePlaylist(playlist.id) }
            Button("Abbrechen", role: .cancel) {}
        } message: { playlist in
            Text("„\(playlist.name)“ wird entfernt.")
        }
    }

    private var shown: [PlaylistInfo] {
        search.isEmpty
            ? model.playlists
            : model.playlists.filter { $0.name.localizedStandardContains(search) }
    }

    private var isNew: Bool {
        if case .rename = naming { false } else { true }
    }

    private func renameButton(_ playlist: PlaylistInfo) -> some View {
        Button("Umbenennen", systemImage: "pencil") {
            name = playlist.name
            naming = .rename(playlist.id)
        }
    }

    /// Not a destructive role: that would remove the row before the
    /// question is answered.
    private func deleteButton(_ playlist: PlaylistInfo) -> some View {
        Button("Löschen", systemImage: "trash") { deleting = playlist }
            .tint(.red)
    }
}
