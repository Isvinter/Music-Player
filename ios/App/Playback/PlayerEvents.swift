import Foundation

/// Passes news from the player thread to the main thread, in order.
final class PlayerEvents: PlayerListener, @unchecked Sendable {
    // Set once before the player starts and only used on the main thread.
    @MainActor var onStateChange: (PlaybackState) -> Void = { _ in }
    @MainActor var onNoticeReceived: (PlayerNotice) -> Void = { _ in }

    func onState(state: PlaybackState) {
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { self?.onStateChange(state) }
        }
    }

    func onNotice(notice: PlayerNotice) {
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { self?.onNoticeReceived(notice) }
        }
    }
}
