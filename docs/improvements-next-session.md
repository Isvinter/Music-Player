# Handoff: UI-Verbesserungen für die nächste Session

Stand: 2026-12-21, Branch `mp3-player`, HEAD `5536182`, gepusht nach
`https://github.com/Isvinter/Music-Player.git` (Remote `origin`).
Arbeitsverzeichnis: `/home/stephan-zeibig/Coding/mp3_player`.
Start: `cargo run -p gui` · Tests: `cargo test --workspace` (151 grün),
`cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`.

Design-Spec: `docs/superpowers/specs/2026-12-21-mp3-player-design.md`
Umsetzungsplan: `docs/superpowers/plans/2026-12-21-mp3-player.md`
(15 Tasks, alle abgeschlossen und reviewed; Fix-Loops in Tasks 8, 9, 10, 13
und eine Final-Review-Fix-Welle sind in der Git-Historie.)

## Zu verbessern (vom Nutzer am 2026-12-21 diktiert, noch nicht umgesetzt)

1. **Lautstärkeregler rechts neben den Equalizer** — vertikal, etwas
   dicker als die Equalizer-Regler.
2. **Alle Regler über die Fensterbreite verteilen** — Equalizer +
   Main-Volume + Shuffle/Repeat so anordnen, dass rechts keine große
   Freifläche mehr bleibt. (Hinweis für die neue Session: Shuffle/Repeat
   sind Schalter/Buttons, keine Regler — beim Umsetzen klären, ob damit
   die gesamte Steuerungs-/EQ-Zeile gemeint ist.)
3. **Wiedergabe-Balken (Seek) direkt unter den Visualisierungsbalken**
   und über die ganze Breite strecken.
4. **Darunter eine extra Zeile mit Play/Pause/Weiter + Shuffle & Repeat**
   — fest (nicht skalierbar), mit typischen Symbolen statt Beschriftung
   (z. B. ▶/⏸, ⏭, 🔀, 🔁). Kein Zurück-Button in dieser Zeile erwähnt —
   beim Umsetzen bestätigen, ob „Zurück" erhalten bleibt oder wegfällt.
5. **Überschriften:**
   - Das Feld mit Infos zum aktuellen Track bekommt die Überschrift
     **„Aktueller Track"** (zentrales Panel, bisher nur „MP3 Player" /
     Titel als Überschrift).
   - Die Playlist bekommt die Überschrift **„Playlist"** (unteres Panel).
   - **„Equalizer"** und **„Einstellungen"** (rechtes Panel) werden
     etwas größer dargestellt, dicker (bold) und optisch als Überschrift
     von den Infos darunter abgegrenzt.
   - **Alle 4 Überschriften sollen gleich aussehen**, und es muss
     visuell klar sein, zu welchem Feld jede Überschrift gehört.

Aktuelles Layout (Layout 2, aus dem Brainstorming): oben Transport +
Visualisierung, rechts Equalizer + Einstellungen, unten Playlist,
zentral Infos zum aktuellen Track. Dunkel, kompakt („C"-Richtung),
alle Panels per Ziehen resizierbar.

## Wichtige Fallstricke aus der Entwicklung (nicht wiederholen!)

- **egui-Panel-Größen drifteten bei jedem Frame** (Commit `769de82`):
  egui speichert nach jedem Frame die tatsächliche Frame-Inhaltsgröße
  als persistierte Panel-Größe. Inhalte müssen den verfügbaren Platz
  *exakt* ausfüllen. Ein `ui.set_min_size(available)` *innerhalb* eines
  `Frame` zählt dessen Ränder doppelt und ließ das Top-Panel um 16 px
  pro Frame wachsen. Leere Zustände (keine Playlists / keine Titel)
  brauchen eine `ScrollArea` mit `auto_shrink([false, false])`, sonst
  kollabiert das Bottom-Panel auf seine Mindestgröße.
- Seek darf nicht bei jedem Drag-Frame ausgelöst werden
  (`AudioSource::seek` blockiert den UI-Thread) — nur bei Klick und
  `drag_stopped()`; gleiches gilt für die Lautstärke-Persistenz.
- Wiedergabe startet über den Play-Button (oben links), Doppeltipp auf
  einen Playlist-Eintrag und die Leertaste (Space, Commit `5536182`).
- Die dunkle Fläche unter dem Lautstärkeregler ist die Visualisierung;
  sie ist bei Pause bewusst leer (keine Balken ohne Signal).

## Noch offene manuelle Prüfung (aus Task 15, nicht headless prüfbar)

Dialoge, Drag & Drop, Doppeltipp/Seek, Shuffle/Repeat, EQ/Presets,
Visualisierungs-Bewegung, Neustart-Persistenz, kaputte Datei während
der Wiedergabe, Scrollen bei 10.000 Zeilen. Wiedergabe per Play-Button
hat der Nutzer am 2026-12-21 bestätigt („funktioniert jetzt").

## Bewusst aufgeschobene Kleinigkeiten (von den Reviewern als Minor eingestuft)

fsync vor Rename; NaN-Guard in `set_gain`; Status-Meldungen
(`last_message` etc.) werden nie geleert; doppelte Playlist-Namen bei
Umbenennung; synchrones Metadaten-Laden bei Ordner-Import; sub-second
Dauer als `Some(0)`; `set_source` setzt Resampler/FFT nicht zurück.
Vollständige Liste stand im (nicht eingecheckten) Ledger unter
`.superpowers/sdd/2026-12-21-mp3-player/progress.md` — bei Bedarf aus
den Commits/Reviews rekonstruieren.
