# UI-Redesign: Warmes Amber-Theme (Design)

Stand: 2026-12-22 · Branch: `feat/ui-redesign-theme` (abgehend von `main`,
HEAD `895ffae`) · Mockup: `12b04b32-5436-4f09-aab4-12aa613a2375.png`
(Angabe des Nutzers; Referenz, keine Pixel-Spezifikation)

## Zweck / Warum

Das bestehende UI (egui/eframe 0.38, dunkel, kompakt) soll dem Mockup
optisch näher kommen: warm-schwarze Flächen, Amber-Akzent, klarere
Hierarchie und bessere Lesbarkeit — ohne eine einzige
Funktionsänderung. Der Nutzer hat das Layout ausdrücklich bestätigt:
das Infofeld für den gerade abgespielten Titel / Radiosender bleibt
zentral wie bisher, Tabs + Liste bleiben unten darunter. Das Mockup
wird also als Farb-/Typo-/Zustands-Referenz gelesen, nicht als
Layout-Umbau.

## Ziele

- Zentrale Theme-Konstanten für Farben, Schriftgrößen, Abstände,
  Radien und Widget-Maße in einem Modul (`theme.rs`).
- Konsistentes Erscheinungsbild für Transport, Tabs, Buttons,
  Eingabefelder, Tabellenzeilen, EQ- und Lautstärke-Regler.
- Deutlich unterscheidbare Zustände: normal, hover, selected,
  active (z. B. Shuffle/Repeat an, Playback läuft), disabled.
- Aktueller Titel/Sender prominent: große Titelzeile im zentralen
  Infofeld, Statuszeile mit Akzent bei Wiedergabe.
- Bessere Kontraste: primärer Text hell auf warm-dunklem Grund,
  sekundärer Text nur für Meta-/Statusinformationen.
- Window-Resizing ohne Überlappung/Clipping: Panel-Minimums,
  verteilte Spaltenbreiten und Text-Truncation bleiben erhalten.

## Nicht-Ziele / explizit unverändert

- Kein Layout-Umbau: weiterhin Top-Panel (Visualizer, Seek,
  Transport), Right-Panel (EQ + Lautstärke + Einstellungen),
  Bottom-Panel (Tabs Playlists/Radiosender + Liste), Central-Panel
  (aktueller Titel/Sender). Keine Panel-IDs ändern (vermeidet
  Persistenz-Drift, siehe `docs/improvements-next-session.md`).
- Keine Änderung in `crates/core` (Audio, Player, Radio, EQ-Logik,
  Persistenz-Format) und keine Änderung an Handlern, Dialogen,
  Drag & Drop, Multi-Select, Tastatursteuerung.
- Keine Änderung der Wiedergabe-Semantik: Seek nur für Tracks mit
  Dauer (kein Seek/Shuffle/Repeat im Radio-Modus), Seek nur bei
  Klick/`drag_stopped()`, Lautstärke-Persistenz nur bei
  Klick/Release, Repaint nur bei `playing/draining/connecting/
  reconnecting` (≈30 fps).
- Visualizer: Aggregation, Balkenzahlen (16/32/64), Verlauf-Option
  und Update-Frequenz unverändert. Nur die flache Balkenfarbe wird
  Amber; die Gradient-Stops bleiben wie bisher.
- Keine neuen GUI-Abhängigkeiten, keine Assets, keine Webviews,
  keine Texturen/Blur/Schatten, keine animierten Übergänge, kein
  Custom-Drawing außerhalb des bestehenden Visualizers.
- Alle bestehenden Controls bleiben: alle Buttons, Dialoge
  (Playlist/Radio/Preset), ComboBoxen, Checkboxen, Eingabefelder,
  EQ-Regler, Lautstärke-Spalte, Statusmeldungen.

## Restriktionen

- Nur egui/eframe 0.38, nur native Widgets und `egui::Visuals`.
- CPU/GPU-/Speicher-/Startzeit-Verbrauch etwa wie bisher.
- `cargo test --workspace`,
  `cargo clippy --workspace --all-targets -- -D warnings` und
  `cargo fmt --check` müssen grün sein.
- Arbeit nur auf dem Feature-Branch; Zusammenführung in `main` und
  Push erst nach Verifikation und Rückfrage (AGENTS.md).

## Ansätze (aus dem Brainstorming)

1. **Theme-Modul + Restyling im Bestand** — gewählt. Zentrale
   Konstanten, `Visuals` + gezielte `.fill()/.stroke()`-Angaben,
   keine neuen Widgets. Erfüllt alle Anforderungen und ist
   wartbar; geringstes Risiko für die fein ausbalancierten
   Layout-/Seek-/Persistenz-Details.
