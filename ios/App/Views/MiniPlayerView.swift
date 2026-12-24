import SwiftUI

struct MiniPlayerView: View {
    @Environment(PlayerModel.self) private var model
    let open: () -> Void

    var body: some View {
        HStack(spacing: 4) {
            Button(action: open) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(model.item?.title ?? "")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Theme.text)
                    if let subtitle {
                        Text(subtitle)
                            .font(.caption)
                            .foregroundStyle(Theme.secondaryText)
                    }
                }
                .lineLimit(1)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .contentShape(.rect)
            }
            .accessibilityIdentifier("miniPlayer")
            .accessibilityHint("Öffnet die Vollansicht")
            PlayPauseButton(size: 22)
            Button("Weiter", systemImage: "forward.fill") { model.next() }
                .labelStyle(.iconOnly)
                .font(.system(size: 18))
                .frame(width: 44, height: 44)
        }
        .buttonStyle(.plain)
        .foregroundStyle(Theme.accent)
        .padding(.leading, 14)
        .padding(.trailing, 6)
        .padding(.vertical, 6)
        .background(Theme.surface)
        .overlay(alignment: .bottom) { MiniProgress() }
        .clipShape(.rect(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).stroke(Theme.separator))
    }

    private var subtitle: String? {
        model.status.connectionText ?? model.item?.subtitle
    }
}

/// On its own, because it changes five times a second.
private struct MiniProgress: View {
    @Environment(PlayerModel.self) private var model

    var body: some View {
        if let duration = model.duration, duration > 0 {
            GeometryReader { area in
                Theme.accent
                    .frame(width: area.size.width * min(model.position / duration, 1))
            }
            .frame(height: 2)
            .accessibilityHidden(true)
        }
    }
}

struct PlayPauseButton: View {
    @Environment(PlayerModel.self) private var model
    let size: CGFloat

    var body: some View {
        let active = model.status.isActive
        Button(active ? "Pause" : "Wiedergabe", systemImage: active ? "pause.fill" : "play.fill") {
            model.toggle()
        }
        .labelStyle(.iconOnly)
        .font(.system(size: size))
        .frame(width: max(44, size * 1.6), height: max(44, size * 1.6))
        .contentShape(.rect)
        .accessibilityIdentifier("playPause")
    }
}

extension PlaybackItem {
    var title: String {
        switch self {
        case .track(let track): track.title
        case .station(let station): station.name
        }
    }

    var subtitle: String? {
        switch self {
        case .track(let track): track.artist
        case .station(let station): station.genre
        }
    }
}

extension PlaybackStatus {
    var connectionText: String? {
        switch self {
        case .connecting: "Verbinde …"
        case .reconnecting: "Verbindung wird wiederhergestellt …"
        default: nil
        }
    }
}
