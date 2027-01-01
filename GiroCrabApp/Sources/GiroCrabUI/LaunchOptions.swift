import Foundation

/// Command line / environment switches.
///
///  --demo-seed            fill a throw-away vault with demo data
///  GIROCRAB_DEMO_SEED=1   same, via environment (works for Xcode schemes / iOS)
///  --demo-sync            (with demo data) start "Sync All" right away, to
///                         see the push-TAN / code / redirect 2FA sheets
///  --view alltag|sparplaene|belege|vermoegen|vermoegen-wertpapiere|vermoegen-ausschuettungen|vermoegen-sachwerte|geplant|neu  start in "Alltag & Konsum" / "Sparpläne & Investitionen" / "Belege & Postbox" / "Vermögen" / "Neue Umsätze"
///  --fresh-vault          (developer) empty personal vault in a temp folder,
///                         fixed key, no Keychain – to try onboarding/setup
///  --keep-fresh-vault     (developer) like --fresh-vault, but reopen the temp vault
///                         as it is instead of wiping it (e.g. a restored copy)
///  --developer            (developer) show developer tools in the UI, e.g.
///                         "Portal-Struktur prüfen"; also GIROCRAB_DEVELOPER=1
///  --try-add-bank <name>  (developer, with --fresh-vault) add a bank on start,
///                         e.g. 1822direkt, to see the setup form
///  --select <text>        (demo) preselect the account (or user group) whose name contains <text>, or `tag:<name>`
///  --pick <text|pending|split>  (demo) select the first booking whose merchant or counterparty contains <text>,
///                         or the first pending / split booking
///  --demo-inspector-edit (demo) open the right-hand inspector in its edit mode (#448)
///  --demo-sheet account-selection|transfer|moneymoney|moneymoney-db|moneymoney-db:categories|moneymoney-db:done|recurring|print|export|rules|palette|sidebar|
///               categorizer|payee-match|payee-close|payee-nomatch|error|rule-edit|rule-edit:<name>|icon-color|category|icon-color-category|
///               asset|asset-edit|asset-values|asset-quantities|mandate|collection|collection-files|mandate-select|
///               tags|tags-accounts|tag-filter|rule-tags|position-history|price-import|stored-prices|loaded-prices|split|sync-run|sync-run-done|
///               delete-bookings|duplicates
///                         (demo) open that sheet pre-filled with fictional data,
///                         for README / PR screenshots
///  --demo-settings general|appearance|banks|merchants|groups|documents|security|external|updates
///                         Bank-Dialoge: banks:edit, banks:add, banks:remove, banks:select
///                         (demo) open the Settings window on that tab (`groups` opens the
///                         group editor sheet instead), optionally with
///                         the first bank's edit sheet or the "add bank" sheet;
///                         --screenshot then captures the Settings window
///  --demo-filter income|expense
///                         (demo) start with the booking list filtered to
///                         income or expenses (PR screenshots, #53)
///  --dark                 (macOS) force the Dark Aqua appearance (README screenshots)
///  --light                (macOS, `swift run`) force the light Aqua appearance
///  --surface-style neutral|tinted
///                         colour style for this launch (`AppSurfaceStyle`) and the matching header band, also with --screenshot
///  --text-size standard|large|larger
///                         (macOS) text size for this launch, also with --screenshot
///                         (which otherwise always uses standard, #343)
///  --simulate-system-language <code>
///                         (developer) pretend the system language is <code> (e.g. en);
///                         the app's language choice is kept in the separate defaults
///                         domain de.girocrab.app.language-simulation (#93)
///  --show-tips           (developer) reset TipKit and show tips in the demo
///                         vault too (screenshots of contextual tips)
///  --redact[=labels]      (developer) draw the main window as the bug report
///                         screenshot does (#301): personal data covered, with
///                         `=labels` category and group names too
///  --scroll-end           scroll the largest scroll view to its end before capturing
///  --expand-rows          unfold the first two rows of compact position/activity lists
///  --screenshot-window rules|report  (macOS, with --screenshot) capture "Regeln" or "Problem melden"
///                         instead of the main window; open it with --demo-sheet rules|rule-edit|report
///  --window-height <pt>   (macOS, with --screenshot) window height, to see the end of long lists
///  --window-width <pt>    (macOS, with --screenshot) resize the main window first, to check narrow layouts
///  --depot-tab activities|distributions|plans (demo) open a securities depot on its activities, distributions or
///                         savings plans tab
///  --demo-new-user        (macOS, demo) starts like a new installation, in „Einfach“ (stored as usual)
///  --privacy[=all]        (developer) draw every window as in privacy mode: amounts
///                         hidden, with `=all` personal data too
///  --demo-menu <title>    (macOS, with --screenshot and GIROCRAB_SCREENSHOT_NATIVE=1)
///                         pop up that menu-bar menu over the window and capture it
///  --hide-demo-banner     (with demo data) hide the demo banner while the app runs interactively
///  GIROCRAB_HIDE_DEMO_BANNER=1  same, via environment
///  --screenshot <file>    (macOS) render the main window, save a PNG, quit.
///                         Implies --demo-seed so the picture is reproducible.
public struct LaunchOptions: Sendable {
    public var demoSeed: Bool
    public var screenshotPath: String?
    /// no demo banner: `--hide-demo-banner` (or the environment variable) and always with `--screenshot`
    public var hidesDemoBanner: Bool
    public var dark: Bool
    /// raw value of `AppTextSize`, see `--text-size`
    public var textSize: String?
    /// raw value of `AppSurfaceStyle`, see `--surface-style`
    public var surfaceStyle: String?
    public var demoSync: Bool
    /// "alle" (default), "alltag" or "sparplaene"
    public var initialView: String
    public var freshVault: Bool
    /// (developer) reopen the --fresh-vault file without wiping it first
    public var keepFreshVault: Bool
    /// (developer) show developer-only buttons
    public var developer: Bool
    /// (developer) `--eval-suggestions <file>`: after unlocking the own vault, write the
    /// accuracy report of the category suggestions (#664, counts only) to this file
    public var evalSuggestions: String?
    public var tryAddBank: String?
    /// (demo) preselect the account (or user group) whose name contains this text
    public var selectAccount: String?
    /// (demo) preselect the booking whose merchant/counterparty contains this text
    /// (in „Belege & Postbox“: the document whose title contains it; on the iPhone it also opens the booking sheet)
    public var pickBooking: String?
    /// (demo) `--depot-tab activities|plans`: tab of the securities depot view
    public var depotTab: String?
    /// (developer) `--screenshot-window`: the window to capture, see `WindowScreenshot.windowIDs`
    let screenshotWindow: String?
    /// (developer) `--window-height`: window height for a screenshot
    let windowHeight: Double?
    /// (developer) `--expand-rows`: the first two compact list rows start unfolded (screenshots)
    let expandRows: Bool
    /// (developer) `--scroll-end`: scroll the main content to its end before the screenshot
    let scrollEnd: Bool
    /// (developer) `--window-width`: content width of the main window for a screenshot
    public var windowWidth: Double?
    /// (demo) with `--pick`: open the list of that booking's merchant (#495)
    public var merchantList = false
    /// (demo) open the inspector in its edit mode (#448), for PR screenshots
    public var inspectorEdit = false
    /// (demo) `--demo-inspector-detail simple|advanced`: sets the inspector's level of detail (stored, the switch still works)
    var inspectorDetail: InspectorDetail?
    #if os(macOS)
    /// (demo) `--demo-view-mode simple|advanced`: starts in that view (stored, the switch still works), so that
    /// `scripts/ui-shots.py --arg` can record both
    var demoViewMode: ViewMode?
    /// (demo) `--demo-new-user`: starts like a new installation; from the second start on the stored view counts
    var demoNewUser = false
    #endif
    /// (demo) "transfer", "moneymoney", "moneymoney-db" or "print": open that sheet with fictional data
    /// ("transfer-confirm": its review step, "transfer-girocode": its GiroCode step,
    /// "transfer-clipboard": the empty form with the clipboard banner, "transfer-recipients":
    /// "Empfänger verwalten" over the form, "transfer-suggestions": the known recipients under the name)
    /// `--demo-logos <duckduckgo|google>`: the demo vault loads logos from that provider (screenshots of logos;
    /// off by default, as in every vault).
    public var demoLogos: String?
    public var demoSheet: String?
    /// `demoSheet` without the `report:` prefix (#384): `--demo-sheet report:transfer`
    /// opens the same sheet as `--demo-sheet transfer`, with the bug report over it.
    public var demoSheetName: String? { demoSheet.map(Self.droppingReportPrefix) }
    /// `--demo-sheet report[:<sheet>]`: open the bug report over the view or sheet.
    public var demoSheetOpensReport: Bool { demoSheet == "report" || demoSheet?.hasPrefix(Self.reportPrefix) == true }

