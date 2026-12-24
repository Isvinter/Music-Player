import AVFAudio

/// Makes the app a background audio player and reacts to phone calls and
/// headphones.
@MainActor
final class AudioSession {
    private let control: PlaybackControl
    private let activateSession: () throws -> Void
    private let isPlaying: () -> Bool
    private var resumeAfterInterruption = false
    private var observers: [NSObjectProtocol] = []

    /// `activate` and `center` are replaced in tests.
    init(
        control: PlaybackControl,
        center: NotificationCenter = .default,
        activate: @escaping () throws -> Void = { try AVAudioSession.sharedInstance().setActive(true) },
        isPlaying: @escaping () -> Bool
    ) {
        self.control = control
        self.activateSession = activate
        self.isPlaying = isPlaying
        observe(center, AVAudioSession.interruptionNotification) { $0.interruption($1) }
        observe(center, AVAudioSession.routeChangeNotification) { $0.routeChange($1) }
        observe(center, AVAudioSession.mediaServicesWereResetNotification) { session, _ in
            session.mediaServicesReset()
        }
    }

    /// Has to happen before the first stream is opened: changing the
    /// category later invalidates it.
    static func configure() throws {
        try AVAudioSession.sharedInstance().setCategory(.playback, mode: .default)
    }

    /// Call it before anything starts playing.
    func activate() throws {
        resumeAfterInterruption = false
        try activateSession()
    }

    private func interruption(_ info: [AnyHashable: Any]) {
        guard let type = (info[AVAudioSessionInterruptionTypeKey] as? UInt)
            .flatMap(AVAudioSession.InterruptionType.init)
        else { return }
        switch type {
        case .began:
            resumeAfterInterruption = isPlaying()
            // Pauses, and makes the next resume open a fresh stream. iOS
            // does not always report the end of an interruption, so the
            // old stream cannot be relied on.
            control.resetOutput()
        case .ended:
            let options = AVAudioSession.InterruptionOptions(
                rawValue: info[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
            let resume = resumeAfterInterruption && options.contains(.shouldResume)
            resumeAfterInterruption = false
            if resume, (try? activateSession()) != nil {
                control.resume()
            }
        @unknown default:
            break
        }
    }

    private func routeChange(_ info: [AnyHashable: Any]) {
        let reason = (info[AVAudioSessionRouteChangeReasonKey] as? UInt)
            .flatMap(AVAudioSession.RouteChangeReason.init)
        // Headphones are gone: never go on over the speaker.
        if reason == .oldDeviceUnavailable {
            resumeAfterInterruption = false
            control.pause()
        }
    }

    private func mediaServicesReset() {
        resumeAfterInterruption = false
        try? Self.configure()
        control.resetOutput()
    }

    private func observe(
        _ center: NotificationCenter, _ name: Notification.Name,
        _ handler: @escaping @MainActor (AudioSession, [AnyHashable: Any]) -> Void
    ) {
        observers.append(
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] notification in
                let info = notification.userInfo ?? [:]
                MainActor.assumeIsolated {
                    if let self { handler(self, info) }
                }
            })
    }
}
