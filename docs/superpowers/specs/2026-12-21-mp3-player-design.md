# MP3-Player — Design (Schritt 1: Linux-App)

Datum: 2026-12-21
Status: Entwurf zur Freigabe

## Zweck und Warum

Ein optisch ansprechender, übersichtlicher und funktionaler MP3-Player in Rust,
der auf schwacher Hardware effizient läuft und wenig Energie verbraucht.
Erste Plattform ist Linux; die Architektur wird von Anfang an so aufgebaut,
dass eine Portierung (z. B. auf Mobile) ohne großen Umbau möglich ist.

Die Musikbibliothek des Nutzers ist groß und heterogen: Die Sammlung stammt
aus den Jahren 2005–2008 (Filesharing-Ära), Metadaten sind lückenhaft und
inkonsistent. Der Player muss damit robust umgehen, ohne zu blockieren oder
abzustürzen.

## Ziele

- MP3-Wiedergabe mit klassischer Steuerung: Play/Pause, Zurück, Weiter,
  Seek per Klick/Ziehen, Lautstärke, Shuffle, Repeat (aus / alle / einen),
  automatischer Übergang zum nächsten Titel.
- Musik hinzufügen: einzelne Dateien oder mehrere gleichzeitig — per
  Drag & Drop aus dem Dateimanager und per Datei-Auswahlfenster (Mehrfachauswahl).
- Playlists: mehrere benannte Playlists, anlegen/umbennen/löschen,
  hinzufügen in die ausgewählte Playlist, Doppeltipp startet Wiedergabe,
  Umordnen per Ziehen, Titel entfernen. Playlists werden auf der Platte
  gespeichert und überleben einen Neustart. Einträge sind absolute Pfade
  mit beim Hinzufügen zwischengespeicherten Metadaten; Entfernen/Umordnen
  geht über den Eintrag, nicht über den Pfad — dieselbe Datei darf
  mehrfach vorkommen. Fehlende/verschobene Dateien bleiben als Eintrag
  stehen, werden als „Datei fehlt“ markiert und bei der Wiedergabe
  übersprungen, nicht automatisch gelöscht.
- Equalizer: 10 Frequenzbänder, jeweils −12 bis +12 dB, Presets
  (Flat, Bass+, Treble+, Pop, Rock), benannte eigene Presets
  (anlegen/umbenennen/löschen); eines kann als Standard markiert werden,
  „Zurücksetzen“ stellt den Standard wieder her (nicht zwingend Flat).
- Visualisierung: Balken für verschiedene Frequenzbereiche (FFT-Spektrum),
  Anzahl der Balken einstellbar (16 / 32 / 64), flach oder mit Verlauf.
- Metadaten: Titel, Künstler, Album, Dauer aus ID3-Tags; Fallback auf
  Dateinamen-Parsing (`Künstler - Titel.mp3`), danach reiner Dateiname.
- Kompakte, dunkle („C“-Richtung) Oberfläche mit klar abgegrenzten,
  per Ziehen anpasbaren Bereichen (Layout 2, siehe unten).
- Einstellungen: Visualisierungs-Optionen, Lautstärke merken,
  Equalizer-Standard/Reset.
- Wiedergabe-Semantik: Die Wiedergabe arbeitet mit einer Momentaufnahme
  der Playlist (Reihenfolge und Shuffle-Verlosung) ab dem Start;
  Änderungen in der Playlist greifen erst ab der nächsten Wiedergabe.
  „Zurück“ geht zum Anfang des Titels, wenn mehr als 3 Sekunden gespielt
  wurden, sonst zum vorherigen Titel. Repeat-einen wiederholt bei
  automatischem Übergang; ein manuelles „Weiter“ springt trotzdem zum
  nächsten Titel. Am Ende der Playlist: bei Repeat-aus Stopp, bei
  Repeat-alle von vorne.
- Leistungs-Ziel: Bis zu ca. 10.000 Titel pro Playlist ohne spürbare
  Verzögerung, Start ohne Scannen der SSD, Seek ohne komplettes
  Neudekodieren. Die Sammlung insgesamt umfasst über 100.000 Dateien —
  sie soll nie vollständig in einer Playlist landen.

## Nicht-Ziele (bewusst weggelassen, Schritt 1)

- Bibliotheks-Indexierung / durchsuchbare Musikbibliothek (ganze Sammlung
  scannen). Nur hinzugefügte Dateien werden verarbeitet.
- Cover-Art.
- Andere Formate als MP3.
- Gapless, Crossfade, Wiedergabegeschwindigkeit.
- Internet-Streaming, Online-Dienste.
- Mobile Implementierung — nur portierbare Architektur, kein Mobile-Build.
- Themes / helle Ansicht.

## Anti-Ziele (was der Player nicht sein darf)

- Kein Start-Scan der gesamten SSD.
- Keine permanente Neuzeichnung der GUI im Leerlauf (Energieverschwendung).
- Kein Dekodieren oder Audio-Verarbeiten auf dem UI-Thread.
- Kein Stromfresser durch unnötige Hintergrundarbeit.

## Einschränkungen

- Sprache: Rust (`rustc`/`cargo` 1.99.1 vorhanden).
- Zuerst Linux; GUI- und Audio-Stack müssen plattformübergreifend sein
  (keine Linux-only-Bibliotheken im Kern).
- Schwache Hardware / geringer Energieverbrauch sind hartes Kriterium,
  nicht nur Wunsch.

## Ansätze (erwogen)

### A) egui / eframe + symphonia + cpal + rustfft — gewählt

