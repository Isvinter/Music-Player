import SwiftUI

struct FullPlayerView: View {
    @Environment(PlayerModel.self) private var model
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        VStack(spacing: 28) {
            VisualizerView()
                .frame(maxHeight: .infinity)
            titles
            if isTrack { SeekBar() }
            transport
            if isTrack { modes }
            ToastView()
        }
        .padding(.horizontal, 24)
        .padding(.top, 36)
        .padding(.bottom, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background)
        .foregroundStyle(Theme.text)
        .onAppear { model.setVisualizerActive(true) }
        .onDisappear { model.setVisualizerActive(false) }
        .onChange(of: scenePhase) { _, phase in
            model.setVisualizerActive(phase == .active)
        }
    }

    private var isTrack: Bool {
        if case .track = model.item { true } else { false }
    }

    private var titles: some View {
        VStack(spacing: 6) {
            Text(model.item?.title ?? "")
                .font(.title2.weight(.semibold))
                .multilineTextAlignment(.center)
                .lineLimit(2)
            if let subtitle = model.item?.subtitle {
                Text(subtitle).font(.body).foregroundStyle(Theme.accent)
            }
            if case .track(let track) = model.item, let album = track.album {
                Text(album).font(.subheadline).foregroundStyle(Theme.secondaryText)
            }
            if let connection = model.status.connectionText {
                Text(connection).font(.subheadline).foregroundStyle(Theme.secondaryText)
            }
        }
        .lineLimit(1)
        .accessibilityElement(children: .combine)
    }

    private var transport: some View {
        HStack(spacing: 36) {
            Button("Zurück", systemImage: "backward.fill") { model.previous() }
                .font(.system(size: 28))
                .frame(width: 56, height: 56)
            PlayPauseButton(size: 48)
            Button("Weiter", systemImage: "forward.fill") { model.next() }
                .font(.system(size: 28))
                .frame(width: 56, height: 56)
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.plain)
        .foregroundStyle(Theme.accent)
    }

    private var modes: some View {
        HStack(spacing: 48) {
            Button("Zufällige Reihenfolge", systemImage: "shuffle") { model.toggleShuffle() }
                .foregroundStyle(model.shuffle ? Theme.accent : Theme.secondaryText.opacity(0.6))
                .accessibilityValue(model.shuffle ? "Ein" : "Aus")
            Button(
                "Wiederholen", systemImage: model.repeatMode == .one ? "repeat.1" : "repeat"
            ) { model.cycleRepeat() }
                .foregroundStyle(
                    model.repeatMode == .off ? Theme.secondaryText.opacity(0.6) : Theme.accent)
                .accessibilityValue(repeatText)
        }
        .labelStyle(.iconOnly)
        .buttonStyle(ModeButtonStyle())
    }

    private var repeatText: String {
        switch model.repeatMode {
        case .off: "Aus"
        case .all: "Alle"
        case .one: "Einen"
        }
    }
}

private struct ModeButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 20))
            .frame(width: 48, height: 44)
            .contentShape(.rect)
            .opacity(configuration.isPressed ? 0.5 : 1)
    }
}

/// Not a system slider: that sometimes does not report the end of a drag,
/// and then the player would not seek.
private struct SeekBar: View {
    @Environment(PlayerModel.self) private var model
    /// Where the finger is. Resets by itself, even if a drag is cancelled.
    @GestureState private var dragged: Double?

    private static let knob: CGFloat = 20

    var body: some View {
        let duration = model.duration ?? 0
        let position = min(dragged ?? model.position, duration)
        VStack(spacing: 0) {
            GeometryReader { area in
                let travel = area.size.width - Self.knob
                let offset = duration > 0 ? travel * position / duration : 0
                ZStack(alignment: .leading) {
                    Capsule().fill(Theme.separator).frame(height: 5)
                    Capsule().fill(Theme.accent).frame(width: offset + Self.knob / 2, height: 5)
                    Circle().fill(Theme.accent)
                        .frame(width: Self.knob, height: Self.knob)
                        .scaleEffect(dragged == nil ? 1 : 1.3)
                        .offset(x: offset)
                }
                .frame(maxHeight: .infinity)
                .contentShape(.rect)
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .updating($dragged) { drag, dragged, _ in
                            dragged = Self.time(at: drag.location.x, travel, duration)
                        }
                        .onEnded { drag in
                            model.seek(to: Self.time(at: drag.location.x, travel, duration))
                        })
            }
            .frame(height: 44)
            .disabled(duration == 0)
            .accessibilityElement()
            .accessibilityLabel("Position")
            .accessibilityIdentifier("seekBar")
            .accessibilityValue("\(formatTime(position)) von \(formatTime(duration))")
            .accessibilityAdjustableAction { direction in
                let step = direction == .increment ? 10.0 : -10.0
                model.seek(to: min(max(model.position + step, 0), duration))
            }
            HStack {
                Text(formatTime(position)).accessibilityIdentifier("position")
                Spacer()
                Text(formatTime(duration))
            }
            .font(.caption.monospacedDigit())
            .foregroundStyle(Theme.secondaryText)
        }
    }

    private static func time(at x: CGFloat, _ travel: CGFloat, _ duration: Double) -> Double {
        guard travel > 0 else { return 0 }
        return min(max((x - knob / 2) / travel, 0), 1) * duration
    }
}
