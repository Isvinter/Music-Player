# MP3 Player

Ein kompakter, dunkler MP3-Player in Rust — Linux zuerst, mit
portierbarem Kern. Playlists, 10-Band-Equalizer und FFT-Visualisierung,
ausgelegt auf schwache Hardware: keine Indexierung der Musikbibliothek,
keine permanente GUI-Neuzeichnung im Leerlauf, keine Audio-Arbeit auf
dem UI-Thread.

## Funktionen

- MP3-Wiedergabe: Play/Pause, Zurück, Weiter, Seek, Lautstärke,
  Shuffle, Repeat (aus / alle / einen), automatischer Übergang zum
  nächsten Titel
- Musik hinzufügen per Datei-Dialog (Mehrfachauswahl) oder Drag & Drop;
  abgelegte Ordner werden rekursiv nach `.mp3` durchsucht
- Playlists: anlegen, umbenennen, löschen, Umordnen per Ziehen, Titel
  entfernen, Doppeltipp startet die Wiedergabe; fehlende Dateien bleiben
  als „Datei fehlt“ stehen und werden übersprungen
- Internet-Radio: manuell eingetragene MP3-Streams, eigene Senderliste
  mit Name/URL/Genre, Persistenz in `radios.json`, Wiederverbindung
  bei Abruch
- Metadaten aus ID3-Tags (Titel, Künstler, Album, Dauer), Fallback auf
  das Dateinamen-Parsing (`Künstler - Titel.mp3`)
- Equalizer mit 10 Bändern (31 Hz bis 16 kHz, jeweils −12 bis +12 dB),
  eingebaute und eigene Presets, Standard-Presets einstellbar
- FFT-Visualisierung mit 16 / 32 / 64 Balken, flach oder mit Verlauf
- Einstellungen: Visualisierungs-Optionen, Lautstärke merken,
  Equalizer-Standard

## Voraussetzungen

- Rust / Cargo 1.99 oder neuer
- Linux (Audioausgabe über cpal; ein Audio-Gerät wird für die
  Wiedergabe benötigt)
- `ffmpeg` wird nur zum Erzeugen der Test-Fixture
  `tests/fixtures/silence-10s.mp3` benötigt, nicht zur Laufzeit

## Starten

```bash
cargo run -p gui
```

## Testen

```bash
cargo test --workspace
cargo clippy --workspace -- -D warnings
```

Der Smoke-Test mit 10.000 Einträgen liegt in
`crates/core/tests/smoke_10000.rs` und misst Laden und Speichern einer
synthetischen Playlist von 10.000 Einträgen über
`PlaylistStore` (mit `--nocapture` werden die Zeiten ausgegeben).

Die Fixture `tests/fixtures/silence-10s.mp3` (10 s Stille, 128 kbit/s,
44,1 kHz, Stereo) wurde erzeugt mit:

```bash
ffmpeg -y -f lavfi -i anullsrc=r=44100:cl=stereo -t 10 \
  -codec:a libmp3lame -b:a 128k tests/fixtures/silence-10s.mp3
```

## iOS-App

Die App unter `ios/` nutzt denselben Rust-Kern über `crates/ffi`. Bauen
geht nur auf einem Mac (Apple Silicon) mit Xcode und
[XcodeGen](https://github.com/yonaskolb/XcodeGen):

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cd ios
echo "DEVELOPMENT_TEAM = <Team-ID>" > Local.xcconfig  # nur fürs Gerät
./build-core.sh   # nach jeder Änderung unter crates/
xcodegen          # nach neuen oder entfernten Swift-Dateien
open MP3Player.xcodeproj
```

## Persistenz

Playlists und Einstellungen werden als JSON im App-Data-Verzeichnis
gespeichert (`dirs::data_dir()/mp3_player/`; auf Linux üblicherweise
`~/.local/share/mp3_player/`):

- `playlists.json` — alle Playlists mit absoluten Dateipfaden und den
  beim Hinzufügen zwischengespeicherten Metadaten
- `settings.json` — Visualisierungs-Optionen, Lautstärke merken,
  Equalizer-Standard und eigene EQ-Presets
- `radios.json` — Radiosenderliste mit Name, URL und Genre

Alle Dateien werden atomar geschrieben (Temporärdatei + Umbenennen);
eine fehlende Datei ergibt den leeren Standardzustand, eine defekte
JSON lässt die App mit leeren Playlists / Standard-Einstellungen
starten. Die defekte Datei bleibt dabei als `<Datei>.corrupt`
erhalten. Die MP3-Rohdateien werden nie verändert.

## Projektstruktur

```
Cargo.toml                 # Workspace: crates/core, crates/gui
crates/core/               # GUI-freier Kern: Metadaten, Playlists,
                           # Equalizer, Wiedergabe-Logik, Audiokette
crates/gui/                # eframe/egui-Oberfläche (Layout 2)
tests/fixtures/            # MP3-Fixtures für Integrations-Tests
docs/superpowers/          # Spec und Implementierungsplan
```

## Nicht-Ziele (Schritt 1)

- Bibliotheks-Indexierung / durchsuchbare Musikbibliothek
- Cover-Art
- Formate außer MP3
- Gapless, Crossfade, Wiedergabegeschwindigkeit
- Internet-Radio: nur MP3, keine Verzeichnisse/Suche, keine HLS/AAC/OGG,
  keine Now-Playing-Anzeige
- Themes / helle Ansicht
