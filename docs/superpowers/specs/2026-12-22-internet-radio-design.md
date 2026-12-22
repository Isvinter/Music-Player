# Internet-Radio — Design

**Status:** Entwurf nach Brainstorming am 2026-12-22, noch nicht freigegeben.
**Betroffen:** `crates/core` (neues Modul `radio`, `audio`, `player`),
`crates/gui` (unteres Feld, Transport, zentrales Feld), eine neue
HTTP-Abhängigkeit im `core`.

## Ziel und Warum

Der Player ist bisher rein lokal. Der Nutzer will zusätzlich
Internet-Radiosender hören — nicht für bestimmte Titel, sondern für
Musikrichtungen, die er nicht auswendig kennt (z. B. Psy-Trance,
Progressive Rock), während er normalerweise eher Metal hört. Er
findet Stream-URLs selbst im Netz, trägt sie manuell ein und testet
sie. Die URLs sollen nicht im Code fest verdrahtet sein, sondern
speicherbar und im nächsten Start wieder da sein.

## Ziele

- Eigene Radiosender-Liste, getrennt von den Playlists. Das untere
  Feld wechselt per Umschalter zwischen **Playlists** und
  **Radiosender** und zeigt dann die jeweils passende Liste.
  Umschalten stoppt keine laufende Wiedergabe.
- Sender anlegen, bearbeiten und löschen; gespeichert als
  `radios.json` im App-Data-Verzeichnis, atomar wie `playlists.json`.
- MP3-Streams über HTTP/HTTPS über denselben Audiokern abspielen:
  Decoder-Thread, Ringpuffer, Resampler, EQ, Lautstärke und FFT.
- Radio-Verhalten der Steuerung: Play/Pause ja (Pause friert ein,
  Resume setzt am Puffer fort); Seek aus, Dauer `--:--`; Weiter/
  Zurück wechselt den Sender in Listenreihenfolge; Shuffle/Repeat
  im Radio-Modus aus.
- Bei Verbindungsfehler oder Abruch: derselbe Sender wird wenige
  Male neu versucht, danach Stopp mit Meldung. Kein automatisches
  Springen zum nächsten Sender.
- Verbinden läuft im Decoder-Thread, nicht auf dem UI-Thread: Die
  GUI friert beim Verbinden nicht ein, der Sender erscheint sofort
  als „Verbinde …“. `Stop`/`Weiter`/`Zurück` brechen einen laufenden
  Verbindungsversuch ab.
- Sender-Felder: **Name, URL, Genre** (optional). Genre wird
  gespeichert und angezeigt, aber nicht nach/sortiert gefiltert
  (siehe Nicht-Ziele).
- AAC/OGG später: Das Datenmodell speichert kein Format; der
  Decoder entscheidet, was er versteht.

## Nicht-Ziele

- Verzeichnis/Suche über eine externe API (z. B. radio-browser).
- HLS-Streams (`.m3u8`) und AAC/OGG-Dekodierung in dieser Version.
- „Now Playing“ aus ICY/`StreamTitle`-Metadaten.
- Suchen/Filter nach Genre, Drag-&-Drop-Umordnen von Sendern,
  Mehrfachauswahl in der Senderliste.
- Sender in Playlists mischen; eine Wiedergabe-Queue für Sender
  (kein automatischer Übergang, Sender laufen „für immer“).
- Fortsetzen einer Position nach Unterbrechung (Resume geht am
  Live-Punkt bzw. am erhaltenen Puffer weiter, nicht an einer
  gespeicherten Zeit).
- Netzwerk-Test beim Anlegen eines Senders — getestet wird durch
  Abspielen.

## Anti-Ziele

- Die Dateiwiedergabe (Seek, Dauer, Queue, Shuffle/Repeat,
  fehlende Dateien) verändern oder verschlechtern.
- Ein zweiter, paralleler Radio-Player neben `Player` mit eigener
  Lautstärke/EQ/Visualisierung.
- Streams erst in eine Datei herunterladen und dann als Datei
  abspielen (ein Live-Stream endet nie; Decoder und Schreiber
  ringen um dieselbe Datei).
- Die GUI beim Verbinden einfrieren lassen (Verbindungsaufbau und
  Wiederholungen laufen im Decoder-Thread, nicht auf dem UI-Thread).

## Beschränkungen

- Rust/Cargo 1.99, Linux, Audio über `cpal`; `core` bleibt
  GUI-frei und synchron — kein async-Runtime im Kern.
