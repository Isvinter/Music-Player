import SwiftUI

/// The tracks of one playlist.
struct PlaylistView: View {
    @Environment(PlayerModel.self) private var model
    let id: String
    @State private var tracks: [TrackInfo] = []
    @State private var selection: Set<String> = []
    @State private var editMode = EditMode.inactive
    @State private var showsBrowser = false

    var body: some View {
        List(selection: $selection) {
            ForEach(tracks, id: \.id) { track in
                row(track).blackRow()
            }
            .onMove { source, destination in
                tracks.move(fromOffsets: source, toOffset: destination)
                model.moveTracks(in: id, from: source, to: destination)
            }
            .onDelete { offsets in
                model.removeTracks(offsets.map { tracks[$0].id }, from: id)
            }
        }
        .listStyle(.plain)
        .blackBackground()
        .environment(\.editMode, $editMode)
        .overlay {
            if tracks.isEmpty && model.importProgress == nil {
                ContentUnavailableView {
                    Label("Keine Titel", systemImage: "music.note")
                } description: {
                    Text("Importiere MP3-Dateien oder ganze Ordner.")
                } actions: {
                    Button("Musik importieren") { showsBrowser = true }
                        .buttonStyle(.bordered)
                }
            }
        }
        .navigationTitle(model.playlists.first { $0.id == id }?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if editMode.isEditing {
                    Button("Ausgewählte entfernen", systemImage: "trash") {
                        model.removeTracks(selection, from: id)
                        selection = []
                    }
                    .disabled(selection.isEmpty)
                } else {
                    Button("Musik importieren", systemImage: "plus") { showsBrowser = true }
                        .disabled(model.importProgress != nil)
                }
                Button(editMode.isEditing ? "Fertig" : "Bearbeiten") {
                    withAnimation { editMode = editMode.isEditing ? .inactive : .active }
                    selection = []
                }
                .disabled(tracks.isEmpty && !editMode.isEditing)
            }
        }
        .sheet(isPresented: $showsBrowser) {
            MusicBrowser(playlist: model.playlists.first { $0.id == id })
        }
        .onChange(of: model.tracksVersion, initial: true) { tracks = model.tracks(in: id) }
    }

    @ViewBuilder
    private func row(_ track: TrackInfo) -> some View {
        if editMode.isEditing {
            TrackRow(track: track, isCurrent: false)
        } else {
            Button {
                model.play(playlist: id, from: track.id)
            } label: {
                TrackRow(track: track, isCurrent: model.currentTrackId == track.id)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .disabled(track.missing)
        }
    }
}

private struct TrackRow: View {
    let track: TrackInfo
    let isCurrent: Bool

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(track.title)
                    .foregroundStyle(
                        track.missing ? Theme.error : isCurrent ? Theme.accent : Theme.text)
                if let subtitle = track.missing ? "Datei fehlt" : track.artist {
                    Text(subtitle)
                        .font(.caption)
                        .foregroundStyle(track.missing ? Theme.error : Theme.secondaryText)
                }
            }
            .lineLimit(1)
            Spacer()
            if let duration = track.durationSecs {
                Text(formatTime(Double(duration)))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(Theme.secondaryText)
            }
        }
        .frame(minHeight: 36)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isCurrent ? .isSelected : [])
    }
}
