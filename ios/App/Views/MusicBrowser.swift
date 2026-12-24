import SwiftUI
import UniformTypeIdentifiers

/// Chooses folders and files to import. The system's picker cannot mix the
/// two, so the app browses the folders that were shared with it itself.
struct MusicBrowser: View {
    @Environment(PlayerModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    /// Where single tracks go; without it every album gets its playlist.
    let playlist: PlaylistInfo?

    @State private var path: [BrowserFolder] = []
    @State private var selection = BrowserSelection()
    @State private var picks: Pick?
    @State private var showsPicker = false
    @State private var asksForTarget = false
    @State private var naming: MusicSources.Source?
    @State private var name = ""

    private enum Pick {
        case sharedFolder, files
    }

    var body: some View {
        NavigationStack(path: $path) {
            start
                .navigationTitle("Musik importieren")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Abbrechen") { dismiss() }
                    }
                }
                .navigationDestination(for: BrowserFolder.self) { FolderView(folder: $0) }
        }
        .environment(selection)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                ToastView().padding(.horizontal, 12)
                importBar
            }
        }
        .fileImporter(
            isPresented: $showsPicker,
            allowedContentTypes: picks == .files ? [.mp3] : [.folder],
            allowsMultipleSelection: picks == .files
        ) { result in
            do {
                try picked(result.get())
            } catch {
                model.show(Wording.text(for: error))
            }
        }
        .task {
            await model.sources.refresh()
            // Usually there is just one folder: skip the start page.
            if path.isEmpty, model.sources.sources.count == 1,
                let source = model.sources.sources.first, let url = source.url
            {
                open(source, at: url)
            }
        }
        .alert(
            "Wie heißt dieser Ordner?",
            isPresented: Binding(get: { naming != nil }, set: { if !$0 { naming = nil } }),
            presenting: naming
        ) { source in
            TextField("Name", text: $name)
            Button("Später", role: .cancel) {}
            Button("Sichern") {
                model.sources.rename(source.id, to: name)
                if let renamed = model.sources.sources.first(where: { $0.id == source.id }),
                    let url = renamed.url, !path.isEmpty
                {
                    path = [folder(renamed, at: url)]
                }
            }
        } message: { _ in
            Text("iOS verrät den Namen von Ordnern anderer Apps nicht. Gib ihn einmal ein, zum Beispiel „LocalSend“.")
        }
        .foregroundStyle(Theme.text)
        .presentationBackground(Theme.background)
        .interactiveDismissDisabled(!selection.items.isEmpty)
    }

    private var start: some View {
        List {
            Section {
                ForEach(model.sources.sources) { source in
                    if let url = source.url {
                        NavigationLink(value: folder(source, at: url)) {
                            Label(source.name ?? Self.unnamed, systemImage: "folder.fill")
                        }
                        .swipeActions {
                            forget(source)
                            Button("Umbenennen") { askForName(source) }.tint(Theme.separator)
                        }
                    } else {
                        Label("\(source.name ?? Self.unnamed) (nicht erreichbar)", systemImage: "folder.badge.questionmark")
                            .foregroundStyle(Theme.secondaryText)
                            .swipeActions { forget(source) }
                    }
                }
                Button("Ordner freigeben …", systemImage: "folder.badge.plus") {
                    picks = .sharedFolder
                    showsPicker = true
                }
            } header: {
                Text("Freigegebene Ordner")
            } footer: {
                Text(
                    "Gehe im folgenden Dialog in deinen Musikordner und tippe oben rechts auf „Öffnen“. Das ist nur einmal nötig. Auch angeschlossene Laufwerke und Netzwerkordner sind möglich."
                )
                .foregroundStyle(Theme.secondaryText)
            }
            .listRowBackground(Theme.surface)
            Section("Andere Quellen") {
                NavigationLink(
                    value: BrowserFolder(
                        url: model.folders.documents, root: model.folders.documents,
                        rootName: "MP3 Player")
                ) {
                    Label("Ordner dieser App", systemImage: "iphone")
                }
                Button("Einzelne Dateien aus der Dateien-App …", systemImage: "music.note") {
                    picks = .files
                    showsPicker = true
                }
            }
            .listRowBackground(Theme.surface)
        }
        .blackBackground()
    }

    private static let unnamed = "App-Ordner"

    private func folder(_ source: MusicSources.Source, at url: URL) -> BrowserFolder {
        BrowserFolder(url: url, root: url, rootName: source.name ?? Self.unnamed)
    }

    private func open(_ source: MusicSources.Source, at url: URL) {
        path = [folder(source, at: url)]
        if source.name == nil { askForName(source) }
    }

    private func askForName(_ source: MusicSources.Source) {
        name = source.name ?? ""
        naming = source
    }

    private func forget(_ source: MusicSources.Source) -> some View {
        Button("Entfernen", role: .destructive) { model.sources.remove(source.id) }
    }

    private func picked(_ urls: [URL]) throws {
        if picks == .files {
            for url in urls {
                selection.items.insert(
                    ImportItem(url: url, isFolder: false, root: url.deletingLastPathComponent()))
            }
        } else if let url = urls.first {
            let source = try model.sources.add(url)
            open(source, at: source.url ?? url)
        }
    }

    // MARK: Import

    @ViewBuilder
    private var importBar: some View {
        let folders = selection.items.count { $0.isFolder }
        let files = selection.items.count - folders
        if !selection.items.isEmpty {
            HStack {
                Button("Auswahl aufheben", systemImage: "xmark.circle.fill") {
                    selection.items = []
                }
                .labelStyle(.iconOnly)
                .font(.title2)
                .foregroundStyle(Theme.secondaryText)
                .frame(width: 44, height: 44)
                Button {
                    asksForTarget = true
                } label: {
                    Text("\(Wording.count(folders: folders, files: files)) importieren")
                        .font(.headline)
                        .foregroundStyle(.black)
                        .frame(maxWidth: .infinity, minHeight: 50)
                        .background(Theme.accent, in: .rect(cornerRadius: 14))
                }
                .accessibilityIdentifier("import")
                .confirmationDialog("Wohin importieren?", isPresented: $asksForTarget, titleVisibility: .visible) {
                    Button("Eine Playlist pro Album") { start(.perAlbum) }
                    if folders > 0 {
                        Button("Eine Playlist pro gewähltem Ordner") { start(.perSelection) }
                    }
                    if let playlist {
                        Button("Alles in „\(playlist.name)“") { start(.playlist(id: playlist.id)) }
                    }
                }
            }
            .buttonStyle(.plain)
            .padding(12)
            .background(Theme.background)
        }
    }

    private func start(_ target: ImportTarget) {
        let items = selection.items.sorted {
            $0.url.path.localizedStandardCompare($1.url.path) == .orderedAscending
        }
        model.startImport(items, to: target)
        dismiss()
    }
}

