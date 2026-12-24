import Foundation

/// German texts for everything the core reports.
enum Wording {
    static func text(for error: Error) -> String {
        if let error = error as? NotEnoughSpace {
            return "Zu wenig Speicher: Die Auswahl braucht \(size(error.needed)), frei sind \(size(error.available))."
        }
        guard let error = error as? AppError else { return error.localizedDescription }
        switch error {
        case .NotFound: return "Der Eintrag existiert nicht mehr."
        case .EmptyName: return "Bitte einen Namen eingeben."
        case .DuplicateName: return "Diesen Namen gibt es schon."
        case .BuiltinName: return "Eingebaute Presets lassen sich nicht überschreiben."
        case .EmptyUrl: return "Bitte eine Adresse eingeben."
        case .InvalidUrl: return "Die Adresse muss mit http:// oder https:// beginnen."
        case .DuplicateUrl: return "Diesen Sender gibt es schon."
        case .InvalidValue: return "Ungültiger Wert."
        case .Storage(let reason): return "Speichern fehlgeschlagen: \(reason)"
        }
    }

    static func text(for notice: PlayerNotice) -> String {
        switch notice {
        case .notFound: return "Der Eintrag existiert nicht mehr."
        case .playlistEmpty: return "Die Playlist ist leer."
        case .skipped(let titles):
            return titles.count == 1
                ? "Übersprungen: \(titles[0])"
                : "\(titles.count) Titel übersprungen"
        case .trackFailed(let title, _): return "„\(title)“ lässt sich nicht abspielen."
        case .seekFailed: return "Spulen ist hier nicht möglich."
        case .stationFailed(let name, _): return "„\(name)“ lässt sich nicht abspielen."
        case .stationUnreachable(let name): return "„\(name)“ ist nicht erreichbar."
        case .outputLost: return "Die Audioausgabe ist nicht verfügbar."
        }
    }

    static func text(forUnreadable files: [StoreKind]) -> String {
        let names = files.map { kind in
            switch kind {
            case .playlists: "Playlists"
            case .stations: "Sender"
            case .settings: "Einstellungen"
            }
        }
        return "Nicht lesbar und neu angelegt: \(names.joined(separator: ", "))"
    }

    static func text(for summary: ImportSummary) -> String {
        if let error = summary.stoppedBy as? NotEnoughSpace { return text(for: error) }
        var parts = ["\(summary.added) importiert"]
        if summary.playlists > 1 { parts[0] += " in \(summary.playlists) Playlists" }
        if summary.present > 0 { parts.append("\(summary.present) schon vorhanden") }
        if summary.skipped > 0 { parts.append("\(summary.skipped) übersprungen") }
        let text = parts.joined(separator: ", ")
        if let error = summary.stoppedBy {
            return "Import abgebrochen (\(text)): \(self.text(for: error))"
        }
        return summary.cancelled ? "Import abgebrochen: \(text)" : text
    }

    /// "3 Ordner, 1 Titel"
    static func count(folders: Int, files: Int) -> String {
        [folders > 0 ? "\(folders) Ordner" : nil, files > 0 ? "\(files) Titel" : nil]
            .compactMap { $0 }.joined(separator: ", ")
    }

    private static func size(_ bytes: Int64) -> String {
        bytes.formatted(.byteCount(style: .file))
    }
}
