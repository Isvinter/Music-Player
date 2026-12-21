# Mehrfachauswahl in der Playlist — Design

**Status:** Vom Nutzer am 2026-12-21 freigegeben (Entwurf im Chat).
**Betroffen:** `crates/gui/src/app.rs` (Auswahlzustand), `crates/gui/src/playlist_panel.rs` (Markieren, Löschen, Pfeiltasten).

## Ziel

Mehrere Einträge einer Playlist markieren und auf einmal entfernen,
statt nur einen. Einzelauswahl, Doppeltipp-Wiedergabe, ✕-Einzellöschung
und Drag-&-Drop-Umordnen bleiben erhalten.

## Auswahlzustand

Statt `selected_row: Option<usize>` in `App` ein `RowSelection`:
`indices: BTreeSet<usize>` (sortiert), `anchor: Option<usize>`,
`cursor: Option<usize>`. Reine Logik ohne egui, unit-getestet.
Laufzeit-Zustand, nicht persistiert. Beim Wechsel/Anlegen/Löschen der
Playlist wird die Auswahl geleert; Indizes außerhalb des Bereichs
werden bereinigt.

## Regeln

- **Normaler Klick:** nur diese Zeile; Anker = Cursor = Zeile.
- **Strg+Klick:** Zeile hinzu- oder abwählen (Toggle); Anker = Cursor = Zeile.
  Strg hat Vorrang, falls Shift gleichzeitig gedrückt ist.
- **Shift+Klick:** Alle Zeilen zwischen Anker und angeklickter Zeile
  werden *hinzu*markiert (additiv, nicht ersetzend); Anker bleibt,
  Cursor = angeklickte Zeile. Ohne Anker wie normaler Klick.
- **Doppeltipp:** Wiedergabe wie bisher, plus Einzelmarkierung.
- **↑/↓** (nur ohne fokussiertes Widget, z. B. kein Textfeld):
  Einzelmarkierung auf die Zeile davor/danach; am Anfang/Ende bleibt
  sie. Ohne Auswahl: ↓ = erste, ↑ = letzte Zeile.
- **Shift+↑/↓:** Cursor bewegt sich eine Zeile, diese wird
  *zusätzlich* markiert, vorherige bleiben markiert; Anker bleibt.
- **Löschen:** „Eintrag entfernen" entfernt alle markierten Einträge
  (absteigend, damit Indizes gültig bleiben), Meldung z. B.
  „3 Einträge entfernt.", danach Auswahl leer. ✕ entfernt nur die
  eine Zeile und nimmt sie aus der Auswahl.
- **Umordnen:** Markierung, Anker und Cursor werden mit der
  Zeile verschoben (Indizes dazwischen werden entsprechend angepasst).

## Nicht enthalten

Mehrfach-Löschen per ✕ oder Delete-Taste, Mehrfach-Wiedergabe,
Auswahl über Playlistgrenzen hinweg.
