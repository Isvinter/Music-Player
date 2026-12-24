import SwiftUI

/// Black with amber, made for the OLED display.
enum Theme {
    static let background = Color.black
    static let surface = Color(hex: 0x141210)
    static let separator = Color(hex: 0x2A251E)
    static let accent = Color(hex: 0xE8B448)
    static let text = Color(hex: 0xF3EFE7)
    static let secondaryText = Color(hex: 0xCEC6BA)
    static let error = Color(hex: 0xE88A70)
}

extension Color {
    init(hex: UInt32) {
        self.init(
            red: Double(hex >> 16 & 0xFF) / 255,
            green: Double(hex >> 8 & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255
        )
    }
}

extension View {
    /// Black list or form with the app's row style.
    func blackBackground() -> some View {
        scrollContentBackground(.hidden)
            .background(Theme.background)
            .toolbarBackground(Theme.background, for: .navigationBar, .tabBar)
    }

    func blackRow() -> some View {
        listRowBackground(Theme.background)
            .listRowSeparatorTint(Theme.separator)
    }
}

/// `m:ss`, or `h:mm:ss` from one hour.
func formatTime(_ seconds: Double) -> String {
    let total = seconds.isFinite ? max(0, Int(seconds)) : 0
    let (hours, minutes, rest) = (total / 3600, total / 60 % 60, total % 60)
    return hours > 0
        ? String(format: "%d:%02d:%02d", hours, minutes, rest)
        : String(format: "%d:%02d", minutes, rest)
}