struct BrowserFolder: Hashable {
    let url: URL
    let root: URL
    let rootName: String

    var title: String { url == root ? rootName : url.lastPathComponent }
}

/// Shared by all folders, so that a selection can span several artists.
@MainActor
@Observable
final class BrowserSelection {
    var items: Set<ImportItem> = []
    var isSelecting = false

    /// Whether a folder above it is selected.
    func covers(_ url: URL) -> Bool {
        items.contains { $0.isFolder && url.path.hasPrefix($0.url.path + "/") }
    }

    func toggle(_ item: ImportItem) {
        if items.remove(item) == nil { insert(item) }
    }

    func insert(_ item: ImportItem) {
        insertAll([item])
    }

    func insertAll(_ added: [ImportItem]) {
        // A folder brings along everything in it.
        let folders = Set(added.lazy.filter(\.isFolder).map(\.url.path))
        items = items.filter { item in
            var parent = item.url.deletingLastPathComponent()
            while parent.pathComponents.count > 1 {
                if folders.contains(parent.path) { return false }
                parent.deleteLastPathComponent()
            }
            return true
        }
        items.formUnion(added)
    }
}

private struct FolderView: View {
    @Environment(PlayerModel.self) private var model
    @Environment(BrowserSelection.self) private var selection
    @Environment(\.scenePhase) private var scenePhase
    let folder: BrowserFolder

    @State private var content: Result<[ImportItem], Error>?
    @State private var search = ""