- Decoder ist Symphonia, bisher nur mit MP3-Feature.
- Aktueller Ringpuffer: 32 768 `f32`-Samples ≈ 0,37 s bei
  44,1 kHz — für Netzwerk-Jitter unzureichend.
- Ausfall im Output (`output.rs`) liefert bereits Stille statt
  Panic; das bleibt so.

## Ansätze

### A) Gemeinsamer Kern, neue Quelle *(gewählt)*

`Player` und Engine lernen neben der Datei eine URL-Quelle. Der
Decoder liest den HTTP-Strom in Blöcken in denselben Decoder ein;
`Player` bekommt einen Radio-Modus für einen Sender. Die
Senderliste lebt getrennt in `radios.json`.

- **Vorteil:** Ein Audiokern, ein Lautstärke-/EQ-/FFT-Pfad.
  AAC/OGG später heißt dann nur „Decoder-Codecs erweitern“.
- **Kosten:** Engine- und Player-Schnittstellen ändern sich
  (Dateipfad → Quelle), alle Mocks/Tests werden angepasst;
  Ringpuffer muss fürs Netz größer werden.

### B) Eigenständiger Radio-Player neben `Player`

- **Vorteil:** Dateiwiedergabe bleibt unangetastet.
- **Nachteil:** Zwei Engines und Zustände, Lautstärke/EQ/FFT und
  Tastatursteuerung müssen beide Pfade kennen und synchron bleiben.

### C) Stream zwischenspeichern und als Datei abspielen

- **Abgelehnt:** Endlos wachsende Temporärdatei, kein sauberes
  Pause/Seek, löst das Live-Problem nicht.

## Wie es gebaut wird

### Datenmodell und Persistenz (`crates/core/src/radio.rs`)

```rust
pub struct RadioStation {
    pub id: Uuid,
    pub name: String,
    pub url: String,
    pub genre: Option<String>, // leer -> None
}
```

`RadioStore` spiegelt `PlaylistStore`: Standardpfad
`dirs::data_dir()/mp3_player/radios.json`, fehlende Datei →
leere Liste, defektes JSON → `StoreError::Corrupt`, Speichern
atomar (Temporärdatei + Umbenennen). Validierung (Name nicht
leer, URL nicht leer, Schema `http://`/`https://`, keine
exakte URL-Duplikate) als reine, testbare Hilfsfunktion im
`radio`-Modul; kein Netzwerk-Test beim Anlegen.

### Quelle statt Dateipfad (`audio.rs`, `player.rs`)

Neue Quelle-Abstraktion, z. B.:

```rust
pub enum PlaySource { File(PathBuf), Url(String) }
```

(Aufstellung/Name: Bauende Person.) `PlaybackEngine::play(&Path)`
wird zu `play(&PlaySource)`; `OutputEngine`, `NullEngine` und die
Test-Mocks werden entsprechend angepasst. `AudioSource::play`
nimmt die Quelle; `Decoder::open` wird zu
`Decoder::open_source(&PlaySource)`, `Decoder::seek_to` gibt für
`Url` sofort `Err` zurück (kein Datei-Seek-Fallback, kein
Neuaufmachen von vorn). Für `File` bleibt alles wie bisher.

**Asynchrones Verbinden für URLs:** Bei `File` wartet `play` wie
heute auf die Bestätigung des Decoder-Threads (Datei geöffnet).
Bei `Url` bestätigt der Decoder-Thread nur, dass der
Verbindungsauftrag angenommen wurde; der eigentliche Verbindungs-
und Wiederholungszyklus läuft im Decoder-Thread. `play` meldet
also für URLs „startet“, nicht „verbunden“. Der Decoder-Thread
prüft bei jedem Versuch und während des Lesens die Generation
und abstehende Befehle, sodass `stop`/`next`/`previous` einen
laufenden Versuch abbrechen. Die GUI bleibt währenddessen
bedienbar und zeigt den Verbindungszustand (siehe `PlayerState`).

HTTP-Reader: ein blockierender Reader, der eine HTTP-Antwort
als Byte-Quelle für Symphonia bereitstellt (kein Seek, keine
bekannte Länge; Verbinden, Redirects und TLS übernimmt der
HTTP-Client). Die konkrete Crate (z. B. ein synchroner Client
mit Rustls) wählt die Bauende Person und prüft deren aktuelle
Dokumentation vor dem Pinnen. Der Reader liest in Blöcken;
Verbindungs- und Lesetimeouts werden als Stream-Fehler behandelt
(kein unbegrenztes Blockieren des Decoder-Threads). Ein
`User-Agent` wird gesetzt, da einige Server ohne ihn ablehnen.
Dauer eines URL-Decode ist `None` (Live-Stream).

