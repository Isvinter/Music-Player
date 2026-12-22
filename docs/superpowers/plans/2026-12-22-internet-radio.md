# Internet-Radio Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Manuell eingetragene MP3-Stream-URLs als eigene, speicherbare Radiosender-Liste mit Wiedergabe über denselben Audiokern wie die Dateiwiedergabe.

**Architecture:** Neuer `PlaySource`-Quellentyp (`File`/`Url`) ersetzt den Dateipfad in der Engine; der Decoder liest URLs blockierend über ureq in `ReadOnlySource` ein. `Player` bekommt einen Radio-Modus für einen Sender (keine Queue), asynchrones Verbinden und Wiederholungen laufen im Decoder-Thread. Die GUI wechselt im unteren Feld zwischen Playlists und Radiosendern.

**Tech Stack:** Rust 1.99, `symphonia` 0.6 (nur `mp3`), `ureq` 3 (synchron, rustls), `eframe`/`egui` 0.38, `serde`/`serde_json`, `uuid`.

**Spec:** `docs/superpowers/specs/2026-12-22-internet-radio-design.md`

## Global Constraints

- Rust/Cargo 1.99, Linux, Audio über `cpal`; `crates/core` bleibt GUI-frei und synchron — kein async-Runtime.
- Nur MP3 in dieser Version; kein AAC/OGG, keine HLS (`.m3u8`), keine Verzeichnis-API, kein ICY/Now-Playing.
- Sender-Felder: Name + URL + Genre (optional, leer → `None`); kein Format-Feld im Modell.
- Werte: Ringpuffer `262_144` Samples; bis zu 3 Verbindungsversuche, Rücktritt 1 s, dann 2 s; `timeout_connect` 10 s, `timeout_recv_response` 10 s, `timeout_per_read` 15 s; Verbindungsstabilität nach 10 s; `User-Agent: mp3_player/0.1`.
- Meldungen in `crates/core/src/player.rs` bleiben Englisch (wie bisher); GUI-Texte Deutsch.
- Arbeit auf Branch `feature/internet-radio`; Abschluss: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`.
- Context7 war bei der Planung nicht verfügbar (ungültiger API-Key); Symphonia-/ureq-API-Details wurden aus den offiziellen docs.rs-Seiten (Symphonia 0.6.1, ureq 3.6.0) geprüft. Bei Abweichungen im Build gilt die crate-Dokumentation.

## Review Focus

1. **Redirect (302) vom Server** — ureq folgt ihm; der Stream muss trotzdem dekodierbar sein. Test: `open_source_ueber_http_redirect` (Task 2).
2. **HTTP-Status 404/500** — kein Absturz, Wiederholungen, danach Stopp mit Meldung. Test: `audio_source_url_404_wird_nach_wiederholungen_als_fehler_gemeldet` (Task 3).
3. **Verbindung bricht mitten im Strom ab** — Wiederholung desselben Senders, `is_finished` bleibt `false`, gepufferte Samples bleiben spielbar. Test: `audio_source_url_abruch_mitten_im_strom_versucht_wiederholung` (Task 3).
4. **Manuelles `next()` zu unerreichbarem Sender** — Stopp mit Meldung, kein Überspringen zum übernächsten Sender. Test: `next_zu_unerreichbarem_sender_stoppt_und_meldet` (Task 4).
5. **URL mit Leerzeichen / Großschreibung im Schema** — Validierung trimmt und prüft das Schema case-insensitiv; Duplikatprüfung erfolgt nach Trimmen. Test: `validate_station_akzeptiert_http_s_gross_und_trimmt` (Task 1).

---

### Task 1: Radiosender-Modell, Store und Validierung

**Files:**
- Create: `crates/core/src/radio.rs`
- Modify: `crates/core/src/lib.rs` (`pub mod radio;`)

**Interfaces:**
- Produces: `RadioStation { id: Uuid, name: String, url: String, genre: Option<String> }` mit `RadioStation::new(name: String, url: String, genre: Option<String>) -> RadioStation`; `RadioValidationError::{EmptyName, EmptyUrl, InvalidScheme, DuplicateUrl}` (Display + `std::error::Error`); `validate_station(name: &str, url: &str, genre: &str, existing: &[RadioStation], exclude_id: Option<Uuid>) -> Result<(String, String, Option<String>), RadioValidationError>` (trimmt Name/URL/Genre; leeres Genre → `None`; Schema `http://`/`https://` case-insensitiv; Duplikat = exakte URL nach Trimmen, `exclude_id` wird übersprungen); `RadioStore` mit `new`/`path`/`default_path`/`load`/`save` wie `PlaylistStore` (`dirs::data_dir()/mp3_player/radios.json`, fehlende Datei → `Ok(vec![])`, defektes JSON → `StoreError::Corrupt`, atomares Speichern via `.tmp` + Rename) und eigenem `StoreError::{Corrupt, Io(io::Error)}`.

