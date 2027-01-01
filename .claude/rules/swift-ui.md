---
paths:
  - "GiroCrabApp/**"
---

# Swift app: tests, text size, sensitive UI

## Tests
- **Main screens** (`docs/ui-screens.tsv`, `python3 -I scripts/ui-screens.py list [--platform macos|ios|ipados] [--rank N] [--json]`): the main
  screens of the app with a review rank (smaller = more important, not usage frequency; the table holds rank 1: always review, must be reachable in
  the simulator via `launch` = arguments after `--demo-seed`, or an XCUITest), the platforms where the route works and the covering test. Use it to
  list what a UI review or an Impeccable pass must cover. A new main screen (`MainColumn` case, sidebar entry, settings tab) gets a row in the same PR.
  Only a run on the platform shows that a route opens the screen it names.
  Screenshot inventory for UI reviews (local, not CI): `python3 -I scripts/ui-shots.py macos|iphone|ipad [--only <view|kind-view>]` writes every row with
  a launch route, light and dark, to `build/ui-shots/<platform>/` with a `manifest.json`; exit 1 if an image is missing. macOS needs `swift build -q`;
  iPhone/iPad build the app (xcframework with the simulator slice) under a separate bundle id with announcements off and a fixed status bar.
  Overview page with buttons to (re)generate: double-click `scripts/ui-shots.command` (or `ui-shots.py serve --open`); `ui-shots.py index|compare` build the HTML page without a server; `ui-shots.py pdf` (button "Review-PDF" on the page, macOS only) writes `review.pdf` (high-res) and `review-klein.pdf` (under 25 MB) with one landscape page per screen.
- **iOS/iPadOS navigation & simulator** (XCUITests in `GiroCrabApp/Xcode/UITests/`, not part of `swift test`; CI runs them once a day on main
  and before every release, `ios-release-check.yml`, not for PRs):
  - Run `scripts/ui-nav-check.sh [iphone|ipad|both] [NavigationTests/<test>]` after every change to the iOS/iPadOS root structure
    (`RootView.swift`: tab bar, split view, sidebar, detail sheet; `SidebarView.swift`; toolbar menus). It checks that the booking list, wealth, documents,
    planned, direct debits and subscriptions open (not every `--view` value), the sidebar opens, the settings menu is reachable and the booking list scrolls. iPhone ~7 min; needs the iOS
    simulator slice (`./build-xcframework.sh`, not `--no-sim`). A new tab or page gets a test in `NavigationTests.swift`
    (helpers in `NavigationSupport.swift`). Exit code 1 = a test failed, 2 = setup, 3 = no simulator, 4 = no test ran, 64 = wrong call; results and full logs in `build/ui-nav-check/`.
  - The package tests must also build for iOS: `cd GiroCrabApp && xcodebuild build-for-testing -scheme GiroCrabApp-Package -destination 'generic/platform=iOS Simulator' ARCHS=arm64`.
    Tests of macOS-only types or tools (`Process`, `NSWindow`) go into `#if os(macOS)`.
  - Reach a page in the simulator without tapping (`simctl` cannot tap, a headless simulator has no window): launch with
    `--demo-seed --view <alle|vermoegen|vermoegen-cash|vermoegen-wertpapiere|vermoegen-ausschuettungen|vermoegen-sachwerte|belege|geplant|neu|lastschriften|abos|alltag|sparplaene>`; also
    `--pick <merchant|document|asset|pending|split>`, `--demo-sheet` (`sidebar`: iPad with the sidebar open), `--demo-logos <duckduckgo|google>` (logo provider on), `--demo-filter`, `--select <account>`, `--demo-sync` (TAN sheets), `--demo-settings` (`general|banks|merchants|security` also on
    iOS/iPadOS; `documents|external` macOS only) (`LaunchOptions.swift`, `AppModel.swift`
    `initialView`). Anything else: write an XCUITest.
  - iPhone/iPad screenshots (before/after for PRs): recipe in `docs/ui-audit.md` › iPhone (separate bundle id, announcements off).
- Swift: `cd GiroCrabApp && swift test -q --filter <Suite>`; whole suite ~30 s. `AppModel` tests
  run against a demo vault: `AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))`,
  pattern in `Tests/GiroCrabUITests/SelectionLoadTests.swift`. Run them before pushing. Every demo vault of a test run is
  its own copy of one seeded file (`AppModel.openSeededDemoVault`): build a model per test, don't share one between tests.
- Tests, die `UserDefaults.standard` nutzen, tragen `// test: serial-defaults` (läuft seriell nach der parallelen Phase, `scripts/swift-test-split.sh`). In der parallelen Phase teilen sich die Tests einer Klasse einen Prozess; stören sie sich dabei, bekommt die Datei `// test: own-process`. Eigene Suites immer über `testDefaultsSuite("<Label>")` (`scripts/lint-test-defaults.sh`).

## Text size (#343, `GiroCrabUI/TextSize.swift`)
macOS has no Dynamic Type; the app scales text itself (Einstellungen › Allgemein › Schriftgröße, ×1/1.15/1.3).
- Text styles: `.appFont(.caption, weight: .semibold, design:, monospacedDigit: true)`, never `.font(.caption…)`
  (`scripts/lint-fonts.sh`, CI). `.font(.system(size:))` only for icons/signets, which must not scale.