    #if os(macOS) // iPhone, iPad: `--demo-sheet customize` (`AppModel.openViewCustomize`)
    /// `--demo-sheet customize:<sidebar|toolbar|header|list|inspector>`: „Ansicht anpassen“ at that tab.
    var demoCustomizeTab: ViewTab? {
        demoSheet.flatMap { $0.hasPrefix("customize:") ? ViewTab(rawValue: String($0.dropFirst(10))) : nil }
    }
    #endif

    static let reportPrefix = "report:"

    /// `sheet` without a leading `report:` (any case).
    static func droppingReportPrefix(_ sheet: String) -> String {
        sheet.lowercased().hasPrefix(reportPrefix) ? String(sheet.dropFirst(reportPrefix.count)) : sheet
    }
    /// (demo) "income" or "expense": start with that booking list filter
    public var demoFilter: String?
    /// (demo) `--demo-groups` shows the groups above the booking list, `--demo-groups 0,2` opens the first one and in it the third
    public var demoGroups: [Int]?
    /// (demo) Settings tab to open on start, e.g. "banks" or "banks:edit"
    public var demoSettings: String?
    /// (demo) title of the menu-bar menu to show in the screenshot
    public var demoMenu: String?
    /// (developer) pretended system language, see `LanguagePreference.current`
    public var simulateSystemLanguage: String?
    /// (developer) reset TipKit and show tips in the demo vault too
    public var showTips: Bool
    /// (developer) `--redact` / `--privacy`: drawn as in the bug report
    /// screenshot or in privacy mode
    public var redaction: ReportRedaction

