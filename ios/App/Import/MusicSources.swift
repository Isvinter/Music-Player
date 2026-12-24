import Foundation

/// Folders outside the app that the user shared once with it.
@MainActor
@Observable
final class MusicSources {
    struct Source: Identifiable {
        let id: UUID
        /// `nil` until the user named it, see `URL.visibleName`.
        let name: String?
        /// `nil` while the folder cannot be reached, e.g. because its drive
        /// is not connected.
        let url: URL?
    }

    private struct Saved: Codable {
        var id = UUID()
        var name: String?
        var bookmark: Data
    }

    private(set) var sources: [Source] = []

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var saved: [Saved]
    private static let key = "musicFolders"

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        saved = defaults.data(forKey: Self.key)
            .flatMap { try? JSONDecoder().decode([Saved].self, from: $0) } ?? []
        sources = saved.map { Source(id: $0.id, name: $0.name, url: nil) }
    }

    /// Looks for all folders that were not reachable so far.
    func refresh() async {
        for entry in saved where sources.first(where: { $0.id == entry.id })?.url == nil {
            // Can take a while for network folders.
            let found = await Task.detached { Self.open(entry.bookmark) }.value
            guard let found, let index = saved.firstIndex(where: { $0.id == entry.id }) else {
                continue
            }
            if let renewed = found.renewed {
                saved[index].bookmark = renewed
                save()
            }
            // Earlier versions stored the technical name.
            if saved[index].name == found.url.lastPathComponent {
                saved[index].name = found.url.visibleName
                save()
            }
            replace(Source(id: entry.id, name: saved[index].name, url: found.url))
        }
    }

    /// Remembers a folder from the system's picker.
    func add(_ url: URL) throws -> Source {
        // Never released: the browser needs the folder at any time.
        let accessing = url.startAccessingSecurityScopedResource()
        let known = sources.first {
            $0.url?.resolvingSymlinksInPath() == url.resolvingSymlinksInPath()
        }
        if let known {
            if accessing { url.stopAccessingSecurityScopedResource() }
            return known
        }
        let entry = Saved(name: url.visibleName, bookmark: try url.bookmarkData())
        saved.append(entry)
        save()
        let source = Source(id: entry.id, name: entry.name, url: url)
        sources.append(source)
        return source
    }

    func rename(_ id: UUID, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, let index = saved.firstIndex(where: { $0.id == id }) else { return }
        saved[index].name = name
        save()
        if let source = sources.first(where: { $0.id == id }) {
            replace(Source(id: id, name: name, url: source.url))
        }
    }

    /// Forgets a folder; its files are left alone.
    func remove(_ id: UUID) {
        sources.first { $0.id == id }?.url?.stopAccessingSecurityScopedResource()
        sources.removeAll { $0.id == id }
        saved.removeAll { $0.id == id }
        save()
    }

    private func replace(_ source: Source) {
        if let index = sources.firstIndex(where: { $0.id == source.id }) {
            sources[index] = source
        }
    }

    private func save() {
        defaults.set(try? JSONEncoder().encode(saved), forKey: Self.key)
    }

    nonisolated private static func open(_ bookmark: Data) -> (url: URL, renewed: Data?)? {
        var isStale = false
        guard let url = try? URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &isStale)
        else { return nil }
        let accessing = url.startAccessingSecurityScopedResource()
        guard (try? url.checkResourceIsReachable()) == true else {
            if accessing { url.stopAccessingSecurityScopedResource() }
            return nil
        }
        return (url, isStale ? try? url.bookmarkData() : nil)
    }
}