- Text inside a macOS sidebar `List` row needs `.appDefaultFont()` on the `Text` itself (the List overrides the scene font).
- Form section headers (macOS grouped `Form`): `Section { … } header: { Text("…").appSectionHeader() }`,
  not `Section("…")` – the scaled scene font drops the header's bold. Not in `List`s or menus (own style).
- Fixed widths/heights that hold text: multiply by `@Environment(\.textScale)` (see sidebar `macColumnWidth`,
  chart axis label widths). Don't add `minimumScaleFactor` to make text fit (it shrinks only some labels):
  allow a second line, or `.fixedSize()` on what must never truncate (amounts) so the name truncates instead.
- Swift Charts: `AxisValueLabel()` / `AxisValueLabel(format:)` keep the system size; use
  `AxisValueLabel { Text(…).appFont(.caption2).fixedSize() }` (without `fixedSize` the label is cut off).
- Stay at system size (acceptable, like Mail/Finder): segmented pickers, toolbar items, menus, alerts, picker values.
- Check visually: `swift build -q` in `GiroCrabApp/`, then
  `.build/debug/GiroCrabMac --screenshot <png> --text-size larger [--demo-sheet …|--demo-settings …]`
  next to `--text-size standard` (`--screenshot` alone always renders standard).

## Sensitive UI (bug report screenshots, #301/#384)
"Problem melden" captures the main window (macOS: the window showing `MainSplitView`; iOS: the root view), the
sheet or popover over it and, on macOS, the tracked windows in front of it (the Settings window and its sheets),
with personal data covered, so every new or changed view in there must mark what it shows.
Other windows (Hilfe, Abruf-Protokoll), alerts and print output are never captured:
- Sheets and popovers are presented with `.capturableSheet` / `.capturablePopover` instead of `.sheet` / `.popover`
  (`GiroCrabUI/ReportDialogs.swift`; `scripts/lint-report-dialogs.sh` fails otherwise). Their content is redacted like
  the main window and drawn into the picture at its place; text fields, text editors and web views (bank/portal logins) are
  covered by the capture itself, on macOS also pop-up menus. An iOS menu-style `Picker`/`Menu` draws its value itself, so mark
  it `.sensitive()`. An alert or a non-capturable presentation leaves the picture without it and the report says so.
  A view that must never be captured (the report itself) carries `// report: not captured (<why>)`.
  macOS closes an open popover when the report window takes the focus, so only a sheet (or a popover over a
  window that keeps the focus) is in the picture there; iOS/iPadOS keep it.
- A macOS window of its own is captured only when tracked: the `Settings` scene carries `.reportCapturable()`,
  so its views get the redaction environment and its window (with its sheets) is drawn over the main window.
  A window that must never be captured (the report itself) carries no tracker or one with role `.report`.
- `.sensitive()` on anything personal: IBANs, account names and numbers, owners, counterparties, merchant
  names/initials/guessed domains, purposes, references, notes, documents and their previews.
  `.sensitive(.amounts)` on money and quantities: amounts, balances, sums, shares, chart axis values and readouts, loan
  figures; text mixing both gets `.sensitive([.personal, .amounts])` (a requested `.personal` redaction hides amounts too,
  `ReportRedaction.effective`). `.sensitive(.tagNames)` for tag names; the core decides how private
  a kind of data is (`girocrab-core/src/privacy.rs`, #3760).
  `.sensitive(.labels)` for category, group, budget and security names
  (hidden only on request). Dates, bank/connector names, logos of known brands and error texts stay visible;
  a recipient's bank looked up from the IBAN is personal (it narrows down the IBAN).
- The modifier does not draw the content (opacity 0) and puts a soft, fixed smudge in its place (gradients, no `.blur`),
  so it also covers AppKit/UIKit-backed views (TextEditor, PDFView). Never use `.redacted(reason:)`, `.blur` or a plain
  overlay for this. In privacy mode it also disables the content (a hidden field gives up the focus, #2717), not during a capture. In a parameter string use `redaction.masking(text, .amounts)` for an amount.
- Text that is a parameter (`navigationTitle`, `ContentUnavailableView(description:)`, `.help`, title bars) cannot
  carry the modifier: read `@Environment(\.reportRedaction)` and substitute (see `WindowTitle`, the empty state in
  `BookingStreamView`). AppKit/UIKit-drawn search fields are handled in `BugReport` – new platform text controls
  outside SwiftUI need the same.
- Check a view: `swift run GiroCrabMac --demo-seed --redact --screenshot /tmp/r.png` (`--redact=labels` for labels)
  or `--privacy` / `--privacy=all` (privacy mode).
  A dialog in the picture: `--demo-seed --demo-sheet report:<sheet>` (e.g. `report:transfer`, `report:category`)
  opens the report over that demo sheet.
- Tests of redaction and layout read what a view draws: `DrawnContent(view)` (texts, their places, size) and `drawsColor(view)`
  in `Tests/GiroCrabUITests/DrawnContent.swift`. Check that the text is there while visible, then that it is gone while hidden.
  An empty PDF selection can also mean rasterization. Keep a nonsensitive label readable in the hidden state or use
  `assertMasked` for isolated content on a transparent surface. Test bars, backgrounds and icons separately with
  visible controls (`assertHidesColor`, `drawsColor`). Only opt into `PlainDisclosureGroupStyle` for text extraction
  when the standard style rasterizes the page. It changes layout. Use localized strings and the app formatter.
  Never compare two pictures byte for byte. CI checks common picture APIs (`scripts/lint-picture-tests.sh`).
