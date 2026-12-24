import SwiftUI

/// Everything the screens show, and all actions they offer.
@MainActor
@Observable
final class PlayerModel {
    // Playback, as last reported by the player thread. Kept apart, so that
    // the position does not redraw screens that do not show it.
    private(set) var item: PlaybackItem?
    private(set) var status = PlaybackStatus.stopped
    private(set) var position = 0.0
    private(set) var duration: Double?
    private(set) var shuffle = false
    private(set) var repeatMode = RepeatMode.off

    // Library
    private(set) var playlists: [PlaylistInfo] = []
    private(set) var stations: [StationInfo] = []
    private(set) var presets: [PresetInfo] = []
    private(set) var visualizer: VisualizerSettings
    /// Changes whenever the tracks of any playlist may have changed.
    private(set) var tracksVersion = 0
    var eqGains: [Float] {
        didSet { controller.setEq(gains: eqGains) }
    }

    /// Short message above the mini player.
    var toast: Toast?
    private(set) var importProgress: ImportProgress?
    /// Copied files that no playlist uses any more.
    var unusedFiles: [String] = []

    struct Toast: Equatable {
        let id = UUID()
        let text: String
    }

    let folders: Folders
    let sources = MusicSources()
    @ObservationIgnored private var importTask: Task<ImportSummary, Never>?
    @ObservationIgnored private let library: Library
    @ObservationIgnored private let controller: PlayerController
    @ObservationIgnored private var session: AudioSession!
    @ObservationIgnored private var nowPlaying: NowPlaying!

    init(folders: Folders) throws {
        self.folders = folders
        let events = PlayerEvents()
        library = try Library.open(
            dataDir: folders.data.path, documentsDir: folders.documents.path)
        var sessionError: Error?
        do { try AudioSession.configure() } catch { sessionError = error }
        controller = try PlayerController(library: library, listener: events)
        visualizer = library.visualizer()
        eqGains = library.eqGains()

        session = AudioSession(control: controller) { [weak self] in
            self?.status.isActive ?? false
        }
        nowPlaying = NowPlaying(control: controller) { [weak self] in
            self?.activateSession() ?? false
        }
        nowPlaying.registerCommands()
        events.onStateChange = { [weak self] in self?.apply($0) }
        events.onNoticeReceived = { [weak self] in self?.show(Wording.text(for: $0)) }

        reloadLibrary()
        if let sessionError {
            show(Wording.text(for: sessionError))
        } else if !library.unreadableFiles().isEmpty {
            show(Wording.text(forUnreadable: library.unreadableFiles()))
        }
    }

    // MARK: Playback

    var currentTrackId: String? {
        if case .track(let track) = item { track.id } else { nil }
    }

    var currentStationId: String? {
        if case .station(let station) = item { station.id } else { nil }
    }

    func play(playlist id: String, from track: String? = nil) {
        if activateSession() { controller.playPlaylist(playlistId: id, trackId: track) }
    }

    func play(station id: String) {
        if activateSession() { controller.playStation(stationId: id) }
    }

    func toggle() {
        if status.isActive {
            controller.pause()
        } else if activateSession() {
            controller.resume()
        }
    }

    func next() {
        if activateSession() { controller.next() }
    }

    func previous() {
        if activateSession() { controller.previous() }
    }

    func seek(to seconds: Double) {
        // Shown at once; the player confirms it a moment later.
        position = seconds
        controller.seek(positionSecs: seconds)
    }

    func toggleShuffle() {
        controller.setShuffle(shuffle: !shuffle)
    }

    func cycleRepeat() {
        let next: RepeatMode =
            switch repeatMode {
            case .off: .all
            case .all: .one
            case .one: .off
            }
        controller.setRepeat(repeat: next)
    }

    func setVisualizerActive(_ active: Bool) {
        controller.setVisualizerActive(active: active)
    }

    /// Current bar heights from 0 to 1.
    func spectrum() -> [Float] {
        controller.spectrum(bars: visualizer.bars)
    }

    private func apply(_ state: PlaybackState) {
        if item != state.item { item = state.item }
        if status != state.status { status = state.status }
        if position != state.positionSecs { position = state.positionSecs }
        if duration != state.durationSecs { duration = state.durationSecs }
        if shuffle != state.shuffle { shuffle = state.shuffle }
        if repeatMode != state.repeat { repeatMode = state.repeat }
        nowPlaying.update(state)
    }

    private func activateSession() -> Bool {
        do {
            try session.activate()
            return true
        } catch {
            show("Eine andere App verwendet gerade den Ton.")
            return false
        }
    }

    // MARK: Playlists

    func tracks(in playlist: String) -> [TrackInfo] {
        (try? library.tracks(playlistId: playlist)) ?? []
    }

    func createPlaylist(named name: String) {
        attempt { _ = try library.createPlaylist(name: name) }
    }

    func renamePlaylist(_ id: String, to name: String) {
        attempt { try library.renamePlaylist(playlistId: id, name: name) }
    }

    func deletePlaylist(_ id: String) {
        attempt { unusedFiles = try library.deletePlaylist(playlistId: id) }
    }

    func removeTracks(_ ids: some Sequence<String>, from playlist: String) {
        attempt {
            unusedFiles = try library.removeTracks(playlistId: playlist, trackIds: Array(ids))
        }
    }

    func moveTracks(in playlist: String, from source: IndexSet, to destination: Int) {
        attempt {
            for move in singleMoves(from: source, to: destination) {
                try library.moveTrack(
                    playlistId: playlist, from: UInt32(move.from), to: UInt32(move.to))
            }
        }
    }

