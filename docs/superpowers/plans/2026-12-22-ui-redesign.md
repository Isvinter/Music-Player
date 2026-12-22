# UI-Redesign (Amber-Theme) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Restyle the existing egui UI into a warm amber theme with centralized theme constants, without changing any functionality, audio behavior, or persistence.

**Architecture:** A new `crates/gui/src/theme.rs` holds every color, font size, spacing, radius, and dimension. `apply_theme` maps it onto `egui::Visuals` (egui 0.38.1, verified against the vendored crate source; Context7 was unavailable — invalid API key — so field names come from `~/.cargo/registry/src/*/egui-0.38.1/src/style/`); panels add only local `.fill()/.stroke()/.corner_radius()` where `Visuals` alone cannot express a state (play button, tabs, selected/current rows). No custom drawing beyond the existing visualizer.

**Tech Stack:** Rust, eframe/egui 0.38.1, existing workspace (`crates/gui`, `crates/core` untouched).

**Spec:** `docs/superpowers/specs/2026-12-22-ui-redesign-design.md`

## Global Constraints

- No changes in `crates/core`; no new dependencies; no assets, web views, textures, blur, shadows, or animated transitions.
- Layout unchanged: top = visualizer/seek/transport, right = EQ + volume + settings, bottom = tabs + list, central = current track/station. Panel IDs, default/min/max sizes unchanged (top 170/130, right 460/400/560, bottom 380/140).
- Playback semantics unchanged: seek only for tracks with duration (never radio), seek only on click/`drag_stopped()`, volume persistence only on click/`drag_stopped()`, repaint only while `playing/draining/connecting/reconnecting` (≈30 fps).
- Visualizer aggregation, bar counts (16/32/64), gradient stops, and update frequency unchanged; only flat color becomes amber.
- Unchanged pinned dimensions: `TRANSPORT_BUTTON_SIZE = vec2(72.0, 36.0)`, `VOLUME_HEADER_HEIGHT = 24.0`, `SLIDER_HEIGHT = 150.0`, `VOLUME_WIDTH = 72.0`, `VOLUME_GAP = 16.0`, `SLIDER_GAP = 4.0`, `TOP_*` reserves.
- Work only on branch `feat/ui-redesign-theme`; merge/push only after verification and user confirmation.

## Review Focus

1. **Narrow window / small panels** — restyled rows and headers must truncate instead of overlapping. Pinned by existing column-width guards (`max(80.0)`) plus a theme-level test that `ROW_HEIGHT`/`FONT_*` are positive; manual resize check in Task 6.
2. **Selected vs. currently playing row** — must remain visually distinct after recoloring. Pinned by `ROW_CURRENT != ROW_SELECTED` test (Task 1) and manual check (Task 6).
3. **Disabled transport in radio mode** — amber restyle must not enable seek/shuffle/repeat. Pinned by the untouched `TransportEnabled` tests (Task 3 runs them).
4. **Play button vs. other transport buttons** — accent fill with dark text must stay legible and distinct from shuffle/repeat selected state. Pinned by `ACCENT_TEXT != TEXT_PRIMARY` test (Task 1) and manual check.
5. **Slider handles (EQ/volume)** — if egui 0.38.1 does not color handles via `Visuals`, leave handles unchanged rather than introducing custom drawing. Pinned by the Task 4 verification step (compile + existing slider-layout test); manual check in Task 6.

---

### Task 1: Central theme module

**Files:**
- Create: `crates/gui/src/theme.rs`
- Modify: `crates/gui/src/main.rs` (register `mod theme;`)

**Interfaces:**
- Produces (all `pub const`, `egui::Color32` unless noted):
  `BG_WINDOW`, `BG_PANEL`, `BG_EXTREME`, `SURFACE`, `SURFACE_RAISED`, `FIELD`, `BORDER`, `BORDER_STRONG`, `TEXT_PRIMARY`, `TEXT_SECONDARY`, `TEXT_MUTED`, `ACCENT`, `ACCENT_HOVER`, `ACCENT_ACTIVE`, `ACCENT_TEXT`, `ROW_CURRENT`, `ROW_SELECTED` (= `SURFACE_RAISED`), `DANGER`, `STATUS` (= `TEXT_SECONDARY`).
  `FONT_HEADING: f32 = 20.0`, `FONT_TITLE: f32 = 28.0`, `FONT_SUBTITLE: f32 = 14.0`, `FONT_BODY: f32 = 14.0`, `SPACING_ITEM: egui::Vec2 = vec2(10.0, 6.0)`, `SPACING_WINDOW_MARGIN: egui::Margin = Margin::symmetric(12, 8)`, `RADIUS_SM: f32 = 4.0`, `RADIUS_MD: f32 = 6.0`, `RADIUS_LG: f32 = 8.0`, `ROW_HEIGHT: f32 = 28.0`, `BUTTON_HEIGHT: f32 = 32.0`.
  Exact RGB values are those in the spec's palette table.