    public init(arguments: [String] = CommandLine.arguments, environment: [String: String] = ProcessInfo.processInfo.environment) {
        var demo = arguments.contains("--demo-seed")
        if let env = environment["GIROCRAB_DEMO_SEED"], ["1", "true", "yes"].contains(env.lowercased()) {
            demo = true
        }
        var shot: String?
        if let i = arguments.firstIndex(of: "--screenshot"), i + 1 < arguments.count {
            shot = arguments[i + 1]
        }
        if let i = arguments.firstIndex(of: "--select"), i + 1 < arguments.count {
            selectAccount = arguments[i + 1].lowercased()
        } else {
            selectAccount = nil
        }
        if let i = arguments.firstIndex(of: "--pick"), i + 1 < arguments.count {
            pickBooking = arguments[i + 1].lowercased()
        } else {
            pickBooking = nil
        }
        merchantList = arguments.contains("--merchant-list")
        evalSuggestions = arguments.firstIndex(of: "--eval-suggestions").flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1] : nil }
        inspectorEdit = arguments.contains("--demo-inspector-edit")
        inspectorDetail = arguments.firstIndex(of: "--demo-inspector-detail")
            .flatMap { $0 + 1 < arguments.count ? InspectorDetail(rawValue: arguments[$0 + 1]) : nil }
        #if os(macOS)
        demoNewUser = arguments.contains("--demo-new-user")
        demoViewMode = arguments.firstIndex(of: "--demo-view-mode")
            .flatMap { $0 + 1 < arguments.count ? ViewMode(rawValue: arguments[$0 + 1]) : nil }
        #endif
        if let i = arguments.firstIndex(of: "--demo-logos"), i + 1 < arguments.count,
           ["duckduckgo", "google"].contains(arguments[i + 1].lowercased()) {
            demoLogos = arguments[i + 1].lowercased()
        } else {
            demoLogos = nil
        }
        if let i = arguments.firstIndex(of: "--demo-sheet"), i + 1 < arguments.count {
            demoSheet = arguments[i + 1].lowercased()
        } else {
            demoSheet = nil
        }
        if let i = arguments.firstIndex(of: "--demo-filter"), i + 1 < arguments.count {
            demoFilter = arguments[i + 1].lowercased()
        } else {
            demoFilter = nil
        }
        demoGroups = arguments.firstIndex(of: "--demo-groups").map {
            $0 + 1 < arguments.count ? arguments[$0 + 1].split(separator: ",").compactMap { Int($0) } : []
        }
        if let i = arguments.firstIndex(of: "--demo-settings"), i + 1 < arguments.count {
            demoSettings = arguments[i + 1].lowercased()
        } else {
            demoSettings = nil
        }
        if let i = arguments.firstIndex(of: "--demo-menu"), i + 1 < arguments.count {
            demoMenu = arguments[i + 1]
        } else {
            demoMenu = nil
        }
        let sync = arguments.contains("--demo-sync")
        keepFreshVault = arguments.contains("--keep-fresh-vault")
        freshVault = arguments.contains("--fresh-vault") || keepFreshVault
        developer = arguments.contains("--developer") || environment["GIROCRAB_DEVELOPER"] == "1"
        var redaction: ReportRedaction = arguments.contains("--redact=labels") ? [.personal, .labels] : arguments.contains("--redact") ? .personal : []
        if arguments.contains("--privacy=all") { redaction.formUnion(PrivacyMode.Scope.personal.redaction) }
        if arguments.contains("--privacy") { redaction.formUnion(PrivacyMode.Scope.amounts.redaction) }
        self.redaction = redaction
        if let i = arguments.firstIndex(of: "--try-add-bank"), i + 1 < arguments.count {
            tryAddBank = arguments[i + 1].lowercased()
        } else {
            tryAddBank = nil
        }
        if (shot != nil || sync || demoSheet != nil || demoSettings != nil) && !freshVault { demo = true }
        self.demoSync = sync
        expandRows = arguments.contains("--expand-rows")
        scrollEnd = arguments.contains("--scroll-end")
        screenshotWindow = arguments.firstIndex(of: "--screenshot-window").flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1].lowercased() : nil }
        windowHeight = arguments.firstIndex(of: "--window-height").flatMap { $0 + 1 < arguments.count ? Double(arguments[$0 + 1]) : nil }
        windowWidth = arguments.firstIndex(of: "--window-width").flatMap { $0 + 1 < arguments.count ? Double(arguments[$0 + 1]) : nil }
        depotTab = arguments.firstIndex(of: "--depot-tab").flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1].lowercased() : nil }
        if let i = arguments.firstIndex(of: "--view"), i + 1 < arguments.count {
            initialView = arguments[i + 1].lowercased()
        } else {
            initialView = "alle"
        }
        self.demoSeed = demo
        self.screenshotPath = shot
        hidesDemoBanner = shot != nil || arguments.contains("--hide-demo-banner") || environment["GIROCRAB_HIDE_DEMO_BANNER"] == "1"
        self.dark = arguments.contains("--dark")
        if let i = arguments.firstIndex(of: "--text-size"), i + 1 < arguments.count {
            textSize = arguments[i + 1].lowercased()
        } else {
            textSize = nil
        }
        surfaceStyle = arguments.firstIndex(of: "--surface-style").flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1].lowercased() : nil }
        if let i = arguments.firstIndex(of: "--simulate-system-language"), i + 1 < arguments.count {
            simulateSystemLanguage = arguments[i + 1]
        } else {
            simulateSystemLanguage = nil
        }
        self.showTips = arguments.contains("--show-tips")
    }

    public static let current = LaunchOptions()
}