    func deleteUnusedFiles() {
        let failed = unusedFiles.filter { path in
            guard (try? FileManager.default.removeItem(atPath: path)) != nil else { return true }
            folders.removeEmptyFolders(above: URL(filePath: path))
            return false
        }
        unusedFiles = []
        if !failed.isEmpty { show("\(failed.count) Dateien ließen sich nicht löschen.") }
    }

    /// Imports in the background; see `importProgress`.
    func startImport(_ items: [ImportItem], to target: ImportTarget) {
        guard importTask == nil else {
            show("Es läuft bereits ein Import.")
            return
        }
        importProgress = ImportProgress()
        // With the display off iOS would suspend the app in a long import.
        UIApplication.shared.isIdleTimerDisabled = true
        let (updates, continuation) = AsyncStream.makeStream(
            of: ImportProgress.self, bufferingPolicy: .bufferingNewest(1))
        let work = Task.detached(priority: .userInitiated) { [folders, library] in
            defer { continuation.finish() }
            return Self.runImport(items, to: target, folders: folders, library: library) {
                continuation.yield($0)
            }
        }
        importTask = work
        Task {
            for await progress in updates { importProgress = progress }
            let summary = await work.value
            importTask = nil
            importProgress = nil
            UIApplication.shared.isIdleTimerDisabled = false
            reloadLibrary()
            show(Wording.text(for: summary))
        }
    }

    /// Ends the import after the current file. What was imported stays.
    func cancelImport() {
        importTask?.cancel()
    }

    nonisolated private static func runImport(
        _ items: [ImportItem], to target: ImportTarget, folders: Folders, library: Library,
        onProgress: (ImportProgress) -> Void
    ) -> ImportSummary {
        // Single files from the system's picker are only readable between
        // these calls.
        let accessed = items.map(\.url).filter { $0.startAccessingSecurityScopedResource() }
        defer { accessed.forEach { $0.stopAccessingSecurityScopedResource() } }

        let groups = ImportPlan.groups(for: items, target: target) { Task.isCancelled }
        var importer = Importer(folders: folders)
        importer.isCancelled = { Task.isCancelled }

        var known = Dictionary(
            library.playlists().map { ($0.name, $0.id) }, uniquingKeysWith: { first, _ in first })
        return importer.run(groups, onProgress: onProgress) { group, paths in
            guard let name = group.playlist else {
                guard case .playlist(let id) = target else { throw AppError.NotFound }
                return try library.addTracks(playlistId: id, paths: paths)
            }
            // Importing an album again completes its playlist.
            if let id = known[name] {
                return try library.addNewTracks(playlistId: id, paths: paths)
            }
            let id = try library.createPlaylist(name: name).id
            let result: AddResult
            do {
                result = try library.addNewTracks(playlistId: id, paths: paths)
            } catch {
                _ = try? library.deletePlaylist(playlistId: id)
                throw error
            }
            if result.added > 0 {
                known[name] = id
            } else {
                _ = try library.deletePlaylist(playlistId: id)
            }
            return result
        }
    }

    // MARK: Stations

    /// Adds a station, or changes the one called `id`. Throws, so that the
    /// form can stay open.
    func saveStation(_ id: String?, name: String, url: String, genre: String) throws {
        if let id {
            try library.updateStation(stationId: id, name: name, url: url, genre: genre)
        } else {
            _ = try library.addStation(name: name, url: url, genre: genre)
        }
        reloadLibrary()
    }

    func deleteStation(_ id: String) {
        attempt { try library.deleteStation(stationId: id) }
    }

    // MARK: Equalizer

    /// The preset that sounds like the current curve.
    var currentPreset: PresetInfo? {
        presets.first { $0.gains == eqGains }
    }

    func saveEq() {
        attempt { try library.saveEqGains(gains: eqGains) }
    }

    func applyPreset(_ preset: PresetInfo) {
        eqGains = preset.gains
        saveEq()
    }

    func resetEq() {
        eqGains = library.defaultGains()
        saveEq()
    }

    func savePreset(named name: String) {
        attempt { try library.savePreset(name: name, gains: eqGains) }
    }

    func renamePreset(_ name: String, to newName: String) {
        attempt { try library.renamePreset(name: name, newName: newName) }
    }

    func deletePreset(_ name: String) {
        attempt { try library.deletePreset(name: name) }
    }

    func setDefaultPreset(_ name: String?) {
        attempt { try library.setDefaultPreset(name: name) }
    }

    func setVisualizer(bars: UInt32? = nil, gradient: Bool? = nil) {
        let changed = VisualizerSettings(
            bars: bars ?? visualizer.bars, gradient: gradient ?? visualizer.gradient)
        attempt { try library.setVisualizer(visualizer: changed) }
    }

    // MARK: Helpers

    func show(_ text: String) {
        toast = Toast(text: text)
    }

    /// Runs a change and shows what the library holds afterwards.
    private func attempt(_ change: () throws -> Void) {
        do { try change() } catch { show(Wording.text(for: error)) }
        reloadLibrary()
    }

    private func reloadLibrary() {
        playlists = library.playlists().sorted {
            $0.name.localizedStandardCompare($1.name) == .orderedAscending
        }
        stations = library.stations()
        presets = library.presets()
        visualizer = library.visualizer()
        tracksVersion += 1
    }
}

/// Splits SwiftUI's "move these rows in front of `destination`" into single
/// moves where `to` is the final index of the moved row.
func singleMoves(from source: IndexSet, to destination: Int) -> [(from: Int, to: Int)] {
    // From above, the lowest row goes first; from below, the highest. That
    // way no move changes the index of a row that still has to move.
    let down = source.filter { $0 < destination }.reversed().enumerated()
        .map { (from: $1, to: destination - 1 - $0) }
    let up = source.filter { $0 >= destination }.enumerated()
        .map { (from: $1, to: destination + $0) }
    return (down + up).filter { $0.from != $0.to }
}