- [ ] **Step 1: Tests schreiben**

In `crates/core/src/radio.rs` (`#[cfg(test)]`, TempDir-Hilfsfunktion wie in `playlist.rs`):

```rust
#[test]
fn json_roundtrip_erhaelt_sender_identisch() {
    // store.save(&[station]) und store.load() == Eingabe
}

#[test]
fn load_ohne_datei_gibt_leere_liste() { /* wie PlaylistStore-Test */ }

#[test]
fn korrupte_datei_gibt_corrupt_fehler() { /* "{ not valid json" -> StoreError::Corrupt */ }

#[test]
fn validate_station_akzeptiert_http_s_gross_und_trimmt() {
    let result = validate_station("  Sender  ", " HTTPS://example.com/stream.mp3 ", " Psy-Trance ", &[], None);
    assert_eq!(result, Ok(("Sender".to_owned(), "HTTPS://example.com/stream.mp3".to_owned(), Some("Psy-Trance".to_owned()))));
}

#[test]
fn validate_station_leeres_genre_wird_none() {
    let result = validate_station("Sender", "http://example.com/s.mp3", "  ", &[], None);
    assert_eq!(result, Ok(("Sender".to_owned(), "http://example.com/s.mp3".to_owned(), None)));
}

#[test]
fn validate_station_lehnt_leere_namen_und_falsches_schema_ab() {
    assert!(matches!(validate_station(" ", "http://x/s.mp3", "", &[], None), Err(RadioValidationError::EmptyName)));
    assert!(matches!(validate_station("S", "ftp://x/s.mp3", "", &[], None), Err(RadioValidationError::InvalidScheme)));
}

#[test]
fn validate_station_erkennt_duplikat_nach_trimmen() {
    let existing = vec![RadioStation::new("Alt".to_owned(), "http://x/s.mp3".to_owned(), None)];
    assert!(matches!(validate_station("Neu", " http://x/s.mp3 ", "", &existing, None), Err(RadioValidationError::DuplicateUrl)));
    // exclude_id: derselbe Eintrag darf sich selbst bearbeiten
    assert!(validate_station("Alt", "http://x/s.mp3", "", &existing, Some(existing[0].id)).is_ok());
}
```

- [ ] **Step 2: Testlauf, erwarten: Fehler (Modul fehlt)**

Run: `cargo test -p core radio:: -- --nocapture`
Expected: FAIL (Kompilierungsfehler, `radio` noch nicht vorhanden).

- [ ] **Step 3: `crates/core/src/radio.rs` implementieren**

Struktur wie `playlist.rs`: `RadioStation` mit `#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]`, `RadioStore` mit `Default` (Fallback `radios.json` relativ, wie `PlaylistStore`), `tmp_path_for`-Hilfsfunktion. `validate_station` prüft in dieser Reihenfolge: leerer Name → `EmptyName`; leere URL → `EmptyUrl`; Schema (kleingeschriebene URL beginnt mit `http://` oder `https://`) → `InvalidScheme`; Duplikat (getrimmte URL == getrimmte `existing`-URL, außer `exclude_id`) → `DuplicateUrl`.

- [ ] **Step 4: Testlauf, erwarten: PASS**

