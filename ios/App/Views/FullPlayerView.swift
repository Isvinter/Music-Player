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

private struct SeekBar: View {
    @Environment(PlayerModel.self) private var model
    /// Where the finger is, while dragging.
    @State private var dragged: Double?

    var body: some View {
        let duration = model.duration ?? 0
        let position = min(dragged ?? model.position, duration)
        VStack(spacing: 4) {
            Slider(
                value: Binding(get: { position }, set: { dragged = $0 }),
                in: 0...max(duration, 1)
            ) {
                Text("Position")
            } onEditingChanged: { editing in
                if !editing, let target = dragged {
                    model.seek(to: target)
                    dragged = nil
                }
            }
            .disabled(duration == 0)
            .accessibilityValue("\(formatTime(position)) von \(formatTime(duration))")
            HStack {
                Text(formatTime(position)).accessibilityIdentifier("position")
                Spacer()
                Text(formatTime(duration))
            }
            .font(.caption.monospacedDigit())
            .foregroundStyle(Theme.secondaryText)
        }
    }
}