- [ ] **Step 1: Write the failing tests** in `theme.rs` (`#[cfg(test)] mod tests`):

  ```rust
  #[test]
  fn akzent_ist_von_flaechen_und_text_unterscheidbar() {
      assert_ne!(ACCENT, SURFACE);
      assert_ne!(ACCENT, TEXT_PRIMARY);
      assert_ne!(ACCENT_TEXT, TEXT_PRIMARY);
      assert_ne!(ACCENT_HOVER, ACCENT);
      assert_ne!(ACCENT_ACTIVE, ACCENT);
  }

  #[test]
  fn ausgewahlte_und_laufende_zeile_unterscheiden_sich() {
      assert_ne!(ROW_CURRENT, ROW_SELECTED);
      assert_eq!(ROW_SELECTED, SURFACE_RAISED);
  }

  #[test]
  fn status_ist_kein_akzent() {
      assert_eq!(STATUS, TEXT_SECONDARY);
      assert_ne!(STATUS, ACCENT);
  }

  #[test]
  fn deaktiviert_ist_nicht_primär_und_überschrift_größer_als_body() {
      assert_ne!(TEXT_MUTED, TEXT_PRIMARY);
      assert!(FONT_HEADING > FONT_BODY);
      assert!(FONT_TITLE > FONT_HEADING);
      assert!(ROW_HEIGHT > 0.0 && RADIUS_MD > 0.0);
  }
  ```

- [ ] **Step 2: Run tests to verify they fail**

  Run: `cargo test -p gui theme::`
  Expected: FAIL — module `theme` does not exist yet (compile error).

- [ ] **Step 3: Implement `theme.rs`** with the constants above (module doc: single source of truth for colors/sizes; panels must not hardcode `from_rgb` except visualizer gradient stops).

- [ ] **Step 4: Register the module** in `main.rs` (`mod theme;` in alphabetical position).

- [ ] **Step 5: Run tests to verify they pass**

  Run: `cargo test -p gui theme::`
  Expected: PASS (4 tests).

- [ ] **Step 6: Commit**

  ```bash
  git add crates/gui/src/theme.rs crates/gui/src/main.rs
  git commit -m "feat(gui): central theme constants for amber redesign"
  ```

---

### Task 2: Global theme application, headings, central info field

**Files:**
- Modify: `crates/gui/src/app.rs` (`apply_theme`, `show_top_panel` visualizer frame, `show_central_panel`; delete `STATUS_COLOR` and its test)
- Modify: `crates/gui/src/heading.rs`
- Modify (import migration only): `crates/gui/src/playlist_panel.rs`, `crates/gui/src/radio_panel.rs`, `crates/gui/src/equalizer_panel.rs`, `crates/gui/src/settings_panel.rs` — replace `STATUS_COLOR` imports/usages with `crate::theme::STATUS` (behavioral change lands in Tasks 4–5; this task only keeps the build green).

**Interfaces:**
- Consumes: all `theme::*` constants from Task 1.
- Produces: `apply_theme(ctx: &egui::Context)` with the amber `Visuals` (see Step 3); `heading::show(ui, text)` using `theme::FONT_HEADING`.

- [ ] **Step 1: Write the failing test** — in `heading.rs` replace the existing size test with:

  ```rust
  #[test]
  fn ueberschriften_sind_groesser_und_fett() {
      assert_eq!(crate::theme::FONT_HEADING, 20.0);
      assert!(crate::theme::FONT_HEADING > crate::theme::FONT_BODY);
  }
  ```

  and delete the `heading::HEADING_FONT_SIZE` constant (panels use `theme::FONT_HEADING` directly).

- [ ] **Step 2: Run test to verify it fails**

  Run: `cargo test -p gui heading::`
  Expected: FAIL — `FONT_HEADING` (20.0) assertion vs. old constant / compile error after removing it.