Run: `cargo test -p core radio::`
Expected: alle Tests in `radio.rs` PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/core/src/radio.rs crates/core/src/lib.rs
git commit -m "feat(core): radio station model, store and validation"
```

---

### Task 2: `PlaySource` und HTTP-Öffnen im Decoder

**Files:**
- Modify: `crates/core/Cargo.toml` (`ureq = "3"` hinzufügen)
- Modify: `crates/core/src/audio.rs`

**Interfaces:**
- Consumes: `tests/fixtures/silence-10s.mp3` (Fixture-Pfad wie in den bestehenden Tests).
- Produces: `pub enum PlaySource { File(PathBuf), Url(String) }` (`Debug, Clone, PartialEq, Eq`); `Decoder::open_source(source: &PlaySource) -> io::Result<Decoder>`; `Decoder::open(path: &Path)` bleibt als dünne Hülle (`open_source(&PlaySource::File(path.to_path_buf()))`); `Decoder::seek_to` gibt für `Url` sofort `Err(io::ErrorKind::InvalidInput, "seek is not supported for live streams")` zurück. Privates `fn open_http_reader(url: &str) -> io::Result<Box<dyn MediaSource + Send + Sync>>` und `fn http_agent() -> &'static ureq::Agent` (`OnceLock`).

- [ ] **Step 1: Tests schreiben**

In den Tests von `audio.rs` einen lokalen HTTP-Server-Hilfsfunktions-Thread definieren: `TcpListener` auf `127.0.0.1:0`, liest bis `\r\n\r\n`, antwortet `HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: <len>\r\nConnection: close\r\n\r\n` + Fixture-Bytes, gibt den Port zurück. Dazu eine Variante, die einmal `302 Found` mit `Location: http://127.0.0.1:<port>/stream.mp3` sendet und dann die Fixture ausliefert (zwei Verbindungen, ein Thread, der pro Verbindung entscheidet).

```rust
#[test]
fn open_source_url_dekodiert_mp3_stream() {
    let (url, _server) = serve_fixture_once();
    let mut decoder = Decoder::open_source(&PlaySource::Url(url)).expect("URL-Stream sollte dekodieren");
    assert_eq!(decoder.sample_rate, 44_100);
    assert_eq!(decoder.duration_secs, None);
    let mut out = vec![0.0_f32; 1024];
    assert!(decoder.read_samples(&mut out).expect("read should succeed") > 0);
}

#[test]
fn open_source_ueber_http_redirect() {
    // Server leitet auf /stream.mp3 um, dort liegt die Fixture.
    let (url, _server) = serve_fixture_via_redirect();
    let decoder = Decoder::open_source(&PlaySource::Url(url)).expect("redirect sollte verfolgt werden");
    assert_eq!(decoder.sample_rate, 44_100);
}

#[test]
fn open_source_url_seek_gibt_err() {
    let (url, _server) = serve_fixture_once();
    let mut decoder = Decoder::open_source(&PlaySource::Url(url)).expect("should open");
    assert!(decoder.seek_to(1.0).is_err());
}

#[test]
fn open_source_url_verbindung_verweigert_gibt_err() {
    // Port, der gerade geschlossen ist: Listener öffnen, Port merken, schließen.
    let result = Decoder::open_source(&PlaySource::Url(&format!("http://127.0.0.1:{port}/s.mp3")));
    assert!(result.is_err());
}
```

- [ ] **Step 2: Testlauf, erwarten: Fehler**

Run: `cargo test -p core --lib audio::tests::open_source`
Expected: FAIL (Kompilierungsfehler: `PlaySource`/`open_source` fehlen).

- [ ] **Step 3: Implementierung**

1. `ureq = "3"` in `crates/core/Cargo.toml` (Standard-Features: `rustls` + `gzip`).
2. In `audio.rs`: `PlaySource` definieren; `Decoder`-Feld `path: PathBuf` durch `source: PlaySource` ersetzen. `open_decoder` → `open_decoder_source(source: &PlaySource)`:
   - `File(path)`: wie bisher `File::open` + `MediaSourceStream::new(Box::new(file), Default::default())`, Hint `mp3`.
   - `Url(url)`: `open_http_reader(url)?` → `MediaSourceStream::new(reader, Default::default())`, Hint `mp3`.
