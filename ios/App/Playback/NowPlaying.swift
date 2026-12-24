import MediaPlayer

/// Fills the lock screen and Control Center and takes their commands.
@MainActor
final class NowPlaying {
    enum Command: Equatable {
        case play, pause, toggle, next, previous
        case seek(Double)
    }

    private let control: PlaybackControl
    /// Prepares the audio session; playing without it stays silent.
    private let activate: () -> Bool
    private var shown: Shown?

    /// What the system was last told. It counts the position on by itself.
    private struct Shown {
        let item: PlaybackItem
        let duration: Double?
        let running: Bool
        let position: Double
        let date: Date

        func position(at now: Date) -> Double {
            running ? position + now.timeIntervalSince(date) : position
        }
    }

    init(control: PlaybackControl, activate: @escaping () -> Bool) {
        self.control = control
        self.activate = activate
    }

    func registerCommands() {
        let center = MPRemoteCommandCenter.shared()
        register(center.playCommand) { _ in .play }
        register(center.pauseCommand) { _ in .pause }
        register(center.togglePlayPauseCommand) { _ in .toggle }
        register(center.nextTrackCommand) { _ in .next }
        register(center.previousTrackCommand) { _ in .previous }
        register(center.changePlaybackPositionCommand) { event in
            (event as? MPChangePlaybackPositionCommandEvent).map { .seek($0.positionTime) }
        }
    }

    /// Returns whether the command was carried out.
    @discardableResult
    func handle(_ command: Command) -> Bool {
        guard let shown else { return false }
        switch command {
        case .play: return start()
        case .pause: control.pause()
        case .toggle:
            if shown.running { control.pause() } else { return start() }
        case .next:
            _ = activate()
            control.next()
        case .previous:
            _ = activate()
            control.previous()
        case .seek(let position):
            guard case .track = shown.item else { return false }
            control.seek(positionSecs: position)
        }
        return true
    }

    func update(_ state: PlaybackState, now: Date = .now) {
        let center = MPNowPlayingInfoCenter.default()
        guard let item = state.item else {
            if shown != nil {
                center.nowPlayingInfo = nil
                shown = nil
            }
            return
        }
        // While a station connects nothing is heard yet, but it counts as
        // running so that the system offers pause.
        let next = Shown(
            item: item, duration: state.durationSecs, running: state.status.isActive,
            position: state.positionSecs, date: now)
        if let shown, shown.item == item, shown.duration == next.duration,
            shown.running == next.running, abs(shown.position(at: now) - next.position) < 1.5
        {
            return
        }
        shown = next
        center.nowPlayingInfo = Self.info(for: state)
        if case .track = item {
            MPRemoteCommandCenter.shared().changePlaybackPositionCommand.isEnabled = true
        } else {
            MPRemoteCommandCenter.shared().changePlaybackPositionCommand.isEnabled = false
        }
    }

    static func info(for state: PlaybackState) -> [String: Any] {
        var info: [String: Any] = [
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.audio.rawValue,
            MPNowPlayingInfoPropertyPlaybackRate: state.status.isActive ? 1.0 : 0.0,
        ]
        switch state.item {
        case .track(let track):
            info[MPMediaItemPropertyTitle] = track.title
            info[MPMediaItemPropertyArtist] = track.artist
            info[MPMediaItemPropertyAlbumTitle] = track.album
            info[MPMediaItemPropertyPlaybackDuration] = state.durationSecs
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = state.positionSecs
        case .station(let station):
            info[MPMediaItemPropertyTitle] = station.name
            info[MPMediaItemPropertyArtist] = station.genre
            info[MPNowPlayingInfoPropertyIsLiveStream] = true
        case nil:
            break
        }
        return info
    }

    private func start() -> Bool {
        guard activate() else { return false }
        control.resume()
        return true
    }

    private func register(
        _ remote: MPRemoteCommand, _ command: @escaping (MPRemoteCommandEvent) -> Command?
    ) {
        remote.addTarget { [weak self] event in
            guard let command = command(event) else { return .commandFailed }
            // The system calls this on the main thread.
            return MainActor.assumeIsolated {
                self?.handle(command) == true ? .success : .noActionableNowPlayingItem
            }
        }
    }
}
