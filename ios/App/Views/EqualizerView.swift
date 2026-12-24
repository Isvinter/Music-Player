import SwiftUI

struct EqualizerView: View {
    @Environment(PlayerModel.self) private var model
    @State private var naming: Naming?
    @State private var name = ""

    private enum Naming {
        case new
        case rename(String)
    }

    private static let bands = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    HStack {
                        presetMenu
                        Spacer()
                        Button("Zurücksetzen") { model.resetEq() }
                            .frame(minHeight: 44)
                    }
                    sliders
                    Divider().overlay(Theme.separator)
                    visualizerSettings
                }
                .padding(20)
            }
            .blackBackground()
            .navigationTitle("Equalizer")
        }
        .alert(
            isNew ? "Preset sichern" : "Preset umbenennen",
            isPresented: Binding(get: { naming != nil }, set: { if !$0 { naming = nil } }),
            presenting: naming
        ) { naming in
            TextField("Name", text: $name)
            Button("Abbrechen", role: .cancel) {}
            Button("Sichern") {
                switch naming {
                case .new: model.savePreset(named: name)
                case .rename(let old): model.renamePreset(old, to: name)
                }
            }
        }
    }

    private var isNew: Bool {
        if case .rename = naming { false } else { true }
    }

    private var presetMenu: some View {
        Menu {
            Section {
                ForEach(model.presets, id: \.name) { preset in
                    Button {
                        model.applyPreset(preset)
                    } label: {
                        if preset.name == model.currentPreset?.name {
                            Label(preset.name, systemImage: "checkmark")
                        } else {
                            Text(preset.name)
                        }
                        if preset.isDefault { Text("Standard") }
                    }
                }
            }
            if let preset = model.currentPreset {
                Section {
                    Button(
                        preset.isDefault ? "Nicht mehr Standard" : "Als Standard festlegen",
                        systemImage: "star"
                    ) { model.setDefaultPreset(preset.isDefault ? nil : preset.name) }
                    if !preset.builtin {
                        Button("Umbenennen", systemImage: "pencil") {
                            name = preset.name
                            naming = .rename(preset.name)
                        }
                        Button("Löschen", systemImage: "trash", role: .destructive) {
                            model.deletePreset(preset.name)
                        }
                    }
                }
            } else {
                Button("Als Preset sichern", systemImage: "plus") {
                    name = ""
                    naming = .new
                }
            }
        } label: {
            HStack {
                Text(model.currentPreset?.name ?? "Eigene Einstellung")
                Image(systemName: "chevron.up.chevron.down").font(.caption)
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .background(Theme.surface, in: .capsule)
        }
        .accessibilityLabel("Preset")
        .accessibilityValue(model.currentPreset?.name ?? "Eigene Einstellung")
    }

    private var sliders: some View {
        HStack(spacing: 0) {
            ForEach(Self.bands.indices, id: \.self) { band in
                BandSlider(
                    label: Self.bands[band],
                    gain: Binding(
                        get: { model.eqGains[band] },
                        set: { if model.eqGains[band] != $0 { model.eqGains[band] = $0 } }),
                    onEnd: model.saveEq)
            }
        }
        .frame(height: 280)
    }

    private var visualizerSettings: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Visualizer").font(.headline)
            Picker(
                "Anzahl Balken",
                selection: Binding(
                    get: { model.visualizer.bars }, set: { model.setVisualizer(bars: $0) })
            ) {
                ForEach([16, 32, 64] as [UInt32], id: \.self) { Text("\($0) Balken").tag($0) }
            }
            Picker(
                "Farbe",
                selection: Binding(
                    get: { model.visualizer.gradient }, set: { model.setVisualizer(gradient: $0) })
            ) {
                Text("Flach").tag(false)
                Text("Verlauf").tag(true)
            }
        }
        .pickerStyle(.segmented)
    }
}

/// Vertical slider from −12 to +12 dB in half steps.
private struct BandSlider: View {
    let label: String
    @Binding var gain: Float
    let onEnd: () -> Void

    private static let range: Float = 12
    private static let knob: CGFloat = 22

    var body: some View {
        VStack(spacing: 8) {
            Text(gain == 0 ? "0" : String(format: "%+.1f", gain))
                .font(.system(size: 10).monospacedDigit())
                .foregroundStyle(Theme.secondaryText)
                .fixedSize()
            GeometryReader { area in
                let travel = area.size.height - Self.knob
                let middle = area.size.height / 2
                let offset = -CGFloat(gain / Self.range) * travel / 2
                ZStack {
                    Capsule().fill(Theme.separator).frame(width: 4)
                    Capsule().fill(Theme.accent)
                        .frame(width: 4, height: abs(offset))
                        .offset(y: offset / 2)
                    Circle().fill(Theme.accent)
                        .frame(width: Self.knob, height: Self.knob)
                        .offset(y: offset)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(.rect)
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { drag in
                            let raw = Float((middle - drag.location.y) / (travel / 2)) * Self.range
                            gain = Self.valid(raw)
                        }
                        .onEnded { _ in onEnd() }
                )
            }
            Text(label)
                .font(.system(size: 11))
                .foregroundStyle(Theme.secondaryText)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement()
        .accessibilityLabel("\(label) Hertz")
        .accessibilityIdentifier("band \(label)")
        .accessibilityValue("\(gain.formatted()) Dezibel")
        .accessibilityAdjustableAction { direction in
            gain = Self.valid(gain + (direction == .increment ? 1 : -1))
            onEnd()
        }
    }

    private static func valid(_ gain: Float) -> Float {
        min(max((gain * 2).rounded() / 2, -range), range)
    }
}