GUI: `eframe` (Rust-nativ, plattformübergreifend, stark individualisierbar).
Audio: `symphonia` dekodiert MP3, `cpal` spielt direkt aus; dazwischen liegt
die eigene DSP-Strecke (Equalizer, Lautstärke, FFT-Abgriff) — Equalizer und
Visualisierung sitzen *in* der Audiokette, nicht daneben. Resizable Panels
decken die per Ziehen anpassbaren Bereiche ab. Drag & Drop und Datei-Dialog
sind über egui bzw. `rfd` portabel verfügbar. Leerlauf-Neuzeichnung ist
vermeidbar (Repaint nur bei Wiedergabe/Interaktion).

Nachteil: Kein fertiges natives Aussehen — das Design ist eigene Arbeit.

### B) Slint + symphonia + cpal

Deklarative UI-Sprache, gute Mobile-Unterstützung. Abgelehnt: UI in Slint
statt Rust, kleinere Rust-Community/Beispiele, weniger Designfreiheit.

### C) Iced + rodio

Elm-artig, gutes Gefühl für native Apps, `rodio` spielt MP3 mit wenig Code.
Abgelehnt: `rodio` macht Equalizer/Visualisierung in der Kette ungemütlich,
Effizienz auf schwacher Hardware weniger vorhersehbar, schwächerer
Mobile-Support.

## Entscheidenes (vom Nutzer bestätigt)

- Ansatz A (oben).
- Layout 2: Steuerung + Visualisierung oben, Playlist unten breit,
  Equalizer und Einstellungen in der rechten Spalte. Alle Bereiche per
  Ziehen in der Größe anpassbar, ebenso das gesamte Fenster.
- Equalizer: 10 Bänder, −12…+12 dB, Presets, eigene Einstellungen speicherbar.
- Playlists: mehr benannte, persistent (portables JSON), wie oben beschrieben.
- Metadaten: ja, mit Dateinamen-Fallback.
- Steuerung: wie oben (Play/Pause, Vor/Zurück, Seek, Lautstärke, Shuffle,
  Repeat).
- Einstellungen: klein gehalten — Visualisierung (Balkenanzahl, Stil),
  Lautstärke merken, Equalizer-Standard/Reset.

## Architektur (Entscheidung: portierbarer Kern)

Workspace mit strikter Trennung:

- **`core`-Kern (ohne GUI-Abhängigkeiten):** Audiokette (Dekodierung,
  Equalizer, Lautstärke), Playlists und Persistenz, Metadaten-Extraktion
  mit Fallback, Wiedergabe-Logik (Warteschlange, Shuffle, Repeat, Seek).
  Dieses Crate kennt weder egui noch Linux und ist der Teil, der später
  in eine andere Hülle übernommen wird.
- **`gui`-App (eframe/egui):** nur Darstellung und Eingaben — Layout 2,
  Panels, Drag & Drop, Datei-Dialoge, Visualisierungs-Zeichnung. Sie ruft
  den Kern auf und liest Zustands-Snapshots, sie enthält keine
  Audio-Logik.

Persistenz: Playlists und Einstellungen als JSON im plattformüblichen
App-Data-Verzeichnis (z. B. über `dirs`), atomar geschrieben (temporäre
Datei + Umbenennen). Rohdateien der MP3s werden nie verändert.

## Audiokette (Zielbild)

Dekodierung (`symphonia`) läuft in einem eigenen Thread und speist einen
Ringpuffer. Die Ausgabe (`cpal`) zieht Samples aus dem Puffer durch die
DSP-Strecke: Equalizer (Kaskade von Biquad-Filtern, 10 Peaking-Bänder)
und Lautstärke. Ein Abgriff der verarbeiteten Samples speist die
FFT-Berechnung (`rustfft`); die GUI erhält nur die fertigen Balkenwerte
als Snapshot und zeichnet sie. Seek setzt den Decoder an der Zielposition
neu an, statt die Datei komplett zu dekodieren. Die Visualisierung läuft
nur während der Wiedergabe (ca. 30 fps); im Leerlauf wird nicht
neu gezeichnet.

## Entscheidungen des Bauers (markiert, ohne Freigabe)

- **Ordner per Drag & Drop / Dialog:** Ein abgelegter Ordner wird rekursiv
  nach `.mp3`-Dateien durchsucht und zur ausgewählten Playlist hinzugefügt.
  (Erweiterung von „mehrere Dateien“, sinnvoll bei großer Sammlung.)
- **Metadaten-Bibliothek:** `lofty` für ID3-Extraktion (falls die
  Symphonia-Metadaten nicht ausreichen); nur für hinzugefügte Dateien,
  nicht beim Start.
- **Standard-Frequenzen der 10 EQ-Bänder:** 31, 62, 125, 250, 500, 1k,
  2k, 4k, 8k, 16k Hz.
- **Fehlerbehandlung:** Unlesbare/kaputte Dateien werden mit einer kurzen
  Meldung übersprungen, nicht blockierend und nicht absturzverursachend.
- **Tests:** Einheitstests für EQ-Mathematik, Playlist-JSON-Rundreise und
  Dateinamen-Fallback-Parsing; Audiokette manuell verifiziert.

## Was offen bleibt

- Die konkrete visuelle Feinabstimmung (Schriftgrößen, Abstände, exakte
  Farben) wird beim Bauen festgelegt, solange die „C“-Richtung (dunkel,
  kompakt, klar abgegrenzt) eingehalten wird.
- Mobile Portierung bleibt eine spätere, eigene Aufgabe — diese Architektur
  hält sie nur offen.
