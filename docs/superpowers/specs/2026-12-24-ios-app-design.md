# iOS-App — Design

**Status:** Freigegeben am 2026-12-24. Etappen 1 bis 5 sind
umgesetzt; die Tests von Hand am iPhone stehen noch aus.
**Betroffen:** `crates/core` (Anpassungen), neues Crate `crates/ffi`,
neues Xcode-Projekt unter `ios/`. Die Desktop-App bleibt funktionsgleich.

## Ziel

Der MP3-Player läuft als eigene App auf dem iPhone 13 Pro Max: lokale
MP3s, Internet-Radio, Equalizer und Visualizer, mit tiefschwarzer
Oberfläche für das OLED-Display. Wiedergabe und Klang kommen aus
demselben Rust-Kern wie am Desktop, die Oberfläche ist neu in SwiftUI.

## Festgelegt mit dem Nutzer

- Musik wird über die Dateien-App importiert und in die App **kopiert**.
- Drei Tabs: **Playlists**, **Radio**, **Equalizer** (mit Einstellungen).
  Darüber ein Mini-Player, der sich zur Vollansicht öffnet.
- Nur ein Design: Schwarz mit Bernstein, kein Umschalter.

## Nicht-Ziele

Apple-Music-Titel (Kopierschutz), Cover-Bilder, Senderverzeichnis,
andere Formate als MP3, iPad-Layout, Widgets, CarPlay, Abgleich von
Playlists zwischen Desktop und iPhone, Veröffentlichung im App Store.

## Oberfläche

### Mini-Player (über der Tab-Leiste, sobald etwas geladen ist)

Titel und Künstler bzw. Sendername, Play/Pause, Weiter, dünner
Fortschrittsbalken (nicht bei Radio). Tippen öffnet die Vollansicht.

### Vollansicht

Von oben nach unten: Visualizer, Titel/Künstler/Album, Zeitleiste zum
Spulen, Zurück – Play/Pause – Weiter, darunter Shuffle und Repeat.
Bei Radio entfallen Zeitleiste, Shuffle und Repeat; stattdessen steht
dort „Verbinde …“ oder „Verbindung wird wiederhergestellt …“.
Nach unten wischen schließt sie.

### Tab Playlists

- Liste aller Playlists; anlegen, umbenennen, löschen (mit Rückfrage).
- In einer Playlist: Tippen spielt ab diesem Titel, Wischen entfernt,
  „Bearbeiten“ erlaubt Umordnen und Mehrfachauswahl.
- „+“ öffnet einen eigenen Datei-Browser. Er zeigt Ordner, die einmal
  über den iOS-Dialog freigegeben wurden, und den Ordner der App. Mit
  „Auswählen“ lassen sich Ordner und Dateien gemischt anhaken, auch über
  mehrere Ordner hinweg.
- Ziel ist die offene Playlist, je eine pro Album oder je eine pro
  gewähltem Ordner. „CD 1“, „CD 2“ usw. zählen zum Album darüber. Gibt es
  die Album-Playlist schon, kommen nur fehlende Titel hinzu.
- Der Import läuft im Hintergrund mit Fortschrittsanzeige und lässt sich
  abbrechen. Reicht der Speicher nicht, beginnt er gar nicht erst.
- Fehlende Dateien bleiben rot markiert stehen, wie am Desktop.

### Tab Radio

Senderliste mit Name und Genre. Tippen spielt, Wischen löscht oder
bearbeitet, „+“ legt an (Name, URL, Genre, gleiche Prüfung wie am
Desktop). Die URL steht nur im Bearbeiten-Dialog.

### Tab Equalizer

Zehn vertikale Regler, Presets (eingebaute und eigene, Standard
festlegen), Zurücksetzen. Darunter die Visualizer-Einstellungen
(16/32/64 Balken, flach/Verlauf).

### Farben

| Verwendung | Farbe |
|---|---|
| Hintergrund überall, auch Tab-Leiste und Vollansicht | `#000000` |
| Flächen (Mini-Player, Eingabefelder) | `#141210` |
| Trennlinien | `#2A251E` |
| Akzent | `#E8B448` |
| Text / Nebentext | `#F3EFE7` / `#CEC6BA` |
| Fehler | `#E88A70` |