### Wiedergabe-Modi in `Player`

`Player` merkt sich, ob er im Playlist- oder Radio-Modus läuft,
und eine Momentaufnahme der Senderliste, wie `tracks` heute für
Playlists. Neue Einstiege:

- `play_station(station, stations)` — startet genau diesen
  Sender, Radio-Modus, Queue leer. `current_station` wird sofort
  gesetzt (optimistisch); `PlayerState` meldet zusätzlich
  `connecting`, bis der erste Verbindungsversuch steht. Schlägt
  der Start nach den Wiederholungen fehl, räumt `Player::state()`
  `current_station` wieder ab und die Meldung nennt den Sender
  (Fehlerzustand aus der Engine, nicht aus dem `play`-Rückgabewert,
  weil das Verbinden asynchron läuft).
- `next()` / `previous()` verzweigen im Radio-Modus: nächsten /
  vorherigen Sender der Momentaufnahme in Listenreihenfolge.
  Am Ende: Stopp. Am Anfang: `previous()` startet denselben
  Sender neu (Live-Punkt). Die 3-Sekunden-Regel der Dateien
  gilt im Radio-Modus nicht: `previous()` wechselt immer zum
  vorherigen Sender, auch kurz nach dem Start. Scheitert das
  Ziel nach den Wiederholungen, bleibt es beim Stopp mit
  Meldung — kein Überspringen zum übernächsten Sender, kein
  Zurückfallen auf den vorherigen Sender (dieser ist bereits
  gestoppt). Shuffle/Repeat wirken im Radio-Modus nicht; die
  gespeicherten Werte werden nicht zurückgesetzt, nur ignoriert
  und in der GUI abgeschaltet.
- `advance_if_finished()` greift nur im Playlist-Modus.
  `pause`/`resume`/`toggle`/`set_volume`/`set_eq`/`seek` bleiben
  unverändert — Pause lässt Decoder und Reader stehen, also
  setzt Resume dort fort, wo der Puffer aufhört. Lässt der
  Server eine lange Pause fallen, meldet der nächste Lesefehler
  den normalen Wiederholungszyklus, nicht einen Resume-Fehler.
- `PlayerState` erhält `current_station: Option<RadioStation>`,
  `connecting: bool` und `reconnecting: bool` (und `is_radio`
  bzw. eine gleichwertige Ableitung); `current_track` ist im
  Radio-Modus `None`, `duration_secs` ist `None`. Play-Button
  und Leertaste verzweigen nach *geladenem* Titel/Sender, nicht
  nach „läuft gerade“ und nicht nach der gewählten Ansicht:
  geladen → `toggle`; sonst startet die Ansicht, die gerade
  sichtbar ist (gewählter Sender bzw. gewählte Playlist).
- Position im Radio-Modus: akkumulierte, dekodierte Zeit seit
  `play_station` bzw. seit dem Senderwechsel, über
  Wiederverbindungen hinweg monoton, in der Pause eingefroren.
  Sie setzt sich nur bei einem neuen Start/Wechsel zurück.

Wiederholungen: Verbindungsaufbau und Abruch mitten im Strom
werden im Decoder-Thread wiederholt (Werte: Bauende Person,
Richtwerte 3 Versuche mit wachsender Pause; der Zähler setzt
sich nach anhaltender erfolgreicher Wiedergabe zurück, damit
ein flackernder Sender nicht nach der ersten Unterbrechung
endgültig stirbt). Für URLs gilt: sauberes EOF, Lesefehler und
Dekodierfehler nach dem erfolgreichen Öffnen werden alle wie
ein Abruch behandelt — Wiederholung desselben Senders, nie
`finished`. Auf Wiederverbindung bleibt der bereits gepufferte
Inhalt im Ringpuffer spielbar; nur der Decoder wird ersetzt,
nicht per `play` neu gestartet (kein Generation-Bump, kein
Leeren des Puffers). Ein Abruch markiert den Stream als Fehler
und `reconnecting`, aber **nicht** als `finished` — sonst würde
`Player::state()` fälschlich den Queue-Übergang versuchen. Die
GUI zeichnet während `connecting`/`reconnecting` weiter, statt
nur auf `playing`/`draining` zu hoffen.