3. `open_http_reader`: `http_agent().get(url).header("User-Agent", "mp3_player/0.1").call().map_err(to_io_error_ureq)?`, dann `let (_, body) = response.into_parts(); Box::new(ReadOnlySource::new(body.into_reader()))` (`symphonia::core::io::ReadOnlySource`; `BodyReader` ist `Send + Sync`, `into_reader()` liefert `'static`). `ureq::Error` → `io::Error` (Statusfehler → `ErrorKind::Other`, Transportfehler → `ErrorKind::Other` mit der Meldung; keine Sonderbehandlung nötig).
4. `http_agent`: `OnceLock<Agent>`, `Agent::config_builder().timeout_connect(Some(Duration::from_secs(10))).timeout_recv_response(Some(Duration::from_secs(10))).timeout_per_read(Some(Duration::from_secs(15))).build().new_agent()`. Kein `timeout_global`/`timeout_per_call` (Live-Stream).
5. `Decoder::seek_to`: am Anfang `if matches!(self.source, PlaySource::Url(_)) { return Err(...) }`. Seek-Fallback-Reopen nutzt `open_decoder_source(&self.source)`.

- [ ] **Step 4: Testlauf, erwarten: PASS**

Run: `cargo test -p core --lib audio::`
Expected: alle Audio-Tests PASS (bestehende `Decoder::open`-Tests unverändert grün).

- [ ] **Step 5: Commit**

```bash
git add crates/core/Cargo.toml crates/core/src/audio.rs
git commit -m "feat(core): decode MP3 streams over HTTP via PlaySource"
```

---

### Task 3: `AudioSource` mit `PlaySource`, asynchronem Verbinden und Wiederverbindung

**Files:**
- Modify: `crates/core/src/audio.rs`

**Interfaces:**
- Consumes: `PlaySource`, `Decoder::open_source` aus Task 2.
- Produces: `AudioSource::play(&mut self, source: &PlaySource) -> io::Result<()>`; `Command::Play { source: PlaySource, reply: Sender<io::Result<()>> }`; `SharedState`-Felder `is_url: bool`, `connecting: bool`, `reconnecting: bool`, `stream_failed: bool`; `AudioSource::{is_connecting, is_reconnecting}(&self) -> bool`, `AudioSource::take_stream_failed(&self) -> bool`; Konstanten `MAX_URL_ATTEMPTS: u32 = 3`, `URL_RETRY_BASE: Duration = 1s`, `URL_STABLE_AFTER: Duration = 10s`, `RING_BUFFER_CAPACITY: usize = 262_144`.

- [ ] **Step 1: Tests schreiben**

Bestehende `source.play(&path)`-Aufrufe in `audio.rs`-Tests durch `source.play(&PlaySource::File(path.clone()))` ersetzen; analog in `output.rs`-Tests (2 Stellen). Neue Tests (HTTP-Server-Hilfsfunktionen aus Task 2 wiederverwenden, ggf. erweitern: Server, der die Fixture ausliefert und die Verbindung dann sofort schließt; Server, der `404 Not Found` liefert):

```rust
#[test]
fn audio_source_url_verbindung_verweigert_meldet_stream_failed() {
    let mut source = AudioSource::new();
    let result = source.play(&PlaySource::Url(&format!("http://127.0.0.1:{closed_port}/s.mp3")));
    assert!(result.is_ok(), "URL-play meldet nur Annahme des Auftrags");
    assert!(!source.is_finished());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !source.take_stream_failed() && Instant::now() < deadline {
        assert!(!source.is_finished(), "URL-Fehler darf nie finished sein");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!source.is_playing());
}

#[test]
fn audio_source_url_404_wird_nach_wiederholungen_als_fehler_gemeldet() {
    // Server liefert 404; nach bis zu 3 Versuchen stream_failed.
    // (Deadline wie oben; !is_finished währenddessen.)
}

#[test]
fn audio_source_url_abruch_mitten_im_strom_versucht_wiederholung() {
    // Server liefert Fixture und schließt. Während der Wiedergabe
    // muss reconnecting beobachtet werden (oder stream_failed, falls
    // der zweite Versuch schon durch ist) — aber niemals is_finished.
    let mut source = AudioSource::new();
    source.play(&PlaySource::Url(url)).expect("accepted");
    let mut out = vec![0.0_f32; 2048];
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut saw_reconnect_or_failure = false;
    while Instant::now() < deadline {
        assert!(!source.is_finished());
        if source.is_reconnecting() || source.take_stream_failed() {
            saw_reconnect_or_failure = true;
            break;
        }
        if source.read_samples(&mut out) == 0 && !source.is_playing() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert!(saw_reconnect_or_failure, "Abruch muss Wiederholung auslösen, nicht finished");
}

#[test]
fn audio_source_url_seek_gibt_err() {
    // URL-Server wie oben; auf is_playing() warten, dann seek(1.0) -> Err.
}
```