2. **Eigene gezeichnete Widgets** (`Painter` für Buttons, Slider,
   Tabs, Zeilen) — abgelehnt: pixelgenauer, aber Hover/Disabled-,
   Drag-&-Drop- und Fokus-Logik müsste neu gebaut werden.
3. **Nur `Visuals` anpassen, ohne Theme-Modul** — abgelehnt:
   Farben/Abstände blieben verstreut, gegen die Anweisung
   zentraler Konstanten.

## Design

### Neues Modul `crates/gui/src/theme.rs`

Alle Werte hier, kein verstreutes `from_rgb` mehr in Panels
(außer den Visualizer-Gradient-Stops). In `main.rs` registrieren.

Palette (warm-schwarz, Amber-Akzent wie Mockup):

| Konstante | Wert | Verwendung |
|---|---|---|
| `BG_WINDOW` | `(28, 25, 21)` | Fensterrand / `window_fill` |
| `BG_PANEL` | `(34, 31, 26)` | `panel_fill` |
| `BG_EXTREME` | `(20, 18, 15)` | Visualizer-Hintergrund, `extreme_bg_color` |
| `SURFACE` | `(47, 42, 35)` | Button-/Feld-Füllung normal |
| `SURFACE_RAISED` | `(60, 53, 43)` | Hover / ausgewählte (nicht laufende) Zeile |
| `FIELD` | `(24, 22, 19)` | Eingabefelder, ComboBox |
| `BORDER` | `(74, 65, 52)` | Rahmen normal |
| `BORDER_STRONG` | `(112, 98, 74)` | Hover-Rahmen |
| `TEXT_PRIMARY` | `(243, 239, 231)` | Titel, Primärtext |
| `TEXT_SECONDARY` | `(206, 198, 186)` | Meta, Status, Beschriftungen |
| `TEXT_MUTED` | `(158, 149, 135)` | Hinweis-/Deaktiviert-Text |
| `ACCENT` | `(232, 180, 72)` | Akzent, Play-Button, Handles, Balken (flach) |
| `ACCENT_HOVER` | `(242, 195, 92)` | Akzent bei Hover |
| `ACCENT_ACTIVE` | `(206, 158, 58)` | Akzent bei gedrückt/aktiv |
| `ACCENT_TEXT` | `(30, 23, 9)` | Text auf Amber (Tabs, Play, aktive Auswahl) |
| `ROW_CURRENT` | `(96, 68, 24)` | laufende Zeile (Playlist/Radio) |
| `ROW_SELECTED` | `(60, 53, 43)` | ausgewählte, nicht laufende Zeile (= `SURFACE_RAISED`) |
| `DANGER` | `(232, 138, 112)` | fehlende Datei (bestehender Wert) |
| `STATUS` | `TEXT_SECONDARY` | Statusmeldungen (ersetzt `app::STATUS_COLOR`) |

Maße/Typo (zentral, keine lokalen Duplikate mehr):

| Konstante | Wert | Anmerkung |
|---|---|---|
| `FONT_HEADING` | `20.0` | `heading.rs` (statt 18) |
| `FONT_TITLE` | `28.0` | Titel/Sender im zentralen Infofeld (statt 16) |
| `FONT_SUBTITLE` | `14.0` | Genre/Künstler/Album/Position |
| `FONT_BODY` | `14.0` | (egui-Body als Referenzwert) |
| `SPACING_ITEM` | `vec2(10, 6)` | `style.spacing.item_spacing` |
| `SPACING_WINDOW_MARGIN` | `Margin::symmetric(12, 8)` | |
| `RADIUS_SM` | `4.0` | kleine Buttons (✕) |
| `RADIUS_MD` | `6.0` | Buttons, Felder, Zeilen |
| `RADIUS_LG` | `8.0` | Visualizer-Frame, Fenster |
| `ROW_HEIGHT` | `28.0` | Tabellenzeilen (statt 24) |
| `BUTTON_HEIGHT` | `32.0` | Toolbar-Buttons (ohne explizite `min_size`) |

Unverändert übernommen (Tests pinnen sie, Layout hängt davon ab):
`TRANSPORT_BUTTON_SIZE = (72, 36)`, `TRANSPORT_BUTTON_COUNT = 5`,
`VOLUME_HEADER_HEIGHT = 24.0`, `SLIDER_HEIGHT = 150.0`,
`VOLUME_WIDTH = 72.0`, `VOLUME_GAP = 16.0`, `SLIDER_GAP = 4.0`,
`TOP_*`-Reserve-Höhen, Panel-Default-/Min-/Max-Größen
(Top 170/130, Right 460/400/560, Bottom 380/140), Spaltenbreiten
(Playlist: Grip 28, Künstler/Album 190, Dauer 64, ✕ 36; Radio:
Genre 160, URL 360, ✕ 36), `seek_slider_width_for`-Logik.