Schriftgrößen folgen der iOS-Einstellung, Bedienelemente sind
mindestens 44 × 44 pt groß und für VoiceOver beschriftet.

### Lautstärke

Es gibt keinen eigenen Regler, dafür sind die Tasten am Gerät da. Damit
stünde der Kern immer auf 100 %, und der Limiter griffe bei angehobenem
EQ oft ein. Deshalb gibt die App mit festem Abstand aus (Startwert
−3 dB); der endgültige Wert wird am Gerät nach Gehör festgelegt.

## Architektur

```
SwiftUI-Oberfläche  ──  PlayerModel (@MainActor)
                              │  UniFFI
crates/ffi   Player-Thread: nimmt Befehle an, meldet Zustand
                              │
crates/core  Player, Decoder, EQ, Limiter, FFT, Stores, cpal
```

### `crates/ffi`

- Einzige Schnittstelle zu Swift, erzeugt mit UniFFI. Das Crate `core`
  wird als `player_core` eingebunden, weil der Name sonst Rusts eigenes
  `core` in den erzeugten Makros verdeckt.
- Ein **Player-Thread** besitzt den `Player`. Aufrufe aus Swift legen nur
  einen Befehl in eine Warteschlange und kehren sofort zurück; die
  Oberfläche kann dadurch nicht einfrieren.
- Der Thread fragt den Zustand selbst regelmäßig ab (etwa alle 200 ms,
  pausiert gar nicht) und meldet Änderungen an Swift. **Das ist nötig**,
  weil der automatische Titelwechsel in `Player::state()` steckt: Am
  Desktop ruft die Oberfläche das ständig auf, bei gesperrtem iPhone
  täte es niemand, und die Musik endete nach jedem Titel.
- Das Spektrum wird separat abgefragt, nur solange die Vollansicht
  sichtbar ist.

### Änderungen am Kern

1. **Pfade:** `PlaylistStore` bekommt einen optionalen Basisordner. Pfade
   darunter werden relativ gespeichert und beim Laden wieder ergänzt,
   weil iOS den App-Ordner bei Updates verschieben kann. Ohne
   Basisordner (Desktop) bleibt alles wie bisher.
2. **Einstellungen:** `Settings` und `SettingsStore` wandern aus der
   Desktop-GUI in den Kern, das Dateiformat bleibt gleich.
3. **Radio-Wiederverbindung:** Lief ein Sender stabil, wird rund 60 s
   lang neu versucht statt rund 3 s. Das überbrückt Funklöcher und den
   Wechsel von WLAN zu Mobilfunk. Gilt auch am Desktop.
4. **Ausgabe:** `PlayerOutput` meldet Gerätefehler nach oben, statt sie
   nur auf die Konsole zu schreiben, und lässt sich neu aufbauen sowie
   anhalten (kein laufender Audiostrom bei längerer Pause).
5. **FFT abschaltbar**, damit im Hintergrund nichts umsonst rechnet.

### Swift-Seite

- `PlayerModel` hält den letzten gemeldeten Zustand für alle Ansichten.
- `AudioSession` kapselt Kategorie `.playback`, Anrufe und Kopfhörer.
- `NowPlaying` füllt den Sperrbildschirm und nimmt dessen Befehle an.
- `Importer` kopiert Dateien und meldet Fortschritt.

## Verhalten im Alltag

| Situation | Verhalten |
|---|---|
| Display aus, andere App | Musik und Radio laufen weiter |
| Sperrbildschirm, Kontrollzentrum, Kopfhörertasten | Play/Pause, Weiter, Zurück, Spulen (nur Dateien) |
| Anruf, Siri | Pause; danach weiter, wenn iOS das empfiehlt und vorher etwas lief |
| Kopfhörer abgezogen, Bluetooth getrennt | Pause, nichts läuft über den Lautsprecher los |
| Kopfhörer angeschlossen | Wiedergabe läuft über sie weiter |
| Audiodienst von iOS neu gestartet | Ausgabe wird neu aufgebaut, danach pausiert |
| Radio ohne Netz | rund 60 s neue Versuche, dann Meldung |
| App beendet und neu geöffnet | Playlists, Sender, EQ da; Wiedergabe startet nicht von selbst |