- [ ] **Step 2: Testlauf, erwarten: Fehler**

Run: `cargo test -p core --lib audio::`
Expected: FAIL (Signatur/Methoden fehlen).

- [ ] **Step 3: Implementierung**

1. Ringpuffer: `RING_BUFFER_CAPACITY` auf `262_144`.
2. `SharedState`: Felder wie oben; `reset_track_state` setzt sie alle auf `false`/`0` zurück. `is_decoder_finished` bleibt `false` für URLs (es wird nie `finished` gesetzt).
3. `Command::Play { source, reply }`. `AudioSource::play` sendet die Quelle und wartet auf die Bestätigung wie bisher.
4. Decoder-Thread, `Command::Play`:
   - `File`: wie bisher — synchron öffnen, bei Erfolg State setzen + `Ok(())`, bei Fehler State zurücksetzen + `Err`.
   - `Url`: State setzen (`is_url = true`, `connecting = true`, `decoded_frames = 0`, `sample_rate = 0`, `playing = false`), sofort `Ok(())` senden, dann `connect_url_with_retries(url, &shared, generation, rx, &mut pending_command)` aufrufen. Bei Erfolg: Decoder setzen, `connecting = false`, `playing = true`. Bei Abbruch durch neue Generation/Befehl: nichts tun (Befehl liegt in `pending_command`). Bei Erschöpfung: `stream_failed = true`, `connecting = false`, `decoder = None`.
5. `connect_url_with_retries`: bis zu `MAX_URL_ATTEMPTS` Versuche `Decoder::open_source(&PlaySource::Url(url.clone()))`; vor jedem Versuch prüfen: `shared.generation != generation` → Abbruch; `rx.try_recv()` → Befehl in `pending_command` legen, Abbruch. Zwischen Versuchen `rx.recv_timeout(backoff)` (1 s, dann 2 s); kommt ein Befehl an → in `pending_command` legen, Abbruch. `Err` zählt als Fehlversuch.
6. Dekodier-Loop: bei `Ok(0)` oder `Err` und `decoder.is_url()` (neue Methode `Decoder::is_url(&self) -> bool`): **nicht** `finished` setzen. Stattdessen `reconnecting = true`, `playing = false`, `decoder = None` (Ringpuffer unverändert, `decoded_frames` unverändert), dann `connect_url_with_retries` für die gleiche URL. Erfolg: `reconnecting = false`, `playing = true`. Erschöpfung: `stream_failed = true`, `reconnecting = false`. Nach 10 s erfolgreicher Dekodierung (`URL_STABLE_AFTER`, mit `Instant` im Thread merken) wird der Versuchszähler zurückgesetzt, damit ein flackernder Sender nicht endgültig stirbt.
7. `is_connecting`/`is_reconnecting`: aus `SharedState` lesen. `take_stream_failed`: unter Lock `stream_failed` lesen und auf `false` setzen.

- [ ] **Step 4: Testlauf, erwarten: PASS**

Run: `cargo test -p core --lib audio::`
Expected: alle Audio-Tests PASS (inkl. bestehender Datei-Tests).

- [ ] **Step 5: Commit**

```bash
git add crates/core/src/audio.rs crates/core/src/output.rs
git commit -m "feat(core): async URL connect and reconnect in AudioSource"
```

---

### Task 4: Radio-Modus in `Player` und `PlaybackEngine`

**Files:**
- Modify: `crates/core/src/player.rs` (`PlaybackEngine`, `OutputEngine`, `Player`, `PlayerState`, Tests/Mock)

**Interfaces:**
- Consumes: `PlaySource` aus Task 2, `RadioStation` aus Task 1, `AudioSource` aus Task 3.
- Produces: `PlaybackEngine::play(&mut self, source: &PlaySource) -> io::Result<()>`; Default-Methoden `is_connecting(&self) -> bool` (false), `is_reconnecting(&self) -> bool` (false), `take_stream_failed(&self) -> bool` (false); `Player::play_station(&mut self, station: &RadioStation, stations: &[RadioStation])`; `PlayerState` zusätzlich: `current_station: Option<RadioStation>`, `is_radio: bool`, `connecting: bool`, `reconnecting: bool`.