Bewusste, dokumentierte Anpassungen bestehender Tests:

- `app::STATUS_COLOR` entfällt; Panels nutzen `theme::STATUS`.
  Der Test `status_farbe_ist_neutral_grau_ohne_orange` wird
  ersetzt durch einen Theme-Test: `STATUS == TEXT_SECONDARY`
  (kein Orange/Akzent).
- `heading::HEADING_FONT_SIZE` wird `theme::FONT_HEADING` (20);
  Test auf neuen Wert angepasst.
- `transport::VOLUME_LABEL` wird `"Lautstärke"` (wie Mockup,
  konsistent mit der sonst deutschen UI), `VOLUME_LABEL_FONT_SIZE`
  bleibt 16, Farbe `TEXT_PRIMARY` (statt `Color32::WHITE`);
  Tests entsprechend angepasst.
- `visualizer::FLAT_COLOR` wird `theme::ACCENT`; bestehende Tests
  vergleichen nur Gleichheit, keine RGB-Werte — unverändert grün.
  Gradient-Endpunkte bleiben wie bisher getestet.

### `apply_theme` (`app.rs`)

- `Visuals::dark()` mit den obigen Fills; `selection` auf Amber
  (heller Text auf Akzent via `selection.stroke`/`text_color` so
  weit egui das trennt — sonst nur Fill).
- `widgets.noninteractive`/`inactive`/`hovered`/`active`/`open`:
  Fills `SURFACE` / `SURFACE_RAISED` / `ACCENT`-getönt für active,
  Rahmen `BORDER`/`BORDER_STRONG`, Ecken `RADIUS_MD`,
  Textfarbe `TEXT_PRIMARY` bzw. `TEXT_MUTED` für disabled
  (`inactive`).
- `text_color`, `hyperlink_color` (`ACCENT`), `slider_rail_height`
  `6.0`, `item_spacing` / `window_margin` aus Theme.
- Felder: `visuals.text_edit_*`/`extreme_bg_color` → `FIELD`;
  ComboBox nutzt dieselben Widget-Fills.

### Panel-für-Panel

- **Top (`show_top_panel`)**: Visualizer-Frame: Fill `BG_EXTREME`,
  `corner_radius RADIUS_LG`, dünner `BORDER`-Rahmen, innerer
  Margin wie bisher. Meldungszeile in `theme::STATUS`. Seek-Zeiten
  in `TEXT_SECONDARY`; Slider über `Visuals` (Rail muted,
  Handle Amber).
- **Transport (`transport.rs::show_controls`)**: alle Buttons
  `min_size TRANSPORT_BUTTON_SIZE`, `corner_radius RADIUS_MD`,
  `TEXT_PRIMARY`. Play/Pause: Fill `ACCENT`, Text `ACCENT_TEXT`,
  Hover `ACCENT_HOVER`, Active `ACCENT_ACTIVE`; disabled → muted
  (egui-Disabled-Fill). Shuffle/Repeat: selected → Fill
  `ROW_CURRENT`, Text `ACCENT`, Rahmen `ACCENT`; unselected →
  `SURFACE`/`TEXT_PRIMARY`. Hover → `SURFACE_RAISED`. Enabled-
  Logik (`TransportEnabled`) unverändert.
- **Zentral (`show_central_panel`)**: Überschrift via `heading::show`
  (`FONT_HEADING`). Titel `FONT_TITLE`, strong, `TEXT_PRIMARY`,
  `wrap` (kein Clipping bei Resize). Meta-Zeilen `FONT_SUBTITLE`,
  `TEXT_SECONDARY`. Status: „Läuft"/„Verbinde …" in `ACCENT`,
  „Pausiert"/„Verbindung wird wiederhergestellt …" in
  `TEXT_SECONDARY`. Position-Zeile wie bisher formatiert (Radio:
  `Position: {pos} / --:--`). Leerer Zustand in `TEXT_MUTED`.
  `heading::show`: Label mit `FONT_HEADING`, strong, Primärfarbe,
  danach `separator()` und die bisherigen Abstände.
- **Rechts — EQ (`equalizer_panel.rs`)**: Überschrift wie oben.
  ComboBox + Buttons über `Visuals`; „Als Standard markieren"/
  „Zurücksetzen" normale Buttons. EQ-Regler: Rail muted, Handle
  Amber (über Widget-Visuals bzw. vorhandene Slider-Optionen),
  Gain-Label `TEXT_PRIMARY` (wenn `gain != 0`), Frequenz-Label
  `TEXT_SECONDARY`. `slider_layout`-Geometrie unverändert.
  Preset-Management: Felder `FIELD`, Buttons normal; Status in
  `theme::STATUS`. „Eigenes Preset"-Beschriftung `FONT_SUBTITLE`
  strong, `TEXT_PRIMARY`.