- [ ] **Step 3: Implement `apply_theme`** in `app.rs` on `egui::Visuals::dark()`:

  - Fills: `panel_fill = BG_PANEL`, `window_fill = BG_WINDOW`, `extreme_bg_color = BG_EXTREME`, `text_edit_bg_color = Some(FIELD)`, `faint_bg_color = BG_EXTREME`, `window_stroke = Stroke::new(1.0, BORDER)`, `window_corner_radius = RADIUS_LG`, `window_shadow = Shadow::NONE` (no shadows), `popup_shadow = Shadow::NONE`, `hyperlink_color = ACCENT`, `warn_fg_color = ACCENT`, `error_fg_color = DANGER`, `disabled_alpha = 0.45`, `weak_text_color = Some(TEXT_SECONDARY)`, `slider_trailing_fill = true`, `handle_shape = HandleShape::Circle`.
  - `widgets.noninteractive`: `bg_fill = BG_PANEL`, `weak_bg_fill = BG_PANEL`, `bg_stroke = Stroke::new(1.0, BORDER)`, `fg_stroke = Stroke::new(1.0, TEXT_SECONDARY)`, `corner_radius = RADIUS_MD`.
  - `widgets.inactive`: `bg_fill = SURFACE`, `weak_bg_fill = SURFACE`, `bg_stroke = Stroke::new(1.0, BORDER)`, `fg_stroke = Stroke::new(1.0, TEXT_PRIMARY)`, `corner_radius = RADIUS_MD`.
  - `widgets.hovered`: `bg_fill = SURFACE_RAISED`, `weak_bg_fill = SURFACE_RAISED`, `bg_stroke = Stroke::new(1.0, BORDER_STRONG)`, `fg_stroke = Stroke::new(1.0, TEXT_PRIMARY)`, `corner_radius = RADIUS_MD`.
  - `widgets.active`: `bg_fill = ACCENT_ACTIVE`, `weak_bg_fill = ACCENT_ACTIVE`, `bg_stroke = Stroke::new(1.0, ACCENT)`, `fg_stroke = Stroke::new(1.0, ACCENT_TEXT)`, `corner_radius = RADIUS_MD`. (Slider handle color follows the active widget visuals; verify in Task 4.)
  - `widgets.open`: like `inactive` but `bg_fill = FIELD`.
  - `selection`: `bg_fill = ACCENT`, `stroke = Stroke::new(1.0, ACCENT_TEXT)`.
  - Style: `spacing.item_spacing = SPACING_ITEM`, `window_margin = SPACING_WINDOW_MARGIN`, `slider_rail_height = 6.0`.

- [ ] **Step 4: Restyle `show_central_panel` and the top-panel visualizer frame**

  - Visualizer frame: `fill(BG_EXTREME)`, `stroke(Stroke::new(1.0, BORDER))`, `corner_radius(RADIUS_LG)`, inner margin unchanged (8). Message row: `ui.colored_label(theme::STATUS, …)`; delete `app::STATUS_COLOR` and its test `status_farbe_ist_neutral_grau_ohne_orange` (covered now by `theme` tests).
  - Central panel: title `RichText::new(…).strong().size(theme::FONT_TITLE).color(theme::TEXT_PRIMARY).wrap()`; meta lines (`Genre:`/`Künstler:`/`Album:`/`Position:`) `size(theme::FONT_SUBTITLE).color(theme::TEXT_SECONDARY)`; status line: `"Läuft"` and `"Verbinde …"` in `theme::ACCENT`, `"Pausiert"` and `"Verbindung wird wiederhergestellt …"` in `theme::TEXT_SECONDARY`; empty-state label in `theme::TEXT_MUTED`. All texts, formats, and branches unchanged.

- [ ] **Step 5: Migrate `STATUS_COLOR` usages** in the four panels listed above to `crate::theme::STATUS` (imports + `colored_label` calls only).

- [ ] **Step 6: Run tests**

  Run: `cargo test -p gui`
  Expected: PASS (no logic tests changed except the removed `STATUS_COLOR` test and heading test).

- [ ] **Step 7: Commit**

  ```bash
  git add crates/gui/src/app.rs crates/gui/src/heading.rs crates/gui/src/playlist_panel.rs crates/gui/src/radio_panel.rs crates/gui/src/equalizer_panel.rs crates/gui/src/settings_panel.rs
  git commit -m "feat(gui): apply amber visuals and restyle central panel"
  ```