- [ ] **Step 1: Tests schreiben**

`MockEngine` anpassen: `played: Vec<PlaySource>`, `fail_urls: HashSet<String>`, Felder `connecting`, `reconnecting`, `stream_failed` in `MockInner` + Implementierungen der Default-Methoden. `engine.play(&track.path)` → `engine.play(&PlaySource::File(track.path.clone()))` (2 Stellen). Tests:

```rust
#[test]
fn play_station_setzt_radio_modus_und_state() {
    let mut player = Player::new(engine);
    player.play_station(&station_a, &[station_a.clone(), station_b.clone()]);
    let state = player.state();
    assert_eq!(state.current_station.as_ref().map(|s| s.id), Some(station_a.id));
    assert!(state.is_radio);
    assert_eq!(state.current_track, None);
    assert_eq!(state.duration_secs, None);
}

#[test]
fn next_und_previous_wechseln_den_sender_in_listenreihenfolge() {
    // play_station(A); next() -> B; next() -> C; next() -> kein Sender (Stopp).
    // previous() am Anfang (A) startet A neu.
}

#[test]
fn next_zu_unerreichbarem_sender_stoppt_und_meldet() {
    // fail_urls enthält B; play_station(A); next() -> state: current_station None,
    // message enthält "B" (Name) und "Could not reach".
}

#[test]
fn automatischer_uebergang_greift_im_radio_modus_nicht() {
    // mock: finished=true; play_station(A); state() -> current_station bleibt A.
}

#[test]
fn stream_failed_waehrend_des_laufens_raeumt_sender_ab_und_meldet() {
    // play_station(A); mock.stream_failed = true; state() -> current_station None,
    // message Some(..). take_stream_failed konsumiert die Meldung genau einmal.
}

#[test]
fn shuffle_und_repeat_wirken_im_radio_modus_nicht() {
    // set_shuffle(true), set_repeat(Repeat::All); play_station(A); next() -> B (nicht zufällig).
}
```

- [ ] **Step 2: Testlauf, erwarten: Fehler**

Run: `cargo test -p core --lib player::`
Expected: FAIL (Kompilierungsfehler).

- [ ] **Step 3: Implementierung**

1. Trait: `play(&PlaySource)`; Default-Methoden wie oben. `OutputEngine::play` leitet an `AudioSource::play` weiter; die drei neuen Methoden leiten an `AudioSource` weiter.
2. `Player`-Felder: `current_station: Option<RadioStation>`, `station_snapshot: Vec<RadioStation>`, `station_position: usize`. `play()`/`play_from()` setzen `current_station = None` und leeren die Station-Snapshot.
3. `play_station`: Snapshot klonen, `station_position` = Index von `station.id` im Snapshot (sonst `0`), `current_track = None`, `queue = Queue::new()`, `current_station = Some(station.clone())`; `engine.play(&PlaySource::Url(station.url.clone()))` — bei `Err`: `current_station = None`, `message = Some(format!("Could not play station {name}: {error}"))`.
4. `next()`: im Radio-Modus (`current_station.is_some()`): nächstes Snapshot-Element → `play_station(next, &snapshot)`; am Ende `stop_current()` + `current_station = None`. Sonst wie bisher.
5. `previous()`: im Radio-Modus: `station_position > 0` → vorheriger Sender; sonst denselben Sender neu starten (`play_station(&current, &snapshot)`). Keine 3-Sekunden-Regel. Sonst wie bisher.
6. `advance_if_finished()`: nur wenn `current_station.is_none()`.
7. `state()`: vor dem Snapshot: `if self.engine.take_stream_failed() && self.current_track.is_none() { if let Some(station) = self.current_station.take() { self.engine.stop(); self.message = Some(format!("Could not reach station {}", station.name)); } }` — danach `current_station`, `is_radio = current_station.is_some()`, `connecting`/`reconnecting` aus der Engine (nur im Radio-Modus, sonst `false`), `draining` wie bisher (für URLs ohnehin `false`).

- [ ] **Step 4: Testlauf, erwarten: PASS**