cpal setzt seinen Audiostrom nach einem Anruf selbst fort. Ob Musik
läuft, entscheidet deshalb immer der Pausenzustand des Players, nicht
der Audiostrom.

## Dateien und Speicherung

- Musik liegt im Dokumente-Ordner der App unter `Musik/`. Er ist in der
  Dateien-App und am Mac im Finder sichtbar, Kopieren per Kabel geht also.
- Beim Import aus fremden Ordnern wird samt Ordnerstruktur kopiert
  (`Musik/Künstler/Album/…`). Dateien, die schon im
  App-Ordner liegen, werden nur eingetragen. Gleicher Name mit gleichem
  Inhalt wird wiederverwendet, mit anderem Inhalt als „Name 2.mp3“
  abgelegt.
- Verschwindet ein Titel aus der letzten Playlist, fragt die App, ob
  auch die kopierte Datei gelöscht werden soll. Ohne Zustimmung wird
  nie eine Musikdatei gelöscht.
- `playlists.json`, `radios.json` und `settings.json` liegen in
  *Application Support*, weiterhin atomar geschrieben. Unlesbare Dateien
  bleiben als `.corrupt` erhalten.

## Fehler

Meldungen erscheinen als kurze Einblendung über dem Mini-Player, auf
Deutsch. Import: Einzelne defekte Dateien brechen nichts ab, am Ende
steht „12 importiert, 1 übersprungen“. Bei vollem Speicher stoppt der
Import, bereits kopierte Titel bleiben.

## Bauen

- Mindestversion iOS 18. Bundle-ID und Team werden in Xcode gewählt.
- `ios/build-core.sh` baut den Kern für Gerät und Simulator und erzeugt
  XCFramework und Swift-Code. Beides wird nicht eingecheckt.
- Der iOS-Build geht nur auf dem Mac: Auf Linux scheitert er am fehlenden
  Xcode-SDK (geprüft). Logik in `core` und `ffi` bleibt auf Linux testbar.

## Tests

- **Rust, auf Linux:** relative Pfade samt verschobenem Basisordner,
  Settings-Umzug mit bestehender Datei, Wiederverbindungszeit,
  Titelwechsel im Player-Thread **ohne** Abfrage von außen, Befehle
  kehren auch bei hängendem Sender sofort zurück.
- **Swift, im Simulator:** Importregeln, Zuordnung der
  Sperrbildschirm-Befehle, Verhalten bei Anruf und Kopfhörerwechsel.
- **Von Hand am iPhone:** alle Zeilen der Alltagstabelle, Wechsel von
  WLAN zu Mobilfunk, eine Stunde Wiedergabe bei gesperrtem Display mit
  Blick auf den Akku, Klang mit angehobenem Bass.

## Etappen

1. **Kern vorbereiten** (Linux): die fünf Änderungen oben. Danach wie
   üblich Tests, Rückfrage, Merge.
2. **`crates/ffi`** (Linux): Player-Thread und Schnittstelle, mit Tests.
3. **Erste App** (Mac): Projekt, Import, Playlists, Mini-Player. Ziel:
   Ein importierter Titel spielt auf dem iPhone. Hier zeigt sich früh, ob
   cpal und UniFFI auf dem Gerät halten, was sie versprechen.
4. **Alltag** (Mac): Hintergrund, Sperrbildschirm, Anrufe, Kopfhörer,
   Radio.
5. **Rest** (Mac): Vollansicht mit Visualizer, Equalizer, Feinschliff,
   Test am Gerät.

## Risiken

- **cpal auf iOS** ist weniger erprobt als auf dem Desktop. Hakt es in
  Etappe 3, wird nur die Ausgabeschicht gegen Apples `AVAudioEngine`
  getauscht; Decoder, EQ und Limiter bleiben.
- **UniFFI und Swift 6:** Die Unterstützung ist laut Projekt noch
  unvollständig. Falls nötig, wird das App-Projekt im Swift-5-Modus
  übersetzt.
