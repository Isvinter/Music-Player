# Arbeitsregeln für dieses Projekt

## Branches und Meilensteine

- **Immer in einem Extra-Branch arbeiten** — nie direkt auf `main`
  committen. Pro Feature bzw. Meilenstein einen eigenen Branch
  (abgehend vom aktuellen Stand des Projekts).
- Nach Abschluss eines Meilensteins: erst Verifikation
  (`cargo test --workspace`, `cargo clippy --workspace --all-targets
  -- -D warnings`, `cargo fmt --check`), dann **Rückfrage an den
  Nutzer**, ob zusammengeführt werden soll. Erst danach in `main`
  zusammenführen und anschließend auf das Remote pushen.
- In Zukunft zusätzlich einen **Pull Request** anlegen, damit
  Änderungen dokumentiert und nachvollziehbar bleiben — als
  Vorschlag an den Nutzer, nicht stillschweigend.

## Aktueller Stand

- Standard-Branch ist `main` (Stand 2026-12-24), lokal und auf dem
  Remote. Der frühere Branch `mp3-player` ist darin aufgegangen und
  gelöscht.
- Die iOS-App unter `ios/` lässt sich nur auf einem Mac bauen und
  testen, siehe Abschnitt „iOS-App“ in der `README.md`. `crates/core`
  und `crates/ffi` sind auch unter Linux testbar.