Run: `cargo test -p core --lib player::`
Expected: alle Player-Tests PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/core/src/player.rs
git commit -m "feat(core): radio mode in Player with station navigation"
```

---

### Task 5: GUI — Radiosender-Ansicht, Transport und zentrales Feld

**Files:**
- Create: `crates/gui/src/radio_panel.rs`
- Modify: `crates/gui/src/main.rs` (`mod radio_panel;`)
- Modify: `crates/gui/src/app.rs`
- Modify: `crates/gui/src/transport.rs`
- Modify: `crates/gui/src/playlist_panel.rs` (nur falls nötig: keine Änderung der Listenlogik)

**Interfaces:**
- Consumes: `RadioStation`, `validate_station`, `RadioValidationError`, `RadioStore` aus Task 1; `Player::play_station`, `PlayerState::{current_station, is_radio, connecting, reconnecting}` aus Task 4.
- Produces: `pub enum BottomView { Playlists, Radios }` in `app.rs`; `App`-Felder `bottom_view`, `radios`, `radio_store`, `selected_radio`, `show_add_radio`, `show_edit_radio`, `edit_radio_index: Option<usize>`, `radio_name`, `radio_url`, `radio_genre`, `radio_status`; `App::persist_radios(&mut self) -> bool`, `App::play_selected_source(&mut self)`, `App::play_station_at(&mut self, index: usize)`; `TransportEnabled::for_state(state, selected_has_tracks, has_duration, is_radio)`; `radio_panel::show(ui, app, state)`.

- [ ] **Step 1: Tests schreiben**

In `transport.rs`-Tests: `empty_state()` um die neuen `PlayerState`-Felder erweitern; `TransportEnabled`-Tests um Radio-Fälle ergänzen:

```rust
#[test]
fn transport_im_radio_modus_deaktiviert_shuffle_repeat_und_seek() {
    let mut state = empty_state();
    state.current_station = Some(core::radio::RadioStation::new("S".to_owned(), "http://x/s.mp3".to_owned(), None));
    state.is_radio = true;
    let enabled = TransportEnabled::for_state(&state, false, false, true);
    assert!(enabled.previous && enabled.next && enabled.play_pause);
    assert!(!enabled.shuffle && !enabled.repeat && !enabled.seek);
}
```

In `app.rs`-Tests: `App::new()` (headless → `NullEngine`), `radios` füllen, `bottom_view = BottomView::Radios`, `play_selected_source()` → `player.state().current_station` ist der gewählte Sender; mit `bottom_view = Playlists` und leerer Playlist bleibt `current_station` leer.

- [ ] **Step 2: Testlauf, erwarten: Fehler**

Run: `cargo test -p gui`
Expected: FAIL (Kompilierungsfehler).

- [ ] **Step 3: Implementierung**

1. `App::new`: `RadioStore::default().load()` wie Playlists laden (fehlend → leer; `Corrupt`/`Io` → leer + `radio_status` in Deutsch). Felder initialisieren.
2. `persist_radios`: wie `persist_playlists`, Status in `radio_status`.
3. `show_bottom_panel`: zuerst eine Toolbar-Zeile mit zwei Buttons „Playlists“ / „Radiosender“ (`selected` nach `bottom_view`), dann je nach Ansicht `playlist_panel::show` oder `radio_panel::show`.
4. `radio_panel::show`: `heading::show(ui, "Radiosender")`; Toolbar „Sender hinzufügen“ (setzt Name/URL/Genre-Buffer leer, `show_add_radio = true`) und „Bearbeiten“ (ausgewählter Sender → Buffer befüllen, `edit_radio_index = Some(index)`, `show_edit_radio = true`). Liste in `ScrollArea::vertical().auto_shrink([false, false])`: Zeilen mit Name (stretched), Genre (`or_dash`-Analogon „—“), URL (gekürzt, `truncate()`), ✕-Button (löschen + persistieren + Status). Einzelklick markiert (`selected_radio`), Doppeltipp spielt via `app.play_station_at(index)`. Leere Liste: Hinweis-Text in der ScrollArea. Dialoge (anlegen/bearbeiten) wie die Playlist-Dialoge: `TextEdit`-Felder Name/URL/Genre, Abbrechen/Speichern; Speichern ruft `validate_station` (mit `exclude_id` beim Bearbeiten), mappt `RadioValidationError` auf deutsche Statusmeldungen („Name darf nicht leer sein.“, „URL darf nicht leer sein.“, „URL muss mit http:// oder https:// beginnen.“, „URL ist bereits vorhanden.“), persistiert und schließt.
5. `play_station_at`: Index gültig → `selected_radio = index`; `player.play_station(&station.clone(), &radios.clone())`. `play_selected_source`: `current_track.is_some() || current_station.is_some()` → `player.toggle()`; sonst je nach `bottom_view`: Radios → `play_station_at(selected_radio)` (nur wenn gültig), Playlists → wie bisher `player.play(&playlist)`.
6. `transport.rs`: `for_state(..., is_radio)` — `previous`/`next` wenn `has_track || is_radio`; `shuffle`/`repeat` zusätzlich `!is_radio`. `enabled_for` übergibt `state.is_radio`. Play-Button-Handler: bei geladenem Titel/Sender `toggle()`, sonst `app.play_selected_source()`. `app.rs`-Leertasten-Handler: gleicher Zweig (`toggle` wenn geladen, sonst `play_selected_source`).
7. Zentrales Feld: wenn `state.current_station` vorhanden: Überschrift „Aktueller Sender“, Name fett 16 px, Genre-Zeile falls `Some`, Position-Zeile `format_time(state.position_secs) / --:--`, Status „Verbinde …“ (wenn `connecting`), „Verbindung wird wiederhergestellt …“ (wenn `reconnecting`), sonst Läuft/Pausiert. Sonst bisheriger Titel-Zweig.
8. Repaint-Gating in `app.rs::ui`: `playing || draining || connecting || reconnecting` → `request_repaint_after(33ms)`.

- [ ] **Step 4: Testlauf, erwarten: PASS**

Run: `cargo test -p gui`
Expected: alle GUI-Tests PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/gui/src/main.rs crates/gui/src/app.rs crates/gui/src/transport.rs crates/gui/src/radio_panel.rs crates/gui/src/playlist_panel.rs
git commit -m "feat(gui): radio station list, view switch and radio transport"
```