---

### Task 3: Transport controls, seek labels, volume column

**Files:**
- Modify: `crates/gui/src/transport.rs` (`show_controls`, `show_seek`, `show_volume_column`; update `VOLUME_LABEL` tests)

**Interfaces:**
- Consumes: `theme::{ACCENT, ACCENT_HOVER, ACCENT_ACTIVE, ACCENT_TEXT, ROW_CURRENT, SURFACE, SURFACE_RAISED, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_MUTED, RADIUS_MD, BUTTON_HEIGHT}`.
- Produces: `VOLUME_LABEL = "Lautstärke"`, `VOLUME_LABEL_FONT_SIZE = 16.0` (unchanged value), `VOLUME_LABEL_COLOR = theme::TEXT_PRIMARY`.

- [ ] **Step 1: Update the failing tests** — replace `volume_label_ist_ausgeschrieben_hell_und_16_px_wie_der_titel` with assertions `VOLUME_LABEL == "Lautstärke"`, `VOLUME_LABEL_FONT_SIZE == 16.0`, `VOLUME_LABEL_COLOR == theme::TEXT_PRIMARY`. Also add `#[test] fn play_button_akzent_unterscheidet_sich_von_unausgewählten_button()` asserting `theme::ACCENT != theme::SURFACE` (guards the accent fill used below).

- [ ] **Step 2: Run tests to verify they fail**

  Run: `cargo test -p gui transport::`
  Expected: FAIL on the new `VOLUME_LABEL` assertions (still `"Volume"`).

- [ ] **Step 3: Implement**

  - `VOLUME_LABEL = "Lautstärke"`, `VOLUME_LABEL_COLOR = theme::TEXT_PRIMARY`.
  - `show_controls`: every button gets `.min_size(TRANSPORT_BUTTON_SIZE).corner_radius(theme::RADIUS_MD)`; fill/stroke are set explicitly only where `Visuals` cannot express the state:
    - Play/Pause: `.fill(theme::ACCENT).stroke(Stroke::new(1.0, theme::ACCENT))` with text color via `.text_color(theme::ACCENT_TEXT)` — check the `Button` API in egui 0.38.1 (`text_color` exists on `Button`); hover/active keep the accent family through `Visuals` (do not override hover separately — a single `.fill()` overrides all states, so hover/active distinction for the play button comes from `Visuals` only if the fill is *not* set; if `.fill()` is set, accept a flat accent and rely on the `ACCENT` fill itself as the active indicator — do not add custom hover handling).
    - Shuffle/Repeat: `selected` → `.fill(theme::ROW_CURRENT).stroke(Stroke::new(1.0, theme::ACCENT)).text_color(theme::ACCENT)`; unselected → `.fill(theme::SURFACE).stroke(Stroke::new(1.0, theme::BORDER)).text_color(theme::TEXT_PRIMARY)`.
    - Previous/Next: `.fill(theme::SURFACE).stroke(Stroke::new(1.0, theme::BORDER)).text_color(theme::TEXT_PRIMARY)`.
    - All click handlers, `on_hover_text`, and `enabled_for` calls unchanged.
  - `show_seek`: time labels `RichText::…size(theme::FONT_SUBTITLE).color(theme::TEXT_SECONDARY)`; slider unchanged otherwise (rail/handle via `Visuals`).
  - `show_volume_column`: label uses `theme::TEXT_PRIMARY` (via updated constant), percentage label `color(theme::TEXT_SECONDARY)`; geometry, persistence-on-click/release, and `enabled_for` unchanged.

- [ ] **Step 4: Run tests**

  Run: `cargo test -p gui transport::`
  Expected: PASS, including all untouched `TransportEnabled` tests (radio mode still disables seek/shuffle/repeat).

- [ ] **Step 5: Commit**

  ```bash
  git add crates/gui/src/transport.rs
  git commit -m "feat(gui): amber transport and volume styling"
  ```

---

### Task 4: Visualizer flat color, EQ panel, settings panel

**Files:**
- Modify: `crates/gui/src/visualizer.rs` (`FLAT_COLOR` only)
- Modify: `crates/gui/src/equalizer_panel.rs` (slider labels, preset-management status already migrated; heading via `heading::show`)
- Modify: `crates/gui/src/settings_panel.rs` (bar-count/style selection buttons, label colors)

