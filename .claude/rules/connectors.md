---
paths:
  - "girocrab-core/src/connectors/**"
---

# Bank-Konnektoren: End-to-End-Pflicht (kein reiner Core-Merge)

- Bei neuen Konnektoren oder Änderungen an ihrem Aufbau den [ADR 0001](../../docs/adr/0001-connector-architecture.md) lesen.
  Die Konnektor-Vorlage dient als Ausgangspunkt. Bestehende Konnektoren bilden auch Besonderheiten ihrer Bank ab.
- Ein neuer Bank- oder Depot-Konnektor gilt **nicht** als fertig und darf sein Feature-Issue nicht schließen, solange er nur als Parser in `girocrab-core/src/connectors/` existiert.
- Jeder Konnektor-PR muss zwingend alle vier Ebenen verdrahten:
  1. Core-Konnektor (`girocrab-core/src/connectors/`)
  2. Bankenkatalog / Preset-Registrierung
  3. FFI-Anbindung (`girocrab-core` / UniFFI)
  4. UI-Einrichtung & Tests in `GiroCrabApp`
- Vor jedem PR `bash scripts/lint-connectors.sh` ausführen.