---

### Task 6: README und Abschluss-Verifikation

**Files:**
- Modify: `README.md`

**Interfaces:**
- Consumes: alle vorigen Tasks.

- [ ] **Step 1: README aktualisieren**

Funktionen-Liste ergänzen: Internet-Radio (manuell eingetragene MP3-Streams, eigene Senderliste mit Name/URL/Genre, Persistenz in `radios.json`, Wiederverbindung bei Abruch); aus „Nicht-Ziele (Schritt 1)“ entfernen: „Internet-Streaming, Online-Dienste“ und ersetzen durch: „Internet-Radio: nur MP3, keine Verzeichnisse/Suche, keine HLS/AAC/OGG, keine Now-Playing-Anzeige“. Persistenz-Abschnitt: `radios.json` erwähnen.

- [ ] **Step 2: Vollständige Verifikation**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --check`
Expected: alle Tests PASS, Clippy ohne Warnungen, Formatierung sauber.

- [ ] **Step 3: Manuelle Prüfung (nicht headless prüfbar, Ergebnis im Chat vermerken)**

1. `cargo run -p gui` → Radiosender-Ansicht öffnen, Sender mit echter MP3-Stream-URL anlegen, Doppeltipp → Klang, EQ/Visualisierung laufen.
2. Pause/Resume, Weiter/Zurück in Listenreihenfolge, Shuffle/Repeat abgeschaltet, Seek ausgegraut.
3. Lokal: Test-HTTP-Server stoppen, während Sender läuft → Wiederholungen, danach Stopp mit Meldung; danach erneut starten.
4. HTTPS-Sender einmal durchspielen (TLS/Rustls).
5. Neustart → Senderliste ist noch da; Bearbeiten/Löschen persistiert.
6. Playlists wie bisher (Play, Seek, Shuffle/Repeat).

- [ ] **Step 4: Commit**

```bash
git add README.md
git commit -m "docs: document internet radio"
```

Nach Abschluss: Rückfrage an den Nutzer, ob nach `main` zusammengeführt und ein Pull Request angelegt werden soll (gemäß `AGENTS.md`).