    var body: some View {
        List(shown, id: \.self) { item in
            row(item).blackRow()
        }
        .listStyle(.plain)
        .blackBackground()
        .overlay { placeholder }
        .searchable(
            text: $search, placement: .navigationBarDrawer(displayMode: .always),
            prompt: "In diesem Ordner suchen")
        .navigationTitle(folder.title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if selection.isSelecting {
                    Button(allSelected ? "Keine" : "Alle", action: toggleAll)
                        .disabled(shown.isEmpty || selection.covers(folder.url.appending(path: "x")))
                }
                Button(selection.isSelecting ? "Fertig" : "Auswählen") {
                    selection.isSelecting.toggle()
                }
            }
        }
        .task { await load() }
        .refreshable { await load() }
        // Files may have arrived from another app in the meantime.
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { Task { await load() } }
        }
    }

    private func load() async {
        let (folder, music) = (folder, model.folders.music)
        content = await Task.detached { Result { try Self.list(folder, music: music) } }.value
    }

    private var shown: [ImportItem] {
        guard case .success(let items) = content else { return [] }
        guard !search.isEmpty else { return items }
        return items.filter { $0.url.lastPathComponent.localizedStandardContains(search) }
    }

    @ViewBuilder
    private var placeholder: some View {
        switch content {
        case nil:
            ProgressView()
        case .failure(let error):
            ContentUnavailableView(
                "Ordner nicht lesbar", systemImage: "exclamationmark.triangle",
                description: Text(error.localizedDescription))
        case .success where shown.isEmpty:
            ContentUnavailableView(
                search.isEmpty ? "Keine Musik" : "Nichts gefunden", systemImage: "music.note",
                description: Text(
                    !search.isEmpty
                        ? ""
                        // iOS leaves the folders of apps out of it.
                        : folder.url.lastPathComponent == "File Provider Storage"
                            ? "Ordner von Apps wie LocalSend zeigt iOS hier nicht. Gib sie einzeln frei."
                            : "Hier sind weder Ordner noch MP3-Dateien."))
        case .success:
            EmptyView()
        }
    }

    @ViewBuilder
    private func row(_ item: ImportItem) -> some View {
        let covered = selection.covers(item.url)
        let selected = covered || selection.items.contains(item)
        if item.isFolder && !selection.isSelecting {
            NavigationLink(value: BrowserFolder(url: item.url, root: item.root, rootName: item.rootName)) {
                label(item, selected: selected, showsCircle: selected)
            }
        } else {
            Button {
                selection.toggle(item)
            } label: {
                label(item, selected: selected, showsCircle: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .disabled(covered)
            .accessibilityAddTraits(selected ? .isSelected : [])
        }
    }

    private func label(_ item: ImportItem, selected: Bool, showsCircle: Bool) -> some View {
        HStack(spacing: 12) {
            if showsCircle {
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? Theme.accent : Theme.secondaryText)
            }
            Image(systemName: item.isFolder ? "folder.fill" : "music.note")
                .foregroundStyle(Theme.accent)
            Text(
                item.isFolder
                    ? item.url.lastPathComponent
                    : item.url.deletingPathExtension().lastPathComponent
            )
            .lineLimit(2)
        }
        .frame(minHeight: 36)
    }

    private var allSelected: Bool {
        !shown.isEmpty && shown.allSatisfy(selection.items.contains)
    }

    private func toggleAll() {
        if allSelected {
            selection.items.subtract(shown)
        } else {
            selection.insertAll(shown)
        }
    }

    /// Folders first, then MP3 files; only this level, because collections
    /// can be huge.
    nonisolated private static func list(_ folder: BrowserFolder, music: URL) throws -> [ImportItem] {
        // Below "Musik" the artists are the first level, not "Musik" itself.
        let isMusic = folder.url.resolvingSymlinksInPath() == music.resolvingSymlinksInPath()
        let root = isMusic ? folder.url : folder.root
        return try FileManager.default.contentsOfDirectory(
            at: folder.url, includingPropertiesForKeys: [.isDirectoryKey],
            options: .skipsHiddenFiles
        )
        .compactMap { url in
            let isFolder = (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory ?? false
            return isFolder || ImportPlan.isMP3(url)
                ? ImportItem(
                    url: url, isFolder: isFolder, root: root,
                    rootName: isMusic ? "Musik" : folder.rootName) : nil
        }
        .sorted {
            $0.isFolder != $1.isFolder
                ? $0.isFolder
                : $0.url.lastPathComponent.localizedStandardCompare($1.url.lastPathComponent)
                    == .orderedAscending
        }
    }
}
