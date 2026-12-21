# Multi-Select Playlist Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mehrere Playlist-Einträge per Klick (Strg/Shift) und Shift+Pfeiltasten markieren und per „Eintrag entfernen" gemeinsam löschen.

**Architecture:** Reine, egui-freie `RowSelection`-Logik in `crates/gui/src/playlist_panel.rs` (Menge + Anker + Cursor) ersetzt `App::selected_row`; das Panel verdrahtet Klick-Modifier, Pfeiltasten und Toolbar-Löschen, `Playlist::remove`/`move_entry` bleiben unverändert.

**Tech Stack:** Rust, eframe/egui 0.38 (`ui.input(|i| i.modifiers)`, `ctx.input_mut` + `consume_key`, `Response::scroll_to_me`).

**Spec:** `docs/superpowers/specs/2026-12-21-multi-select-playlist-design.md` (vom Nutzer freigegeben)

## Global Constraints

- Deutscher UI-Text, Statusmeldungen wie bisher in `app.playlist_status`.
- Einzelauswahl, Doppeltipp-Wiedergabe, ✕-Einzellöschung, Drag-&-Drop-Umordnen unverändert in Verhalten.
- Auswahl ist Laufzeit-Zustand, wird nicht persistiert.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check` müssen grün sein.

## Review Focus

- Shift+Klick ohne vorherige Markierung (kein Anker) verhält sich wie normaler Klick, stürzt nicht ab.
- Strg+Klick auf bereits markierte Zeile wählt sie ab, ohne andere zu stören.
- Pfeiltasten in Textfeldern (Dialoge) müssen ins Feld gehen, nicht in die Auswahl.
- Shift+Pfeiltaste am Listenende löscht keine Markierung und bleibt auf der letzten Zeile.
- Löschen mehrerer Einträge entfernt genau die markierten, in der richtigen Reihenfolge.

---

### Task 1: `RowSelection` — reine Auswahl-Logik

**Files:**
- Modify: `crates/gui/src/playlist_panel.rs` (neuer `RowSelection`-Typ + Tests im `tests`-Modul)

**Interfaces:**
- Produces: `RowSelection { indices: BTreeSet<usize>, anchor: Option<usize>, cursor: Option<usize> }` mit `new()`, `is_selected(usize) -> bool`, `selected() -> Vec<usize>` (aufsteigend), `is_empty() -> bool`, `clear()`, `select_single(usize)`, `click(usize, shift: bool, ctrl: bool)`, `move_cursor(delta: i32, total: usize, extend: bool) -> Option<usize>` (neuer Cursor, `None` bei leerer Liste), `retain_valid(total: usize)`, `remove_index(usize)`, `move_entry(from, to: usize)`.

- [ ] **Step 1: Failing tests** — `click_normal_markiert_nur_diese_zeile`, `click_ctrl_fuegt_hinzu_und_wählt_ab`, `click_shift_markiert_bereich_additiv`, `click_shift_ohne_anker_verhält_sich_wie_normal`, `pfeiltaste_ohne_shift_markiert_einzelne_zeile`, `shift_pfeiltaste_markiert_zusätzlich`, `shift_pfeiltaste_am_listenende_bleibt_stehen`, `move_entry_verschiebt_markierung`, `remove_index_rückt_höhere_indizes_nach`, `retain_valid_entfernt_ungültige_indizes`.
- [ ] **Step 2: Run** `cargo test -p gui RowSelection` (bzw. die Testnamen) — Expected: FAIL (Typ fehlt).
- [ ] **Step 3: Implement** `RowSelection` minimal wie oben; `click`: Ctrl-Vorrang, sonst Shift-Bereich ab `anchor` (additiv, `cursor` setzen, `anchor` unverändert), sonst `select_single`. `move_cursor`: ohne Cursor ↓→0 / ↑→`total-1`; mit Cursor `clamp(cursor+delta)`; `extend` fügt hinzu, sonst `select_single`.
- [ ] **Step 4: Run** — Expected: PASS.

### Task 2: Zustand in `App` und Einzel-Markierungen migrieren

**Files:**
- Modify: `crates/gui/src/app.rs` (`selected_row` → `selection: RowSelection`, Init `RowSelection::new()`).
- Modify: `crates/gui/src/playlist_panel.rs` — alle `app.selected_row = None` → `app.selection.clear()`; `play_from_index` → `select_single(track_index)`; `remove_entry` (✕) → `Playlist::remove` + `selection.remove_index(index)`; Toolbar: `can_remove`/`"Eintrag entfernen"` bleibt vorerst einzeln (Task 3 ersetzt es), `show()`: `is_selected` via `selection.is_selected(index)`, `retain_valid(total)` statt Einzel-Check; `pending_select`/`pending_move` und Request-Repaint analog.

- [ ] **Step 1:** Kompiliere die Migration (temporär mit `selected_indices().first()` im Toolbar-Handler, wird in Task 3 ersetzt).
- [ ] **Step 2: Run** `cargo test -p gui` — Expected: PASS (bestehende Tests, inkl. `text_cell`-Klick-Test).

### Task 3: Klick-Modifier + Mehrfach-Löschen in der Toolbar

**Files:**
- Modify: `crates/gui/src/playlist_panel.rs` (`show_toolbar`, `show`, `remove_entry` → `remove_selected`).

**Interfaces:**
- Consumes: `RowSelection::click`, `selected()`, `clear()`.
- Produces: `remove_selected(app: &mut App)` — entfernt alle markierten Indizes absteigend, Meldung „1 Eintrag entfernt." / „N Einträge entfernt.", Auswahl danach leer.

- [ ] **Step 1: Write test** `remove_selected`-Logik nur über `RowSelection` abgedeckt (Task 1); Toolbar-Verhalten manuell per GUI-Check verifizieren.
- [ ] **Step 2: Implement** — `pending_select: Option<(usize, egui::Modifiers)>`, Modifier vor `show_rows` per `ui.input(|i| i.modifiers)` erfassen; nach der Liste `selection.click(index, modifiers.shift, modifiers.ctrl)` + `request_repaint()` bei Änderung. Toolbar-Button „Eintrag entfernen" aktiviert, sobald `!selection.selected().is_empty()` und alle Indizes gültig; Klick → `remove_selected`.
- [ ] **Step 3: Run** `cargo test -p gui` — Expected: PASS.

### Task 4: Pfeiltasten und Scrollen

**Files:**
- Modify: `crates/gui/src/playlist_panel.rs` (`show`, vor `show_rows`).

**Interfaces:**
- Consumes: `RowSelection::move_cursor`.

- [ ] **Step 1: Implement** — Wenn kein Widget fokussiert ist (`ctx.memory(|m| m.focused().is_none()`), in `input_mut`: erst `consume_key(Modifiers::SHIFT, ArrowDown/Up)` (extend), dann `consume_key(Modifiers::NONE, …)` (einzel). `move_cursor(±1, total, extend)`; bei geändertem Cursor `scroll_to_row = Some(cursor)`; in der Zeilen-Schleife bei `index == scroll_to_row` `row_inner.response.scroll_to_me(None)` aufrufen; danach `request_repaint()`. Zeilen-Zähler erst nach `show_toolbar` (Toolbar darf Pfeiltasten nicht konsumieren; Pfeil-Handling nur, wenn Playlist + Titel vorhanden).
- [ ] **Step 2: Run** `cargo test -p gui` — Expected: PASS. Manueller GUI-Check: Pfeil + Shift+Pfeil, Scrollen ans Listenende, Dialog-Textfeld ungestört.

### Task 5: Umordnen und finale Verifikation

**Files:**
- Modify: `crates/gui/src/playlist_panel.rs` (`pending_move` → `selection.move_entry(from, to)` statt Einzel-Check).

- [ ] **Step 1: Implement** `move_entry`-Verdrahtung.
- [ ] **Step 2: Run** `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --check` — Expected: alles grün.
- [ ] **Step 3: Commit** (nur betroffene Pfade): `git add crates/gui/src/app.rs crates/gui/src/playlist_panel.rs docs/superpowers/specs/2026-12-21-multi-select-playlist-design.md docs/superpowers/plans/2026-12-21-multi-select-playlist.md && git commit -m "feat(gui): multi-select playlist entries (ctrl/shift click, shift+arrows)"`.