- **Rechts — Lautstärke (`transport.rs::show_volume_column`)**:
  Geometrie unverändert. Label „Lautstärke" 16 px strong
  `TEXT_PRIMARY`; Handle Amber wie EQ; Prozent-Label
  `TEXT_SECONDARY`.
- **Rechts — Einstellungen (`settings_panel.rs`)**: Überschrift
  wie oben; „Visualisierung" strong, `TEXT_PRIMARY`. Balken-/
  Stil-Auswahl als segmentierte Buttons (`Button::selectable`):
  selected → Fill `ACCENT`, Text `ACCENT_TEXT`; unselected →
  `SURFACE`/`TEXT_PRIMARY`, Hover `SURFACE_RAISED`. Checkbox
  „Lautstärke merken" wie bisher (Fill über `Visuals`). Status-
  und Gerätezeile in `theme::STATUS`/`TEXT_SECONDARY`.
- **Unten — Tabs (`show_bottom_panel`)**: Tabs als
  `Button::selectable` mit Theme-Fill (selected Amber /
  `ACCENT_TEXT`, unselected `SURFACE` / `TEXT_PRIMARY`, Hover
  `SURFACE_RAISED`), `RADIUS_MD`, Höhe `BUTTON_HEIGHT`. Klick-
  Verhalten und `BottomView`-Wechsel unverändert. Kein
  `heading::show` für die Tabs (Mockup: Tabs statt Überschrift);
  die Panels behalten ihre eigenen Überschriften („Playlist" /
  „Radiosender") wie bisher.
- **Unten — Playlist (`playlist_panel.rs`)**: Toolbar-Buttons
  normal; ComboBox `FIELD`. Spaltenkopf: strong, `TEXT_SECONDARY`.
  Zeilen: normal transparent/`BG_PANEL`; selected → `ROW_SELECTED`;
  current (laufend) → `ROW_CURRENT` + Primär-Text; fehlende Datei
  in `DANGER` (unverändert). Truncation, Drag-&-Drop,
  Multi-Select unverändert. `ROW_HEIGHT` 28.
- **Unten — Radio (`radio_panel.rs`)**: wie Playlist; zusätzlich
  Spaltenkopf wie im Mockup (`Sender` / `Genre` / `Stream-URL`,
  strong, `TEXT_SECONDARY`) oberhalb der ScrollArea. Status in
  `theme::STATUS`. ✕-Buttons `RADIUS_SM`. `ROW_HEIGHT` 28.
- **Dialoge** (alle `egui::Window`): erben Fenster-/Feld-Fills
  aus `Visuals`; Buttons normal. Keine Handler-Änderungen.

### Tests

- Neue `theme`-Tests: Akzent ≠ Surface, selected ≠ normal ≠
  disabled (`TEXT_MUTED` ≠ `TEXT_PRIMARY`), `FONT_HEADING >
  FONT_BODY`, `ROW_CURRENT` und `ROW_SELECTED` verschieden,
  `STATUS` ohne Akzentanteil (Secondary, nicht `ACCENT`).
- Alle Logik-Tests unverändert grün; nur die oben aufgeführten
  Wert-Tests angepasst.
- Verifikation: `cargo test --workspace`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo fmt --check`. Manuelle Prüfung (nicht headless):
  Resize-Verhalten, Hover/Disabled-Zustände, Seek, EQ, Radio-
  Verbindungsstatus.

## Offene Baustellen für den Umsetzer

- Exakte egui-0.38-Feldnamen für Slider-Handle-/Rail- und
  TextEdit-Visuals vor dem Coden per Context7 prüfen
  (`widgets.*`, `text_edit_*`, `selection`).
- Falls egui 0.38 Slider-Handles nicht über `Visuals` färbbar
  ist: Handles unverändert lassen (Rail/Buttons/Tabs tragen das
  Theme) — kein Custom-Drawing einführen.
- Falls `Button::selectable` für Tabs/Auswahl unerwartet
  layoutverschiebend wirkt (z. B. bei schmalem Panel), auf
  `selectable_label` mit Theme-`Visuals`-Selection-Fill
  zurückfallen.
- RGB-Feinabstimmung innerhalb der Palette ist Baustellen-
  Entscheidung, solange Kontraste/Zustands-Unterscheidbarkeit
  erhalten bleiben.
