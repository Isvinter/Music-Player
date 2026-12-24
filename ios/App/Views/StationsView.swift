import SwiftUI

struct StationsView: View {
    @Environment(PlayerModel.self) private var model
    @State private var form: StationForm.Target?

    var body: some View {
        NavigationStack {
            List(model.stations, id: \.id) { station in
                Button {
                    model.play(station: station.id)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(station.name)
                            .foregroundStyle(
                                model.currentStationId == station.id ? Theme.accent : Theme.text)
                        if let genre = station.genre {
                            Text(genre).font(.caption).foregroundStyle(Theme.secondaryText)
                        }
                    }
                    .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .blackRow()
                .swipeActions {
                    Button("Löschen", systemImage: "trash", role: .destructive) {
                        model.deleteStation(station.id)
                    }
                    Button("Bearbeiten", systemImage: "pencil") { form = .edit(station) }
                        .tint(Theme.separator)
                }
                .contextMenu {
                    Button("Bearbeiten", systemImage: "pencil") { form = .edit(station) }
                }
            }
            .listStyle(.plain)
            .blackBackground()
            .overlay {
                if model.stations.isEmpty {
                    ContentUnavailableView(
                        "Keine Sender", systemImage: "antenna.radiowaves.left.and.right",
                        description: Text("Füge mit + einen Sender über seine Stream-Adresse hinzu."))
                }
            }
            .navigationTitle("Radio")
            .toolbar {
                Button("Neuer Sender", systemImage: "plus") { form = .new }
            }
        }
        .sheet(item: $form) { StationForm(target: $0) }
    }
}

struct StationForm: View {
    enum Target: Identifiable {
        case new
        case edit(StationInfo)

        var id: String {
            if case .edit(let station) = self { station.id } else { "" }
        }
    }

    @Environment(PlayerModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    private let stationId: String?
    @State private var name: String
    @State private var url: String
    @State private var genre: String
    @State private var error: String?

    init(target: Target) {
        var station: StationInfo?
        if case .edit(let edited) = target { station = edited }
        stationId = station?.id
        _name = State(initialValue: station?.name ?? "")
        _url = State(initialValue: station?.url ?? "")
        _genre = State(initialValue: station?.genre ?? "")
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $name)
                    TextField("Adresse (https://…)", text: $url)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    TextField("Genre (optional)", text: $genre)
                } footer: {
                    if let error { Text(error).foregroundStyle(Theme.error) }
                }
                .listRowBackground(Theme.surface)
            }
            .blackBackground()
            .navigationTitle(stationId == nil ? "Neuer Sender" : "Sender bearbeiten")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Abbrechen") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Sichern", action: save)
                }
            }
        }
        .foregroundStyle(Theme.text)
        .presentationBackground(Theme.background)
    }

    private func save() {
        do {
            try model.saveStation(stationId, name: name, url: url, genre: genre)
            dismiss()
        } catch {
            self.error = Wording.text(for: error)
        }
    }
}
