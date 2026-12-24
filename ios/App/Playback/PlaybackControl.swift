/// The playback commands that also come from outside the app's own screens:
/// lock screen, headphones and phone calls.
protocol PlaybackControl: AnyObject {
    func resume()
    func pause()
    func toggle()
    func next()
    func previous()
    func seek(positionSecs: Double)
    func resetOutput()
}

extension PlayerController: PlaybackControl {}

extension PlaybackStatus {
    /// Something is audible or about to be.
    var isActive: Bool {
        switch self {
        case .playing, .connecting, .reconnecting: true
        case .stopped, .paused: false
        }
    }
}