Ringpuffer: Kapazität deutlich erhöhen (mindestens einige
Sekunden bei 44,1 kHz; konkrete Zahl: Bauende Person). Ein
größerer Puffer für Dateien ist unschädlich.

### GUI

- `App` hält `radios`, `RadioStore`, gewählte Ansicht
  (Playlists/Radiosender), gewählten Sender, Dialog-Zustand
  (anlegen/bearbeiten) und `radio_status`.
- Unteres Feld: Umschalter oben; Playlists-Zweig unverändert.
  Radio-Zweig: Spalten Name / Genre / URL (gekürzt) / ✕,
  Einzelklick markiert, Doppeltipp spielt, ✕ löscht (mit
  Persistenz und Statusmeldung). Leere Zustände mit
  `ScrollArea` + `auto_shrink([false, false])`, sonst kollabiert
  das Panel (bekannter Fallstrick aus
  `docs/improvements-next-session.md`). Keine Drag-Umordnung,
  keine Mehrfachauswahl in dieser Version.
- Transport: `TransportEnabled` kennt den Radio-Modus —
  Shuffle/Repeat aus, Seek bereits aus (keine Dauer),
  Weiter/Zurück an, wenn ein Sender läuft. Play-Button und
  Leertaste: ohne laufenden Titel/Sender startet der Play-Button
  den gewählten Sender, wenn die Radio-Ansicht aktiv ist,
  sonst wie bisher die gewählte Playlist.
- Zentrales Feld: bei laufendem Sender Name, Genre (falls
  angegeben), Position (Sessionzeit) / `--:--`, Läuft/Pausiert
  wie bei Titeln; Überschrift entsprechend „Aktueller Sender“.

## Tests und Verifikation

- `core::radio`: JSON-Roundtrip, fehlende/defekte Datei,
  atomares Speichern, Validierung (Schema, leere Felder,
  Duplikate).
- `core::audio`: URL-Quelle gegen einen lokalen Test-HTTP-
  Server (eigener `TcpListener`-Thread, der die Fixture
  ausliefert — keine neue Test-Crate nötig): Samples dekodierbar,
  `duration_secs` ist `None`, `seek` gibt `Err`. Bestehende
  Datei-Tests laufen weiter (mit `PlaySource::File`).
- `core::player` (Mock-Engine): `play_station` setzt Modus und
  Zustand; Weiter/Zurück in Listenreihenfolge, am Ende Stopp;
  `advance_if_finished` greift im Radio-Modus nicht; fehlgeschlagener
  Start meldet sich; fehlgeschlagenes `next()` stoppt statt zu
  überspringen; Shuffle/Repeat bleiben wirkungslos. `connecting`
  und `reconnecting` werden aus der Engine korrekt gespiegelt.
- `core::audio`: Abruch mitten im Strom (Server beendet die
  Verbindung) führt zu Wiederholung desselben Streams, ohne dass
  `is_finished` wahr wird; bereits gepufferte Samples bleiben
  abspielbar.
- `crates/gui`: `TransportEnabled` im Radio-Modus; reine
  Hilfsfunktionen (Validierung, Ansicht). Manuell: Sender
  anlegen/bearbeiten/löschen, MP3-Stream abspielen, Pause/
  Resume, Weiter/Zurück, Server abschalten → Wiederholungen,
  danach Stopp mit Meldung.
- Abschluss: `cargo test --workspace`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo fmt --check`.

## Offen für die Bauende Person

- HTTP-Client-Crate, TLS-Feature, User-Agent, Timeouts,
  Wiederholungsanzahl/-Abstände, Ringpuffer-Kapazität und
  Prebuffer-Schwelle.
- Exakte Form des Verbindungs-/Wiederholungszustands in
  `SharedState` / `PlaybackEngine` und ob `RadioStore` die Logik
  von `PlaylistStore` spiegelt oder gemeinsame Hilfsfunktionen
  extrahiert (nur wenn trivial).
- Platzierung und Name der Quelle-Abstraktion.
- Ob ein MP3-Stream mit ICY-Metadaten-Interleaving dekodierbar
  ist — wenn nicht, bleibt das eine bekannte Einschränkung
  dieser Version; ein Fallback ist nicht Teil dieses Designs.