**Interfaces:**
- Consumes: `theme::*` from Task 1.
- Produces: `visualizer::FLAT_COLOR = theme::ACCENT` (kept as a named alias for the existing tests).

- [ ] **Step 1: Write the failing test** in `visualizer.rs`:

  ```rust
  #[test]
  fn flache_farbe_ist_der_akzent() {
      assert_eq!(FLAT_COLOR, crate::theme::ACCENT);
  }
  ```

- [ ] **Step 2: Run test to verify it fails**

  Run: `cargo test -p gui visualizer::`
  Expected: FAIL — `FLAT_COLOR` is still `(80, 170, 255)`.

- [ ] **Step 3: Implement**

  - `FLAT_COLOR = crate::theme::ACCENT`; gradient stops untouched. Bar corner radius stays `2`.
  - `equalizer_panel`: gain labels `RichText::…color(TEXT_PRIMARY)` when `gain != 0.0`, else `TEXT_SECONDARY`; frequency labels `TEXT_SECONDARY`. „Eigenes Preset" label: `.strong().size(theme::FONT_SUBTITLE).color(theme::TEXT_PRIMARY)`. Buttons/ComboBox/TextEdits: no local styling (Visuals). `slider_layout` and `show_eq_band` geometry unchanged. Verify slider handles take the active-widget color: render one frame in the existing `volume_slider_startet_auf_gleicher_hoehe…` test context — if handles do not follow `Visuals`, leave them as-is (spec fallback) and do not introduce custom drawing.
  - `settings_panel`: replace the four `selectable_label` calls (16/32/64, flach/Verlauf) with `ui.selectable(true/false, …)`-style `Button::selectable(selected, text).min_size(vec2(0.0, theme::BUTTON_HEIGHT)).corner_radius(theme::RADIUS_MD)` with `.fill(theme::ACCENT).text_color(theme::ACCENT_TEXT)` when selected and `.fill(theme::SURFACE).text_color(theme::TEXT_PRIMARY)` otherwise; keep the exact click guards (`&& app.visualizer_bars != bars`, etc.) and `persist_settings()` calls. „Visualisierung" label: strong, `TEXT_PRIMARY`. Device/status lines: `TEXT_SECONDARY`. Checkbox unchanged.

- [ ] **Step 4: Run tests**

  Run: `cargo test -p gui`
  Expected: PASS, including `slider_layout_*`, `volume_slider_startet_…`, and all preset/settings persistence tests.

- [ ] **Step 5: Commit**

  ```bash
  git add crates/gui/src/visualizer.rs crates/gui/src/equalizer_panel.rs crates/gui/src/settings_panel.rs
  git commit -m "feat(gui): amber visualizer and settings/EQ styling"
  ```

---

### Task 5: Bottom tabs and table rows

**Files:**
- Modify: `crates/gui/src/app.rs` (`show_bottom_panel` tabs only)
- Modify: `crates/gui/src/playlist_panel.rs` (`ROW_HEIGHT`, header, row fills, ✕ button radius)
- Modify: `crates/gui/src/radio_panel.rs` (`ROW_HEIGHT`, new header row, row fills, ✕ button radius)

**Interfaces:**
- Consumes: `theme::{ROW_HEIGHT, ROW_CURRENT, ROW_SELECTED, SURFACE, SURFACE_RAISED, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_MUTED, ACCENT, ACCENT_TEXT, BORDER, RADIUS_MD, RADIUS_SM, BUTTON_HEIGHT}`.
- Produces: both panels use `theme::ROW_HEIGHT` (28.0) instead of their local `ROW_HEIGHT = 24.0` constants; `show_bottom_panel` tabs are `Button::selectable`.

- [ ] **Step 1: Write the failing tests** — in `playlist_panel.rs` add:

  ```rust
  #[test]
  fn zeilenhoehe_kommt_aus_dem_theme() {
      assert_eq!(ROW_HEIGHT, crate::theme::ROW_HEIGHT);
      assert_eq!(ROW_HEIGHT, 28.0);
  }
  ```

  and the same test in `radio_panel.rs`. (Both currently define `const ROW_HEIGHT: f32 = 24.0`.)

- [ ] **Step 2: Run tests to verify they fail**

  Run: `cargo test -p gui -- row_height` (or `cargo test -p gui` if the filter matches nothing)
  Expected: FAIL — local constants are still `24.0`.

