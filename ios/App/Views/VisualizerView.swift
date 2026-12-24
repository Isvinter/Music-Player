import SwiftUI

struct VisualizerView: View {
    @Environment(PlayerModel.self) private var model
    @State private var bars = FallingBars()

    var body: some View {
        // Keeps running after a pause until the bars have dropped.
        TimelineView(.animation(minimumInterval: 1 / 60)) { timeline in
            let gradient = model.visualizer.gradient
            let heights = bars.update(
                with: model.spectrum().map(loudness), at: timeline.date)
            Canvas { context, size in
                guard !heights.isEmpty else { return }
                let slot = size.width / CGFloat(heights.count)
                let width = slot * 0.7
                let shading: GraphicsContext.Shading =
                    gradient
                    ? .linearGradient(
                        Self.gradient, startPoint: CGPoint(x: 0, y: size.height),
                        endPoint: .zero)
                    : .color(Theme.accent)
                var path = Path()
                for (index, height) in heights.enumerated() {
                    let height = max(2, CGFloat(height) * size.height)
                    path.addRoundedRect(
                        in: CGRect(
                            x: (CGFloat(index) + 0.15) * slot, y: size.height - height,
                            width: width, height: height),
                        cornerSize: CGSize(width: min(width / 2, 3), height: min(height / 2, 3)))
                }
                context.fill(path, with: shading)
            }
        }
        .accessibilityHidden(true)
    }

    private static let gradient = Gradient(stops: [
        .init(color: Color(hex: 0x7A4A12), location: 0),
        .init(color: Theme.accent, location: 0.6),
        .init(color: Color(hex: 0xFFF0C4), location: 1),
    ])
}

/// Turns an amplitude into a bar height from 0 (−60 dB) to 1 (0 dB). Drawn
/// linearly, music would hardly leave the bottom.
func loudness(_ amplitude: Float) -> Float {
    amplitude > 0 ? min(max(1 + log10(amplitude) / 3, 0), 1) : 0
}

/// Lets bars rise at once and fall slowly, which looks calmer.
final class FallingBars {
    private var heights: [Float] = []
    private var last: Date?

    func update(with values: [Float], at now: Date) -> [Float] {
        let elapsed = last.map { Float(now.timeIntervalSince($0)) } ?? 0
        last = now
        if heights.count == values.count {
            heights = zip(heights, values).map { max($1, $0 - max(elapsed, 0) * 1.8) }
        } else {
            heights = values
        }
        return heights
    }
}
