---
paths:
  - "**/Cargo.toml"
  - "**/Cargo.lock"
  - "GiroCrabApp/Package.swift"
---

# Third-party notices (dependencies)

- **Rule:** whenever dependencies in `Cargo.toml` (any workspace crate), `Cargo.lock` or `GiroCrabApp/Package.swift` are added, removed or upgraded (and before every release), `THIRD_PARTY_NOTICES.md` MUST be updated in the same commit/PR (name, version, exact license, repository).
- Linux: whenever `girocrab-core/Cargo.toml` dependencies or versions change, also sync `GiroCrabLinux/Cargo.lock` (`cargo update -w --manifest-path GiroCrabLinux/Cargo.toml`) and `GiroCrabLinux/packaging/flatpak/cargo-sources.json` (`GiroCrabLinux/packaging/flatpak/update-cargo-sources.sh`) so Flatpak CI (`--locked --offline`) stays green.
- Dependabot's Cargo PRs get both as one commit from `.github/workflows/dependabot-cargo.yml` (`update-cargo-sources.sh` + `scripts/update-notice-versions.py`). Its checks start once someone with write access clicks "Approve workflows to run". Versions the script leaves (another license, several candidates) fail `update-notice-versions.py --check` in CI: correct them by hand. Merging is manual.
- Swift packages in `GiroCrabApp/Package.swift` use `exact:` versions (no `Package.resolved` in the repo); upgrade one only on purpose, together with its notices row.
- Check: `scripts/check-third-party-notices.sh` fails if a direct crate or Swift package is missing from the notices, or a Swift package is not pinned with `exact:` to the version in its row (also runs in CI). Run it before pushing and before `scripts/notarize.sh`.
