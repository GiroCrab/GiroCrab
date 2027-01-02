# GiroCrab – agent efficiency rules

Rust core (`girocrab-core`, UniFFI + serde) + native apps: `GiroCrabApp/` (macOS & iOS, SwiftUI), `GiroCrabLinux/` (Linux, Rust + Qt 6.6/QML), `GiroCrabWindows/` (Windows, Rust + Slint), `GiroCrabAndroid/` (Android, Kotlin + Jetpack Compose). Project skills live in `.claude/skills/`.

## File map (go here first; if a module is not listed, `grep -rn` in `girocrab-core/src/`)
Lists only what a file name does not tell: entry points, responsibilities spread over several files, pitfalls.
- `girocrab-core/src/vault.rs` – encrypted storage: open/key/migrate/snapshot only
- `girocrab-core/src/vault/` – `impl Vault` per feature: `accounts.rs`, `bookings.rs` (list_transactions/paging), `categories.rs`, `connections.rs` (bank logins, stored PIN), `rules.rs`, `settings.rs`, `merge.rs`, `print.rs` (print/PDF report from filter + selection, #3066)
- `girocrab-core/src/schema.rs` – versioned schema migrations (see `docs/ARCHITECTURE.md`)
- `girocrab-core/src/connectors/` – `mod.rs` (submodule decls + shared HTTP helpers), `types.rs` (`BankConnector`
  trait + DTOs), `catalog.rs` (`descriptor`, `make_connector*`), `bank_directory.rs` (search routing + curated PSD2 catalog),
  `sync_session.rs` / `transfer_session.rs` (FFI state machines), `persist.rs` (`impl Vault`: `store_fetch`,
  `begin_sync`/`begin_transfer`), `history.rs` (how far back a sync reaches: `sync.days_back`, full fetch of a login, #1043),
  `html.rs` (helpers for connectors that read web pages), tests in `connectors/tests/`; connector impls alongside: `fints/`, `comdirect.rs`,
  `trade_republic.rs`, `enable_banking.rs` (`needs_lean_request` 90d cap for Revolut/Spuerkeess/N26), `paypal.rs`
- `girocrab-core/src/importers/` – one-off file/web-capture importers; `moneymoney_import.rs` also reads CAMT/MT940 exports,
  `portal_import.rs` is Amex/Amazon Visa (web, CSV, PDF)
- `girocrab-core/src/booking_category.rs` – the only place that writes the category of a stored booking (`write_category` with an `Assignment` and a `Stamp`, `clear_categories`); `scripts/lint-sql-owners.sh` + `scripts/sql-owners.tsv` (CI)
- `girocrab-core/src/booking_edits.rs` – the only place that writes `note`, `note_ms`, `checked`, and `checked_ms` of a stored booking (`write_note`, `write_checked`, `take_note_if_untouched`, `take_checked_if_untouched`); enforced by `scripts/lint-sql-owners.sh` + `scripts/sql-owners.tsv` (CI)
- `girocrab-core/src/merchants.rs` – merchant matching (`MerchantRules`: the bundled table with the user's changes, per vault);
  `merchants/custom.rs` – the user's merchant settings (#1373): master switch, switched-off bundled merchants, own merchants, iCloud merge
- `girocrab-core/src/institutions.rs` – website domain of the institution behind a connection or account (for logos; docs: `docs/LOGOS_UI.md`): connector, BIC code, local Sparkasse/Volksbank → group brand
- `girocrab-core/src/security_prices.rs` – daily prices per ISIN or coin (coins under the key `crypto:BTC`); `security_prices/series.rs` decides what the price chart shows (stored + bank prices, trade marks); decision: ADR 0015
- `girocrab-core/src/document_links.rs` – linked receipts (#590): references to documents kept outside the vault, listed together with the stored files of `documents.rs`
- `girocrab-core/src/local_api.rs` + `local_api/server.rs` – local interface for external analysis (#136), read-only unless the user allows edits to categories/tags, splits or rules: queries, scope/token, Unix socket or Windows pipe server (`docs/local-api.md`)
- `girocrab-mcp/` – MCP stdio adapter for that socket (own crate, no core dependency outside tests; architecture, bundling, local testing: `docs/local-api-entwicklung.md`)
- [`docs/adr/`](docs/adr/README.md) – architecture decisions. Read the relevant ADR before changing architecture.
  Follow accepted decisions and their successors. Revisit rejected or superseded options only with new evidence or arguments.
- `girocrab-core/src/app_log.rs` – diagnostics log outside the vault (ADR 0007): events with typed details, never free text
- `girocrab-core/src/report_sanitizer.rs` – scrubs log/diagnostics text for public bug reports (`sanitize_report_text`)
- `girocrab-core/src/privacy.rs` – how private a kind of data is (`privacy_level`), read by the apps for bug report pictures and privacy mode (#3760)
- `girocrab-core/src/sys.rs` – the only `unsafe` code (libc wrappers); exceptions to `scripts/lint-no-obfuscation.sh` (CI, #948) go in that script.
- `GiroCrabApp/Sources/GiroCrabUI/PrivacyRedaction.swift` – `.sensitive()` modifier; `BugReport.swift` / `BugReportUI.swift` – Hilfe › Problem melden
- `GiroCrabApp/Sources/GiroCrabUI/AppModel.swift` – app state (all stored instance properties; static members stay in their feature file), init, vault lifecycle,
  `vaultOffMain`/`pinVault`; features live in `AppModel+<Feature>.swift` extensions: `Loading` (reloads, booking
  list paging, account markers), `Selection` (sidebar/period/search, pay cycle), `Editing` (categories, rules,
  notes), `Connections` (bank connections, settings, FinTS product ID), `Sync`, `Transfer`, `Documents`,
  `Recurring`, `Logos`, `Printing`; helper types in `AppModelTypes.swift`.
  An `AppModel+*.swift` file holds only `extension AppModel` blocks. Members the feature files share are internal
  but not for views: `scripts/lint-appmodel-internals.sh` (CI) lists them; add one there when you widen a `private`.
- `GiroCrabLinux/` – Linux desktop app (Rust + `cxx-qt` + QML); UI strings require English entries in `en-linux.json` (`python3 -I GiroCrabLinux/scripts/i18n-report.py`)
- `GiroCrabWindows/` – Windows desktop app (Rust + Slint in `src/` and `ui/`); must compile on macOS/Linux/Windows (`cargo clippy --manifest-path GiroCrabWindows/Cargo.toml --all-targets -- -D warnings`)
- `GiroCrabAndroid/` – Android app (`app/src/main/java/de/girocrab/app/`, Jetpack Compose + JNI bridge)

Other UI files live in the same `GiroCrabUI/` dir. A view with its own design page (`docs/*_UI.md`) names it in a comment on its type; a new view gets one.
Design context for reviews: `PRODUCT.md` (product, users, platforms), `DESIGN.md` (tokens and rules as they are today); UI audits follow `docs/ui-audit.md`, reports in `docs/ui-audits/`. Ignore `cashcrab-core/` and `CashCrabApp/` (legacy).

When introducing or changing a [recurring UI pattern](DESIGN.md#wiederkehrende-ui-muster), check comparable views and justify deviations. If another view would benefit, add one sentence to the PR description (`Übertragbar auf: …`) explaining how. Track follow-ups in separate, focused issues.

## Surgical diffs & minimalism (Karpathy / Ponytail rules)
- **Smallest viable diff:** Target **< 300 changed lines** and one single concern per PR so automated review does not hit `size L` / `hold`. Split multi-part work into stacked or sequential PRs.
- **Reuse `girocrab-core` & stdlib first:** Before writing a helper, check existing `girocrab-core` modules. Never add a crate or Swift package unless strictly necessary (every dependency change requires `THIRD_PARTY_NOTICES.md`, lockfile sync, and `cargo audit`).
- **No speculative scaffolding:** Touch only lines required by the issue. Do not add unrequested config flags, traits for single implementations, or dead fallback branches.
- **Test behavior, not implementation:** Every behavioral fix or feature ships with focused unit tests covering the user-observable behavior and privacy/redaction edge cases.
- **Repo skills (`.claude/skills/`):** Use `girocrab-preflight` before every commit/push, `girocrab-ui-parity` when porting features across macOS/Linux/Windows/Android, and `girocrab-connector` when adding or changing bank connectors.

## Builds
- **Swift-only change** (only `GiroCrabApp/**/*.swift`): NEVER rebuild `girocrab-core` or run `./build-xcframework.sh`, unless `./build-xcframework.sh --check` warns or the iOS simulator slice is missing. Run only `swift build -q` (in `GiroCrabApp/`) or `xcodebuild -quiet`.
- Rust change: `cargo check -q -p girocrab-core`; rebuild the xcframework only if the UniFFI API changed.
- Rust version: `rust-toolchain.toml` pins it for rustup, CI, release builds and `flake.nix` (not Flatpak: its manifest uses the SDK's `rust-stable`).
  Raise it only on purpose, in its own PR (then clippy + tests; `nix flake update rust-overlay` if `flake.lock` does not know the version).
  CI installs it with `rustup toolchain install`; a change to the file runs every Rust job.
- Before every push run `cargo fmt --all`: CI fails on `cargo fmt --check` and then skips the Swift job. Enable the hook once: `git config core.hooksPath .githooks`
  (pre-push runs every cheap CI lint via `scripts/verify-fast.sh --lint-only`, ~10 s; without the flag it adds clippy and the serde check for the changed files, `--tests` the unit tests).
- Always pass `-q`/`--quiet` to `cargo check`, `cargo test`, `xcodebuild`. If output is still long, pipe through `tail -n 40`.
- Before pushing a PR (also Swift-only ones; CI runs these on every PR): `cargo fmt --all -- --check` and `cargo clippy -q --workspace --all-targets -- -D warnings`. After pushing, look at `gh pr checks` only on demand.
  Under clippy the root `build.rs` skips the xcframework + Swift app build (~8 s instead of ~90 s after a core
  edit); `cargo check/build --workspace` still run it, so set `GIROCRAB_SKIP_SWIFT=1` for core-only checks.
- **CI runs the Linux jobs (`qt-minimum`, `debian`) of `ci.yml` for any change under `girocrab-core/**` (other than Markdown) or to `Localizable.xcstrings`**, not only for Linux files.
  Before pushing such a change: `python3 -I GiroCrabLinux/scripts/i18n-report.py` (every Linux UI text needs English, step
  "English UI texts") and `(cd GiroCrabLinux && cargo fmt -- --check)`. Its clippy/test steps need Qt: leave those to CI.
- **A red check on code the PR does not touch is usually inherited from `main`.** Before debugging it: run the failing step
  locally, check `git diff --quiet origin/main HEAD -- <dir>` (silent = same as main) and `gh run list -R GiroCrab/GiroCrab
  --workflow <name>` (other open PRs red on the same job = main's fault). Report it in the PR instead of "fixing" it there.
  Logs of a run that is still going: `gh api repos/GiroCrab/GiroCrab/actions/jobs/<job id>/logs --allow-escape-sequences`
  (`gh run view --log-failed` waits for the whole run).
- **Never push an empty commit to restart CI** (it runs everything again): comment `/rerun` (all failed jobs) or `/rerun <job>` on the PR
  (`.github/workflows/pr-rerun.yml`; PR author and collaborators). It tests the same commit; for a fix on `main`, merge `main`.
- Every `uniffi::Record` / `uniffi::Enum` in `girocrab-core` carries `#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]` right below its `#[derive(…)]` (front ends without UniFFI, e.g. Linux, exchange JSON). `scripts/lint-serde-feature.sh` checks it (CI) and `cargo check -q -p girocrab-core --features serde` must build; run both before pushing Rust changes.

## User-visible texts (no third-party brands)
Nutzersichtbare Texte (README, docs, Website, App-Strings, Release-Notes) nennen keine Marken anderer Banking- oder
Finanzsoftware und enthalten keine Vergleiche mit Fremdprodukten. Funktionen von GiroCrab werden sachlich und belegbar
beschrieben.
User-visible texts (README, docs, website, app strings, release notes) do not name brands of other banking or finance
software and contain no comparisons with other products. GiroCrab's features are described factually and verifiably.
Internal code identifiers (module, function, test and file names) are exempt; `scripts/lint-brand-names.sh` (CI) checks the rest.

## Don't read into context
- Generated bindings: `generated/**/girocrab_core.swift` (6k lines), the xcframework, `target/`, `.build/`.
- Data/large tables: `girocrab-core/data/*.tsv` (BIC/FinTS directories, merchant dictionary; parsed by `src/data_tables.rs`), icon/merchant SVG/JSON, `feed.json`, `craft.json`, `*.log`, `agent-session.jsonl`.
- In files > 200 lines, find the relevant part with `grep -n` first, then read as much around it as the change needs.

## Tests
- **Swift and UI tests** (main screens, screenshot inventory, iOS/iPadOS navigation and simulator, `swift test`, demo vault,
  `UserDefaults` tests): [`.claude/rules/swift-ui.md`](.claude/rules/swift-ui.md) › Tests. Read it before changing `GiroCrabApp/`.
- Swift package tests are also built for iOS (only in the daily iOS check): what GiroCrabUI declares only for the Mac needs `#if os(macOS)` in a test too (`scripts/lint-ios-compat.sh`).
- **Fix-Proof** (CI job `fix-proof`, `tools/fix_proof.py`, `docs/fix-proof.md`): a `fix:` PR that changes Rust production
  code of the root workspace needs a Rust test that FAILS on the base without the fix and passes with it (Swift and port
  fixes are not checked yet). Before pushing: `python3 -I tools/fix_proof.py check --base upstream/main`.
  A test that is also green without the fix proves nothing; rewrite it. Test through an interface that already existed:
  a test that only compiles with the fix is weak proof and not enough on its own. Untestable fix:
  `Fix-Proof: skip – <reason>` in the PR body (editing the body re-runs the check).
- Rust: `cargo test -q -p girocrab-core --lib <module>` for one module; whole `--lib` run ~10 s. It stays
  that fast only because unit tests skip `cipher_memory_security` (`cfg!(test)` in `Vault::apply_key`) and
  `.cargo/config.toml` builds SQLite with `SQLITE_DEFAULT_MEMSTATUS=0`: both make parallel test threads
  wait on each other (147 s with both on, 417 s with only memory security on). Tests that wait on timers use
  `#[tokio::test(start_paused = true)]`, never real sleeps.
- Perf: `COPIES=600 cargo run --release -q -p girocrab-core --example category_perf` times the core
  calls behind a category change on ~31k bookings (reference numbers in the file). Measure before
  claiming a speed-up; `limit` on `list_transactions` does not reduce core work.

## Architecture rules of thumb
- Every core call from Swift is synchronous and holds the vault mutex. Anything over ~16 ms goes
  through `AppModel.offMain` and checks `listGeneration` / vault identity before publishing.
  From UI code use `model.vaultOffMain { try $0.… }` (nil when locked/swapped) or
  `requireVaultOffMain` (multi-step jobs: `pinVault()`); views never touch `model.vault` (`isUnlocked` for the nil check) –
  `scripts/lint-vault-access.sh` enforces this in CI.
- `vault.list_transactions` enriches every row in the filter (merchant, flow, sums); `limit`/`offset`
  only trim the result. Never call it for a count or a sum – add a SQL aggregate.
- **Multi-currency invariant (#569):** Never sum amounts across different currencies into one total. `EUR` is the primary
  aggregate currency; non-EUR currencies are grouped and displayed separately per currency (*„Zusätzlich: …“*).
- **PR size & schema splitting:** Keep each PR to one focused concern (~15 files max). Oversized multi-feature PRs are
  automatically put on `hold` by the review gate. If a feature needs a schema migration, land the schema step + core model
  in a small standalone PR first so parallel PRs do not collide on `STEPS` numbers.
- **Code that moves money** (transfers, standing orders, direct debits): follow the nine rules in `CONTRIBUTING.md` ›
  "Code, der Geld bewegt" in new code and code you change anyway; do not refactor other code for them.
- An edit must either reload synchronously or declare what it invalidates (`rulesStale`,
  `dashboardStale`, `categoryRefreshTask`). A cancelled background load must never be the only
  thing that would have refreshed a view.
- Schema and index changes are a new entry at the end of `STEPS` in `girocrab-core/src/schema.rs`
  (never edit an existing entry). Bump = run `cargo run -q -p girocrab-core --example make_fixture_vault`
  and commit the new fixture (+ the `schema-v{N}.sql` the fixture test writes).
  Counts filter `deleted_ms IS NULL`: indexes they use must cover that column.

## Text size (#343, `GiroCrabUI/TextSize.swift`)
Rules for text styles, fixed sizes and charts in the Swift app: [`.claude/rules/swift-ui.md`](.claude/rules/swift-ui.md) › Text size.

## Sensitive UI (bug report screenshots, #301/#384)
Every new or changed view marks personal data with `.sensitive()` and amounts with `.sensitive(.amounts)`; sheets and popovers use
`.capturableSheet` / `.capturablePopover`. Read [`.claude/rules/swift-ui.md`](.claude/rules/swift-ui.md) › Sensitive UI before changing a view.
- Text that goes into a public issue (log lines, messages) only via `sanitize_report_text` with the vault's known
  terms; never paste raw log or bank text. New log/diagnostic fields get a test in `report_sanitizer.rs` or
  `BugReportTests`.

## Git, AI Attribution & Process Reflection
The PR card (`tools/export-ai-provenance.py`, `docs/ai-transparency.md`) reads only structured signals, so mark AI work like this:
- Every AI-authored commit gets `AI-Orchestrator: <model that orchestrates the session>` and a matching
  `Co-authored-by: <Model> <email>` trailer. Name the model that actually took part, never another one:
  `Google Gemini` / `gemini@google.com` when the maintainer `@dr-prinz` drives the session through Gemini
  (the default for the maintainer's sessions), otherwise the model the contributor names (`ChatGPT`, `Claude`,
  `Cursor`, `GitHub Copilot`, …). A coding agent that writes code adds `AI-Agent: <tool>` or `AI-Model: <model>`.
  Stage 1+2 (framing/orchestration) = `AI-Orchestrator`; stage 3 (code generation) = `Co-authored-by`, `AI-Agent`, `AI-Model`.
- Every AI-authored PR body ends with this section (German is fine; the five labels stay as written):
  ```
  ### 🤖 AI Process Reflection
  - **Human-Steering:** what the human specified or decided (architecture, security, scope)
  - **AI-Agency:** what the AI decided on its own (names, structure, edge cases)
  - **Review-Focus:** where a human reviewer should look first
  - **Security-Check:** what was checked for secrets/personal data (logs, `.sensitive()` redaction, new network/process/file access, dependencies + `THIRD_PARTY_NOTICES.md`); "Nothing relevant: <why>" is valid
  - **Perf-Check:** what was measured or ruled out (`offMain` for calls over ~16 ms, no `list_transactions` for counts/sums, `category_perf` numbers); "No hot path touched: <why>" is valid
  ```
- Optional trailers `Security-Check:` / `Perf-Check:` carry the same content as the bullets; the card shows both in stage 4. Before pushing run the checks in the PR checklist of `CONTRIBUTING.md`.
- This is a self-report, shown on the card as unverified. Never put real financial data, IBANs or secrets in it.
- **Community contributor PRs landed via an `origin` branch** (e.g. to resolve merge conflicts or apply a pre-merge fix
  without pushing to the contributor's fork): ALWAYS preserve the contributor's credit on squash-merge, either by
  - keeping their authorship (`git commit --author "<Name> <email>"`, or `gh pr merge --rebase` when the history is clean), OR
  - adding `Co-authored-by: <Contributor Name> <id+login@users.noreply.github.com>` (copied from the original commit's
    author header, `git log --format='%an <%ae>'`) to the PR body AND the squash commit message, so GitHub counts the
    commit in their contributor graph.

## Workflow
- **Verify locally first, never block on CI.** Targeted `cargo test`, `swift test`, `clippy`, `cargo fmt --all -- --check`
  and the `scripts/lint-*.sh` checks run locally before the push (together well under a minute for a focused change).
  After the PR is open do NOT sit in the session for 10–15 min with `gh pr checks --watch` (and never pipe a `--watch` to `tail`).
  Either enable auto-merge: `gh pr merge <N> --auto --squash --delete-branch` (enabled on the repo), or merge once the fast required check
  (lint/`card`) is green when local verification already covered the full test suite. Look at `gh pr checks <N>` (no `--watch`) only on demand.
- **Merge without waiting for the slow runners:** when the relevant local checks (`cargo test`, `swift test`, `scripts/lint-*.sh`)
  already passed on this Mac and `card` is green, do NOT wait for the cloud `CI / swift` / `CI / rust` runs: merge immediately with
  `gh pr merge <N> --squash --delete-branch --admin`.
- **After an admin squash merge, cancel the PR's CI runs that are still running**, above all its merge-queue runs: they are not
  stopped by the merge and keep runner slots busy. Check that the PR is `MERGED`, then
  `gh run list --event merge_group` (branch `gh-readonly-queue/main/pr-<N>-…`) and `gh run cancel <id>`.
  Never cancel runs of other PRs or of `main`.
- **Every submitted PR gets a CodeRabbit review:** watch the PR until its current head is reviewed (what counts: `CONTRIBUTING.md` ›
  "Draft until CodeRabbit review is complete"); the merge shortcuts above apply only after that. Drafts are not reviewed automatically:
  comment `@coderabbitai review`. The free limit is currently 2 reviews per hour per PR author, automatic reviews after a push included.
  On "Review limit reached", wait as long as that comment says, then comment `@coderabbitai review` again.
- **Never push to a PR while its CI is running:** the push cancels the run (`cancel-in-progress` in `ci.yml`). Check `gh pr checks <N>` first;
  if anything is pending, wait until it has finished, collect CI and review fixes meanwhile and push them together.
- Do both waits in the background (scheduled wake-up, no `--watch`), not by blocking the session.
- CI is one workflow (`ci.yml`); its `changes` job sets per-job flags from the changed files (PR: against the base, push to main: against the
  previous head, manual run: everything). Linux (`qt-minimum`, `debian`) runs for `GiroCrabLinux/**`, `girocrab-core/**` (not `*.md`) and
  `**/Localizable.xcstrings`; Flatpak for `GiroCrabLinux/**` and `girocrab-core/Cargo.toml`; `windows-core` for the core only; `windows-app` for
  `GiroCrabWindows/**` and the core, its release build + installer for `GiroCrabWindows/**`/`scripts/package-windows.ps1` only; `swift` for
  `GiroCrabApp/**` and the core (not again on main when the merge queue already passed it on that commit). The cheap lint steps of `rust` always run. In PRs Debian/Flatpak build only amd64/x86_64 (arm64/aarch64 on main).
- `rust` (fmt, lints, clippy, `cargo test --workspace`) runs on Ubuntu; the macOS-only branches of the local API are tested in `swift`.
  The macOS caches of `swift` (XCFramework, Rust dependencies) are written by `macos-rust-cache.yml` on main; its cache keys must match `ci.yml`.
  Only `main` writes the Rust cache (`save-if`), PRs restore it: the repository's 10 GB Actions cache is small, branch caches evicted main's.
  `cache-cleanup.yml` deletes a PR's caches (`refs/pull/<N>/merge`) when it is closed or merged. Check the size: `gh api repos/GiroCrab/GiroCrab/actions/cache/usage`.
- Branch from `upstream/main`, push to `origin` (fork), PR against `GiroCrab/GiroCrab`. PR title
  and description in German, conventional-commit prefix (`feat:`, `fix:`, `perf:`, `ci:`, `docs:`).
- The local xcframework is whatever branch last ran `./build-xcframework.sh`. Before trusting
  `swift build` errors, run `./build-xcframework.sh --check` (silent + exit 0 = bindings match the
  core sources; the hooks in `.githooks` run it after checkout/merge/rebase) and rebuild if it warns.
- `Localizable.xcstrings` is sorted by key (CI: `scripts/xcstrings.py check`): never append at the end. After adding
  keys run `scripts/xcstrings.py format` (`GiroCrabApp/Tools/update-localizations.sh` writes the same form).
  Merge driver for conflicts, once per clone: `git config merge.xcstrings.driver 'scripts/xcstrings.py merge %O %A %B'`.

## Lockstep: README, screenshots, releases, website
README, screenshots, icon, download buttons, releases and the website `GiroCrab/girocrab.de` change together. Read
[`.claude/rules/release.md`](.claude/rules/release.md) before changing `README.md`, `docs/screenshots/**`, `docs/assets/**`, the app icon or releasing.

## Third-party notices (dependencies)
Every dependency change (Cargo or Swift package) updates `THIRD_PARTY_NOTICES.md` in the same PR; core changes also sync the Linux
lockfile and Flatpak sources. Read [`.claude/rules/dependencies.md`](.claude/rules/dependencies.md) before changing a dependency
and before every release (`scripts/check-third-party-notices.sh` must pass before `scripts/notarize.sh`).

## Release checklist (`scripts/notarize.sh --upload vX.Y.Z`)
Checklist and nightly/TestFlight commands: [`.claude/rules/release.md`](.claude/rules/release.md).

## Data tables
`girocrab-core/data/*.tsv` are embedded at compile time and parsed by `src/data_tables.rs`: `bic_directory.tsv` (BIC, bank name), `securities.tsv` (ISIN, website domain),
`fints_directory.tsv` (FinTS endpoints), `merchants.tsv` (merchant dictionary). Never read them whole; `grep -n` a key instead.

## Bank-Konnektoren: End-to-End-Pflicht (kein reiner Core-Merge)
Ein Konnektor gilt erst als fertig, wenn Core, Bankenkatalog, FFI und UI-Einrichtung samt Tests verdrahtet sind. Vor Arbeiten an
Konnektoren [`.claude/rules/connectors.md`](.claude/rules/connectors.md) lesen.

### UI-Änderungen in Pull Requests (Pflicht: Vorher / Nachher)

- Jeder PR, der sichtbare Oberflächen ändert (`GiroCrabApp/**/*.swift`, `GiroCrabLinux/qml/**`, `GiroCrabWindows/ui/**`, `GiroCrabAndroid/**`), **muss** in der PR-Beschreibung:
  1. **konkret beschreiben**, was sich sichtbar und im Verhalten ändert (Ansicht, Element, Vorher vs. Nachher),
  2. **Vorher- und Nachher-Screenshots** nebeneinander zeigen (ausschließlich mit Demo-Daten – macOS/Linux `--demo-seed`, Windows `GIROCRAB_DEMO_SEED=1`, Android „Demo-Bank ausprobieren“ –, niemals echte Bank-/Personendaten).