- [ ] **Step 3: Implement**

  - `app.rs::show_bottom_panel`: replace the two `selectable_label` tabs with `Button::selectable(selected, "Playlists"/"Radiosender").min_size(vec2(120.0, theme::BUTTON_HEIGHT)).corner_radius(theme::RADIUS_MD)`; selected → `.fill(theme::ACCENT).text_color(theme::ACCENT_TEXT)`, unselected → `.fill(theme::SURFACE).text_color(theme::TEXT_PRIMARY)`; keep the `.clicked()` → `bottom_view` assignments. If `Button::selectable` shifts the tab row unexpectedly at narrow widths, fall back to `selectable_label` (spec fallback) and rely on `Visuals::selection` (`ACCENT`/`ACCENT_TEXT`) for the selected state.
  - `playlist_panel`: `ROW_HEIGHT = crate::theme::ROW_HEIGHT` (keep the local name; `show_rows`, `text_cell`, `row_rect_for_target` tests keep working). `header_cell`: `.strong().color(theme::TEXT_SECONDARY)`. Row frame: current → `theme::ROW_CURRENT` + title `color(theme::TEXT_PRIMARY)`; selected → `theme::ROW_SELECTED`; else no fill. Missing-file title color → `theme::DANGER` (value unchanged). ✕ button: `.small().corner_radius(theme::RADIUS_SM)`. Grip label color `theme::TEXT_MUTED`. Empty-state labels `TEXT_MUTED`. Toolbar buttons/ComboBox: no local styling.
  - `radio_panel`: same `ROW_HEIGHT`/`ROW_SELECTED`/`ROW_CURRENT` treatment. Add a header row above the `ScrollArea` (outside it, like `playlist_panel::show_header`): `header_cell`-style cells for `Sender` (stretching name width), `Genre`, `Stream-URL`, and an empty cell for the ✕ column, strong, `TEXT_SECONDARY`, height `theme::ROW_HEIGHT`. Selected/current name text: `color(theme::TEXT_PRIMARY)`; other cells `TEXT_SECONDARY`. ✕ button: `.small().corner_radius(theme::RADIUS_SM)`.

- [ ] **Step 4: Run tests**

  Run: `cargo test -p gui`
  Expected: PASS, including the `text_cell` click test, `row_rect_for_target` tests, and radio `or_dash`/validation tests.

- [ ] **Step 5: Commit**

  ```bash
  git add crates/gui/src/app.rs crates/gui/src/playlist_panel.rs crates/gui/src/radio_panel.rs
  git commit -m "feat(gui): amber tabs and table rows with headers"
  ```

---

### Task 6: Full verification and manual check

**Files:** none (verification only; fix only if a check fails).

- [ ] **Step 1: Run the full suite**

  Run: `cargo test --workspace`
  Expected: all tests PASS (151 baseline tests plus the new theme/visualizer/row-height tests, minus the one removed `STATUS_COLOR` test).

- [ ] **Step 2: Run clippy**

  Run: `cargo clippy --workspace --all-targets -- -D warnings`
  Expected: no warnings.

- [ ] **Step 3: Check formatting**

  Run: `cargo fmt --check`
  Expected: no diffs (run `cargo fmt` first if needed, then re-run Steps 1–2).

- [ ] **Step 4: Confirm no core changes**

  Run: `git diff --stat main -- crates/core Cargo.lock`
  Expected: empty (only `crates/gui` and `docs/` changed).

- [ ] **Step 5: Manual check** (`cargo run -p gui`, cannot be automated headless):

  - Start, resize to minimum (`720×480`) and back: no overlapping/clipped widgets; panels keep their sizes across frames.
  - Play/Pause accent button; Shuffle/Repeat selected state; disabled transport with empty playlist and in radio mode (seek disabled).
  - Visualizer flat bars amber; switch to Verlauf — gradient unchanged.
  - EQ sliders + volume: handles/rail legible; preset save/rename/delete dialogs work.
  - Tabs switch; selected vs. currently playing row distinguishable; radio header visible; ✕ removes a row.
  - Settings: bar-count/style buttons selectable and persisted after restart.

- [ ] **Step 6: Report to the user** with the verification output, and ask whether to merge into `main` and open a pull request (per AGENTS.md) — do not merge or push without confirmation.
