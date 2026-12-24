import SwiftUI

struct RootView: View {
    @Environment(PlayerModel.self) private var model
    @State private var showsPlayer = false

    var body: some View {
        @Bindable var model = model
        TabView {
            Tab("Playlists", systemImage: "music.note.list") {
                withMiniPlayer { PlaylistsView() }
            }
            Tab("Radio", systemImage: "antenna.radiowaves.left.and.right") {
                withMiniPlayer { StationsView() }
            }
            Tab("Equalizer", systemImage: "slider.vertical.3") {
                withMiniPlayer { EqualizerView() }
            }
        }
        .foregroundStyle(Theme.text)
        .sheet(isPresented: $showsPlayer) {
            FullPlayerView()
                .presentationDragIndicator(.visible)
                .presentationBackground(Theme.background)
        }
        .onChange(of: model.item == nil) { _, nothingLoaded in
            if nothingLoaded { showsPlayer = false }
        }
        .alert(
            "Musikdateien löschen?",
            isPresented: Binding(
                get: { !model.unusedFiles.isEmpty },
                set: { if !$0 { model.unusedFiles = [] } })
        ) {
            Button("Löschen", role: .destructive) { model.deleteUnusedFiles() }
            Button("Behalten", role: .cancel) {}
        } message: {
            Text(
                model.unusedFiles.count == 1
                    ? "„\(fileName(model.unusedFiles[0]))“ ist in keiner Playlist mehr. Auch die Datei vom iPhone löschen?"
                    : "\(model.unusedFiles.count) Dateien sind in keiner Playlist mehr. Auch die Dateien vom iPhone löschen?"
            )
        }
    }

    private func withMiniPlayer(@ViewBuilder _ content: () -> some View) -> some View {
        content().safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 8) {
                if !showsPlayer { ToastView() }
                ImportProgressView()
                if model.item != nil {
                    MiniPlayerView { showsPlayer = true }
                }
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 8)
        }
    }

    private func fileName(_ path: String) -> String {
        URL(filePath: path).lastPathComponent
    }
}

/// A message that disappears by itself.
struct ToastView: View {
    @Environment(PlayerModel.self) private var model

    var body: some View {
        Group {
            if let toast = model.toast {
                Text(toast.text)
                    .font(.subheadline)
                    .foregroundStyle(Theme.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12)
                    .background(Theme.surface, in: .rect(cornerRadius: 12))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12).stroke(Theme.accent.opacity(0.6)))
                    .onTapGesture { model.toast = nil }
                    .task(id: toast.id) {
                        AccessibilityNotification.Announcement(toast.text).post()
                        try? await Task.sleep(for: .seconds(4))
                        if !Task.isCancelled && model.toast?.id == toast.id { model.toast = nil }
                    }
                    .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.2), value: model.toast)
    }
}

private struct ImportProgressView: View {
    @Environment(PlayerModel.self) private var model

    var body: some View {
        if let progress = model.importProgress {
            HStack {
                ProgressView(
                    value: Double(progress.done), total: Double(max(progress.total, 1))
                ) {
                    Text(
                        progress.total == 0
                            ? "Import wird vorbereitet …"
                            : "Importiere \(progress.done) von \(progress.total)"
                    )
                    .font(.subheadline)
                }
                Button("Import abbrechen", systemImage: "xmark") { model.cancelImport() }
                    .labelStyle(.iconOnly)
                    .frame(width: 44, height: 44)
            }
            .padding(.leading, 12)
            .padding(.vertical, 6)
            .background(Theme.surface, in: .rect(cornerRadius: 12))
        }
    }
}
