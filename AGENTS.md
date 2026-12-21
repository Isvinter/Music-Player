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

- Es gibt (Stand 2026-12-21) noch **kein `main`** lokal oder auf dem
  Remote; `origin/HEAD` zeigt auf `origin/mp3-player`. `main` wird
  bei der ersten Zusammenführung angelegt.
