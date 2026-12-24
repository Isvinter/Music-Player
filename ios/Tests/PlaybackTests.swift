import AVFAudio
import MediaPlayer
import SwiftUI
import Testing

@testable import MP3Player

private final class FakeControl: PlaybackControl {
    var calls: [String] = []
    func resume() { calls.append("resume") }
    func pause() { calls.append("pause") }
    func toggle() { calls.append("toggle") }
    func next() { calls.append("next") }
    func previous() { calls.append("previous") }
    func seek(positionSecs: Double) { calls.append("seek \(positionSecs)") }
    func resetOutput() { calls.append("reset") }
}

@MainActor
struct AudioSessionTests {
    private let control = FakeControl()
    private let center = NotificationCenter()

    @Test func resumesAfterACall() {
        withSession(playing: true) {
            interrupt(.began)
            interrupt(.ended, [.shouldResume])
        }
        #expect(control.calls == ["reset", "resume"])
    }

    @Test func staysPausedAfterACallIfNothingPlayed() {
        withSession(playing: false) {
            interrupt(.began)
            interrupt(.ended, [.shouldResume])
        }
        #expect(control.calls == ["reset"])
    }

    @Test func staysPausedIfTheSystemDoesNotRecommendResuming() {
        withSession(playing: true) {
            interrupt(.began)
            interrupt(.ended)
        }
        #expect(control.calls == ["reset"])
    }

    @Test func pausesWhenHeadphonesAreRemoved() {
        withSession(playing: true) { changeRoute(.oldDeviceUnavailable) }
        #expect(control.calls == ["pause"])
    }

    @Test func headphonesRemovedDuringACallPreventResuming() {
        withSession(playing: true) {
            interrupt(.began)
            changeRoute(.oldDeviceUnavailable)
            interrupt(.ended, [.shouldResume])
        }
        #expect(control.calls == ["reset", "pause"])
    }

    @Test func keepsPlayingWhenHeadphonesAreConnected() {
        withSession(playing: true) { changeRoute(.newDeviceAvailable) }
        #expect(control.calls == [])
    }

    @Test func reopensTheOutputAfterAMediaServicesReset() {
        withSession(playing: true) {
            center.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        }
        #expect(control.calls == ["reset"])
    }

    private func withSession(playing: Bool, _ body: () -> Void) {
        let session = AudioSession(control: control, center: center, activate: {}) { playing }
        withExtendedLifetime(session, body)
    }

    private func interrupt(
        _ type: AVAudioSession.InterruptionType, _ options: AVAudioSession.InterruptionOptions = []
    ) {
        center.post(
            name: AVAudioSession.interruptionNotification, object: nil,
            userInfo: [
                AVAudioSessionInterruptionTypeKey: type.rawValue,
                AVAudioSessionInterruptionOptionKey: options.rawValue,
            ])
    }

    private func changeRoute(_ reason: AVAudioSession.RouteChangeReason) {
        center.post(
            name: AVAudioSession.routeChangeNotification, object: nil,
            userInfo: [AVAudioSessionRouteChangeReasonKey: reason.rawValue])
    }
}

@MainActor
struct NowPlayingTests {
    private let control = FakeControl()

    @Test func passesLockScreenCommandsOn() {
        let nowPlaying = NowPlaying(control: control) { true }
        nowPlaying.update(state(track, .playing))
        for command: NowPlaying.Command in [.pause, .play, .toggle, .next, .previous, .seek(12)] {
            #expect(nowPlaying.handle(command))
        }
        #expect(control.calls == ["pause", "resume", "pause", "next", "previous", "seek 12.0"])
    }

    @Test func refusesCommandsWhileNothingIsLoaded() {
        let nowPlaying = NowPlaying(control: control) { true }
        #expect(!nowPlaying.handle(.play))
        #expect(control.calls == [])
    }

    @Test func doesNotSeekInStations() {
        let nowPlaying = NowPlaying(control: control) { true }
        nowPlaying.update(state(station, .playing))
        #expect(!nowPlaying.handle(.seek(12)))
        #expect(control.calls == [])
    }

    @Test func doesNotResumeWithoutAnAudioSession() {
        let nowPlaying = NowPlaying(control: control) { false }
        nowPlaying.update(state(track, .paused))
        #expect(!nowPlaying.handle(.play))
        #expect(control.calls == [])
    }

    @Test func describesTracksAndStations() {
        let playing = NowPlaying.info(for: state(track, .playing))
        #expect(playing[MPMediaItemPropertyTitle] as? String == "Lied")
        #expect(playing[MPMediaItemPropertyPlaybackDuration] as? Double == 100)
        #expect(playing[MPNowPlayingInfoPropertyPlaybackRate] as? Double == 1)
        let radio = NowPlaying.info(for: state(station, .paused))
        #expect(radio[MPNowPlayingInfoPropertyIsLiveStream] as? Bool == true)
        #expect(radio[MPMediaItemPropertyPlaybackDuration] == nil)
        #expect(radio[MPNowPlayingInfoPropertyPlaybackRate] as? Double == 0)
    }

    private let track = PlaybackItem.track(
        track: TrackInfo(
            id: "1", title: "Lied", artist: "Band", album: nil, durationSecs: 100, missing: false))
    private let station = PlaybackItem.station(
        station: StationInfo(id: "2", name: "Sender", url: "https://example.org", genre: nil))

    private func state(_ item: PlaybackItem, _ status: PlaybackStatus) -> PlaybackState {
        PlaybackState(
            item: item, status: status, positionSecs: 5, durationSecs: 100, shuffle: false,
            repeat: .off)
    }
}

struct HelperTests {
    @Test func singleMovesMatchSwiftUI() {
        let rows = Array(0..<6)
        for mask in 1..<(1 << rows.count) {
            let source = IndexSet(rows.filter { mask >> $0 & 1 == 1 })
            for destination in 0...rows.count {
                var expected = rows
                expected.move(fromOffsets: source, toOffset: destination)
                var moved = rows
                for move in singleMoves(from: source, to: destination) {
                    moved.insert(moved.remove(at: move.from), at: move.to)
                }
                #expect(moved == expected, "\(Array(source)) → \(destination)")
            }
        }
    }

    @Test func formatsTimes() {
        #expect(formatTime(0) == "0:00")
        #expect(formatTime(65.9) == "1:05")
        #expect(formatTime(3601) == "1:00:01")
        #expect(formatTime(.nan) == "0:00")
    }

    @Test func loudnessCoversSixtyDecibels() {
        #expect(loudness(0) == 0 && loudness(0.0001) == 0 && loudness(1) == 1)
        #expect(abs(loudness(0.0316) - 0.5) < 0.01)
    }

    @Test @MainActor func barsFallSlowly() {
        let bars = FallingBars()
        let start = Date.now
        #expect(bars.update(with: [1, 0], at: start) == [1, 0])
        let next = bars.update(with: [0, 0.5], at: start.addingTimeInterval(0.1))
        #expect(abs(next[0] - 0.82) < 0.01 && next[1] == 0.5)
    }
}
