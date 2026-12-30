---
paths:
  - "README.md"
  - "docs/screenshots/**"
  - "docs/assets/**"
  - "GiroCrabApp/Xcode/App/Assets.xcassets/AppIcon.appiconset/**"
  - "GiroCrabApp/Assets/girocrab-icon.svg"
  - "scripts/notarize.sh"
---

# README, website and releases

## Lockstep: README, screenshots, releases, website
`GiroCrab/girocrab.de` (clone next to this repo as `../girocrab.de`) and the newest icon from
`GiroCrabApp/Xcode/App/Assets.xcassets/AppIcon.appiconset` must ALWAYS be updated together
whenever `README.md`, `docs/screenshots/**`, `docs/assets/**` or a release changes:
- Icon: `docs/assets/app-icon.png` (256 px, cropped from `icon-1024.png`) and `GiroCrabApp/Assets/girocrab-icon.svg` mirror the appiconset; the website's `img/` icons too. Never reuse the old logo.
- Download buttons `docs/assets/download-macos.svg` / `download-ios.svg` carry the version; the site hero must show the same version and links.
- Marketing screenshots: listed in `docs/screenshots/site-shots.tsv`; `python3 -I scripts/ui-shots.py site [--ios]` re-shoots them with demo data into `build/ui-shots/site/` (comparison page `index.html`), `python3 -I scripts/site_shots.py apply build/ui-shots/site` copies them to `docs/screenshots/` and `../girocrab.de/img/screenshots/` and updates the image sizes on the site. `scripts/notarize.sh --upload` runs `scripts/release-site-shots.sh` for stable tags: after ≥ 300 changed lines in `GiroCrabApp/Sources` since the previous stable tag it re-shoots, opens the comparison and, after confirmation, opens a README PR and pushes the site (`--no-shots` skips).
- Never remove from `../girocrab.de/index.html` the support section `#unterstuetzen` ("☕ Projekt unterstützen (Freiwillige Zuwendung)", paypal.me/aprinz) and its `THIRD_PARTY_NOTICES.md` link; keep it above the footer on every sync.
- Social preview: `og:image`/`twitter:image` use the square `og-logo-v2.png` (512×512, from `icon-1024.png`; `twitter:card=summary`). Regenerate it when the icon changes.
- Automated: `scripts/sync-docs-and-website.sh` (`--dry-run` / `--push`) syncs version strings and the `<!-- sync:connectors -->` blocks (from `catalog.rs`) in README + site, and the site's `<!-- sync:news -->` block ("Neu in v…", from the README section `### ✨ Neu in v…`); runs from `release.yml` (on publish) and `nightly.yml` (needs secret `WEBSITE_DEPLOY_TOKEN`, see `docs/docs-website-sync.md`). Other prose and screenshots stay manual.
- Commit + push both repos in the same session. `scripts/notarize.sh` warns if the site lacks the new version.

## Release checklist (`scripts/notarize.sh --upload vX.Y.Z`)
- Before running: update `../girocrab.de` + icon/buttons/screenshots in lockstep (see above); bump `version` in `Cargo.toml`, and in `README.md` rename `### ✨ Neu in v…` / `### ✨ What's new in v…` to the new version with updated highlights (DE + EN).
- The script aborts if `Cargo.toml` differs from the tag (override: `ALLOW_VERSION_MISMATCH=1`) or if those README headings lack the tag version.
- It also aborts unless `ios-release-check.yml` (iPhone + iPad in the simulator) passed on exactly the commit `HEAD` (`scripts/check-ios-release.sh`; stable and beta, not `--nightly`).
  Merge the version bump first, then start the check on that commit: `gh workflow run ios-release-check.yml -R GiroCrab/GiroCrab --ref main` (about 1.5–2 h); any later commit needs a new one.
  Emergency override: `ALLOW_UNCHECKED_IOS=1`, also for re-uploading a tag from before this check.
- It sets `MARKETING_VERSION` in `project.pbxproj` and `Aktuelle Version: **v…**` / `Current version: **v…**` in `README.md` (stable tags only), then verifies both. Commit those changes afterwards.

## Release / nightly commands (`scripts/notarize.sh`)
- Mac only (nightly on GitHub): `./scripts/notarize.sh --nightly`
- Mac (nightly on GitHub) + iPhone (TestFlight upload incl. automatic build bump): `./scripts/notarize.sh --nightly --ios`
- Official release (Mac on GitHub + iPhone to TestFlight): `./scripts/notarize.sh --upload vX.Y.Z --ios`
- `--ios` increments `CURRENT_PROJECT_VERSION` in `project.pbxproj` by +1 (working tree only, NOT committed: commit it afterwards),
  runs `./build-xcframework.sh`, archives and uploads. `MARKETING_VERSION` is taken from the project unless
  `IOS_MARKETING_VERSION=x.y.z` is set (pins only the iOS archive; a changed version triggers a 24 h TestFlight beta review,
  a new build under an approved version does not). Example: `IOS_MARKETING_VERSION=0.6.1 ./scripts/notarize.sh --nightly --ios`.
- Check the TestFlight version/build before running; a build number must be higher than any already uploaded for that version.
