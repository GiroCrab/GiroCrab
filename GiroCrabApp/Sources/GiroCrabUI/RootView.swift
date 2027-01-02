import SwiftUI
import QuickLook
import GiroCrabCore
#if os(macOS)
import AppKit
#endif

/// The app's scenes, shared by the macOS executable and the Xcode
/// multiplatform target.
public struct GiroCrabScenes: Scene {
    @State private var model: AppModel
    @AppStorage(AppAppearance.defaultsKey) private var appearance: AppAppearance = .system
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    @AppStorage(AppTextSize.defaultsKey) private var textSize: AppTextSize = .standard
    #endif

    public init(options: LaunchOptions = .current) {
        _model = State(initialValue: Self.prepare(options: options))
    }

    /// Creates the app's one model. Call it from the `App`'s `init`, not from its
    /// `body`: SwiftUI re-creates this struct on every evaluation of the app body,
    /// and a model built there (a) is built again each time – `AppModel.init`
    /// opens the vault and loads everything on the main thread – and (b) makes
    /// every property the init reads a dependency of the app body, so the
    /// model's own async loads re-evaluate the body and build the next model.
    /// A trace showed 10–13 such throw-away models per second.
    @discardableResult
    public static func prepare(options: LaunchOptions = .current) -> AppModel {
        if let model = sharedModel { return model }
        let model = AppModel(options: options)
        sharedModel = model
        GiroCrabTips.configure(options)
        #if os(macOS)
        MacAutoLock.install(for: model)
        MenuAppearanceFollowsWindow.install()
        MenuBarTracking.install()
        #endif
        return model
    }

    /// The one model of the app process; see `prepare`.
    @MainActor private static var sharedModel: AppModel?

    public var body: some Scene {
        WindowGroup("GiroCrab", id: "main") {
            // `GiroCrabRootView` sets the preferred colour scheme itself (dark on the
            // brand start/lock screen, otherwise the chosen appearance).
            GiroCrabRootView()
                .environment(model)
                .modifier(AutoLockOnBackground(model: model))
                .privacyModeEnvironment()
                .listSettingsEnvironment()
                // `girocrab://transfer?…` from another app or a web page (PaymentLink); the
                // open main window takes it instead of a new one being made for it.
                .onOpenURL { model.openLink($0) }
                .handlesExternalEvents(preferring: [PaymentLink.scheme], allowing: ["*"])
                // inside `appTextSize`: the height rule reads the text scale
                .modifier(ChartHeightFromWindow())
                #if os(macOS)
                .appTextSize(textSize.effective)
                .modifier(MenuBarBridge(model: model))
                // Keep the minimum independent of the split columns' ideal heights.
                .frame(minHeight: 480, maxHeight: .infinity)
                #endif
        }
        .handlesExternalEvents(matching: [PaymentLink.scheme])
        #if os(iOS)
        .commands { AppMenuCommands(model: model) }
        #endif
        #if os(macOS)
        // Fits a 13" MacBook Air (1470 × 956 pt) with room for the Dock.
        .defaultSize(width: 1280, height: 820)
        .windowToolbarStyle(.unifiedCompact(showsTitle: false))
        .windowResizability(.contentMinSize)
        .commands {
            FileCommands(model: model)
            BookingCommands(model: model)
            AppCommands(model: model, openWindow: openWindow)
            SidebarCommands()
            MainToolbarCommands(model: model)
            ViewCommands(model: model)
        }
        #endif

        #if os(macOS)
        Window("Regeln", id: RuleEditorWindow.id) {
            RuleEditorWindow()
                .environment(model)
                .appTextSize(textSize.effective)
                .preferredColorScheme(appearance.colorScheme)
        }
        .defaultSize(width: 920, height: 660)
        .windowResizability(.contentMinSize)
        .commandsRemoved()

        Window("Ansicht anpassen", id: ViewCustomizeWindow.id) {
            ViewCustomizeWindow()
                .environment(model)
                .appTextSize(textSize.effective)
                .preferredColorScheme(appearance.colorScheme)
        }
        .windowResizability(.contentSize)
        .restorationBehavior(.disabled)
        .commandsRemoved()

        Window("Mitteilungen", id: "announcements") {
            AnnouncementsListView()
                .appTextSize(textSize.effective)
                .preferredColorScheme(appearance.colorScheme)
        }
        .defaultSize(width: 460, height: 360)
        Window("Abruf-Protokoll", id: "sync-log") {
            SyncLogView()
                .toastOverlay()
                .environment(model)
                .privacyModeEnvironment()
                .appTextSize(textSize.effective)
                .preferredColorScheme(appearance.colorScheme)
        }
        .defaultSize(width: 900, height: 520)

        Window("Problem melden", id: "bug-report") {
            BugReportView()
                .environment(model)
                .preferredColorScheme(appearance.colorScheme)
        }
        .defaultSize(width: 760, height: 860)

        Window("GiroCrab-Hilfe", id: "help") {
            NavigationStack { HelpView() }
                .appTextSize(textSize.effective)
                .preferredColorScheme(appearance.colorScheme)
        }
        .defaultSize(width: 640, height: 720)
        Settings {
            // HIG: the Settings window fits each tab (SettingsView sizes them).
            // `reportCapturable`: "Problem melden" draws the Settings window
            // (a window of its own, like a sheet) over the main window, so its
            // views get the same redaction and mark personal data.
            SettingsView()
                // Notices raised here appear here, not behind it in the main window (#1145).
                .toastOverlay()
                .environment(model)
                .privacyModeEnvironment()
                .appTextSize(textSize.effective)
                .preferredColorScheme(appearance.colorScheme)
                .reportCapturable()
        }
        #endif
    }
}

public struct GiroCrabRootView: View {
    @Environment(AppModel.self) private var model
    /// Language question at start-up (#93, macOS only; iOS has a per-app
    /// language setting of its own). Skipped for developer/screenshot launches.
    @State private var languageQuestion: LanguageQuestion = {
        #if os(macOS)
        let o = LaunchOptions.current
        let developerLaunch = o.demoSeed || o.freshVault || o.screenshotPath != nil
        guard LanguagePreference.isAvailable, !developerLaunch || o.simulateSystemLanguage != nil else { return .none }
        return LanguagePreference.current.startupQuestion()
        #else
        return .none
        #endif
    }()
    @Environment(\.scenePhase) private var scenePhase
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif
    /// iOS cold start: keep the animated crab visible for ~1 s, even when the vault
    /// is ready earlier. Only the view is held back; `bootstrap()` runs immediately.
    #if os(iOS)
    @State private var splashHold = true
    #else
    @State private var splashHold = false
    /// `--demo-sheet report`: the report window was opened (see `MainSplitView`).
    @State private var demoReportShown = false
    #endif

    @AppStorage(AppAppearance.defaultsKey) private var appearance: AppAppearance = .system
    @AppStorage(AppSurfaceStyle.defaultsKey) private var surfaceStyle: AppSurfaceStyle = .tinted
    @AppStorage(HeaderBandEmphasis.defaultsKey) private var headerStyle: HeaderBandEmphasis = .defaultValue
    @AppStorage(ViewLayout.reduceTransparencyKey) private var reduceTransparency = false

    public init() {}

    private var splash: some View { SplashView() }

    /// Colour scheme of the window. The brand start and lock screen (iOS, #505)
    /// are always dark, so the status bar (time, battery) stays white on the
    /// dark backdrop even when the device or the app runs in light mode. Set
    /// here in one place: a second `.preferredColorScheme` further out would
    /// override one on the screens themselves.
    static func preferredScheme(brand: Bool, splashHold: Bool, vaultOpen: Bool, appearance: ColorScheme?) -> ColorScheme? {
        brand && (splashHold || !vaultOpen) ? .dark : appearance
    }

    public var body: some View {
        Group {
            if splashHold && model.vaultState != .starting {
                splash.transition(.opacity)
            } else {
            switch model.vaultState {
            case .starting where languageQuestion == .chooseLanguage:
                LanguagePromptView { languageQuestion = .none }
            case .starting:
                // Same background + centred logo as the system launch screen (LaunchInfo.plist),
                // so there is no visual jump between the two.
                splash
                    .onAppear { model.bootstrap() }
            case .open:
                MainSplitView()
                    // the only window the bug report may capture; inside the
                    // redaction environment, so it can report what was built
                    .background(ReportWindowTracker(role: .main))
                    .transformEnvironment(\.reportRedaction) { $0.formUnion(model.reportRedaction.union(LaunchOptions.current.redaction)) }
                    .modifier(TagSumsLoader())
                    .onAppear { StartupClock.mark("MainSplitView appear") }
                    #if os(macOS)
                    .onChange(of: model.ruleEditorRequest, initial: true) {
                        guard model.showRuleEditor else { return }
                        openWindow(id: RuleEditorWindow.id)
                    }
                    // screenshots: `--demo-sheet customize:<tab>`
                    .task(id: model.options.demoSheet) {
                        guard let tab = model.options.demoCustomizeTab else { return }
                        model.viewTab = tab
                        openWindow(id: ViewCustomizeWindow.id)
                    }
                    // screenshots: --demo-sheet report[:<sheet>] captures the open
                    // view or demo sheet, as "Problem melden" would; once, also
                    // after a lock/unlock brings this view back
                    .task(id: model.options.demoSheet) {
                        guard model.options.demoSheetOpensReport, !demoReportShown else { return }
                        demoReportShown = true
                        try? await Task.sleep(for: .milliseconds(2400))
                        openWindow(id: "bug-report")
                    }
                    #endif
                    #if os(iOS)
                    .onDisappear {
                        // #384: a pick with no scene left to pick in ends (iPad:
                        // scenes closed). Checked after this update, once the
                        // closed scene's views are gone.
                        Task { @MainActor in
                            if model.reportPick != nil, !BugReport.hasMainWindow { model.reportPick = nil }
                        }
                    }
                    #endif
                    // Asked only once the vault is open, so it never competes with Touch ID.
                    .modifier(SystemLanguageChangedAlert(newLanguage: Binding(
                        get: { if case .systemChanged(let to) = languageQuestion { to } else { nil } },
                        set: { if $0 == nil { languageQuestion = .none } }
                    )))
            case .locked, .unlocking:
                LockView()
            case .failed(let message):
                LockView(error: message)
            }
            }
        }
        .preferredColorScheme(Self.preferredScheme(
            brand: BrandBackdrop.isPlatformDefault, splashHold: splashHold,
            vaultOpen: model.vaultState == .open, appearance: appearance.colorScheme
        ))
        .environment(\.surfaceStyle, surfaceStyle.effective)
        // `--surface-style` also decides the band, over a saved choice
        .environment(\.surfaceScheme, HeaderBandScheme(surfaceStyle: surfaceStyle.effective))
        .environment(\.headerStyle, LaunchOptions.current.surfaceStyle == nil
                     ? headerStyle : HeaderBandEmphasis(surfaceStyle: surfaceStyle.effective))
        .environment(\.appReduceTransparency, reduceTransparency)
        .animation(.easeOut(duration: 0.35), value: splashHold)
        .task {
            guard splashHold else { return }
            try? await Task.sleep(for: .seconds(1.0))
            splashHold = false
        }
        .onChange(of: scenePhase) { _, phase in CloudSyncManager.shared.sceneChanged(phase) }
        .onChange(of: CloudSyncManager.shared.clockNote) { old, note in
            if old == nil, let note { model.showToast(note, notice: true) }
        }
    }
}

/// Locks the personal vault again after the app has been in the background
/// for a while, so the Face ID / passcode prompt returns on the next start.
struct AutoLockOnBackground: ViewModifier {
    let model: AppModel
    @Environment(\.scenePhase) private var phase
    @State private var backgroundedAt: Date?
    static let timeout: TimeInterval = 60

    /// Someone comes back to the app. They are about to unlock again, so the file is not made
    /// smaller now (#4113): on iPhone and iPad only locking by hand does that.
    static func cameBack(to model: AppModel, backgroundedAt: Date?, now: Date = Date()) {
        if let backgroundedAt, now.timeIntervalSince(backgroundedAt) >= timeout { model.lock() }
    }

    func body(content: Content) -> some View {
        #if os(iOS)
        content.onChange(of: phase) { _, new in
            switch new {
            case .background:
                backgroundedAt = Date()
            case .active:
                Self.cameBack(to: model, backgroundedAt: backgroundedAt)
                backgroundedAt = nil
            default: break
            }
        }
        #else
        content
        #endif
    }
}

/// Start screen: the system launch screen (LaunchInfo.plist) continued, so there is no jump.
struct SplashView: View {
    /// Dark brand backdrop with the large crab (iOS, #505) instead of the canvas.
    var brand = BrandBackdrop.isPlatformDefault

    var body: some View {
        ZStack {
            if brand {
                BrandBackdrop.color.ignoresSafeArea()
                BrandCrabLogo()
                ProgressView().tint(.white).offset(y: BrandBackdrop.logoSize * 0.5 + 44)
            } else {
                MacLaunchBackground()
                VStack(spacing: 20) {
                    MacHeroIcon(phase: .idle)
                    ProgressView()
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .environment(\.colorScheme, brand ? .dark : scheme)
    }

    @Environment(\.colorScheme) private var scheme
}

struct LockView: View {
    @State private var showKeySheet = false
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme
    var error: String?
    /// Dark brand backdrop, large crab and one unlock control (iOS, #505).
    var brand = BrandBackdrop.isPlatformDefault
    /// The unlock has been waiting for a while: most likely a Touch ID or
    /// Keychain prompt the user hasn't noticed (behind the window, other screen).
    @State private var waitingLong = false
    /// The automatic unlock waits until Touch ID / Face ID is usable again (#3729).
    @State private var biometryLockedOut = false

    private var lockoutHint: LocalizedStringKey {
        let name = VaultKeyManager.shared.biometryName
        #if os(iOS)
        return "\(name) ist gerade gesperrt, zum Beispiel nach einem Neustart. Geben Sie einmal Ihren Gerätecode ein, dann ist die Funktion wieder verfügbar."
        #else
        return "\(name) ist gerade gesperrt, zum Beispiel nach einem Neustart. Geben Sie einmal Ihr Mac-Passwort ein, dann ist die Funktion wieder verfügbar."
        #endif
    }

    /// Below the unlock button, which keeps working (it asks for the password meanwhile).
    @ViewBuilder private var lockoutNote: some View {
        if biometryLockedOut && model.vaultState == .locked {
            Text(lockoutHint)
                .appFont(.callout)
                .foregroundStyle(brand ? Color.white.opacity(0.7) : Theme.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 460)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var waitingHint: LocalizedStringKey {
        #if os(iOS)
        "Bitte bestätigen Sie die Abfrage auf Ihrem Gerät (Face ID oder Code)."
        #else
        "Bitte bestätigen Sie die Abfrage von macOS (Touch ID oder Schlüsselbund). Sie kann hinter diesem Fenster oder auf einem anderen Bildschirm liegen."
        #endif
    }

    private var crabPhase: AnimatedCrabLogoView.Phase {
        if model.unlockCelebrating { return .unlocked }
        if error != nil { return .failed }
        if case .unlocking = model.vaultState { return .unlocking }
        return .idle
    }

    /// One control for both states (#505): the unlock button turns into the
    /// waiting status instead of a greyed-out button with a second line below.
    private var brandUnlockControl: some View {
        let waiting = model.vaultState == .unlocking
        let name = VaultKeyManager.shared.biometryName
        let title: LocalizedStringKey = waiting ? "Warten auf \(name) …" : "Mit \(name) entsperren"
        return Button {
            model.unlock()
        } label: {
            HStack(spacing: 10) {
                if waiting {
                    ProgressView().controlSize(.small).tint(.white)
                } else {
                    Image(systemName: VaultKeyManager.shared.biometrySymbol)
                }
                Text(title)
            }
            .appFont(.headline)
            .foregroundStyle(Color.white.opacity(waiting ? 0.8 : 1))
            .padding(.horizontal, 20)
            .frame(maxWidth: 340, minHeight: 54)
            .background {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(waiting ? AnyShapeStyle(Color.white.opacity(0.1)) : AnyShapeStyle(Theme.accent))
            }
            .overlay {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .strokeBorder(Color.white.opacity(waiting ? 0.22 : 0))
            }
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(.plain)
        .disabled(waiting)
        .animation(Motion.animation(.easeInOut(duration: 0.2)), value: waiting)
    }

    private var brandBody: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 0)
            BrandCrabLogo(phase: crabPhase)
            Text("GiroCrab ist gesperrt")
                .appFont(.title, weight: .bold)
                .foregroundStyle(.white)
                .multilineTextAlignment(.center)
            Text("Ihre Buchungen liegen in einem verschlüsselten Tresor.\nDer Schlüssel verlässt nie den Schlüsselbund dieses Geräts.")
                .multilineTextAlignment(.center)
                .foregroundStyle(Color.white.opacity(0.7))
                .padding(.top, 10)
            Spacer(minLength: 24)
            VStack(spacing: 14) {
                if let error {
                    Text(error).appFont(.callout).foregroundStyle(Theme.charge).multilineTextAlignment(.center)
                        .textSelection(.enabled)
                    if model.isMissingKeyRecoveryAllowed {
                        Button("Schlüssel einfügen …", systemImage: "square.and.pencil") { showKeySheet = true }
                            .buttonStyle(.bordered)
                            .tint(.white)
                    }
                }
                if waitingLong && model.vaultState == .unlocking {
                    Label(waitingHint, systemImage: "exclamationmark.bubble")
                        .appFont(.callout)
                        .foregroundStyle(Theme.warning)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 460)
                }
                brandUnlockControl
                lockoutNote
                if model.lockPreview && !AppModel.vaultMayHoldRealData && model.vaultState != .unlocking {
                    Button("Zurück zur Demo") { model.endLockPreview() }
                        .buttonStyle(.borderless)
                        .tint(.white)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 28)
        .padding(.vertical, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(BrandBackdrop.color.ignoresSafeArea())
    }

    var body: some View {
        Group {
            if brand { brandBody } else { standardBody }
        }
        // Theme colours on the dark backdrop resolve to their dark variants.
        .environment(\.colorScheme, brand ? .dark : scheme)
        .capturableSheet(isPresented: $showKeySheet) {
            KeyPasteSheet().environment(model)
        }
        .task {
            guard model.vaultState == .locked && error == nil && !model.demoDismissedLock else { return }
            await AutoUnlock.system.run(
                stillLocked: { model.vaultState == .locked && !model.demoDismissedLock },
                onWaiting: { biometryLockedOut = $0 },
                unlock: { model.unlock() }
            )
        }
        .task(id: model.vaultState == .unlocking) {
            waitingLong = false
            guard model.vaultState == .unlocking else { return }
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled && model.vaultState == .unlocking { waitingLong = true }
        }
    }

    private var standardBody: some View {
        VStack(spacing: 16) {
            MacHeroIcon(phase: crabPhase)
                .padding(.bottom, -22)
            Text("GiroCrab ist gesperrt")
                .textSelection(.enabled)
                .appFont(.title, weight: .bold)
            Text("Ihre Buchungen liegen in einem verschlüsselten Tresor.\nDer Schlüssel verlässt nie den Schlüsselbund dieses Geräts.")
                .textSelection(.enabled)
                .appFont(.body)
                .multilineTextAlignment(.center)
                .foregroundStyle(Theme.secondary)
                .padding(.bottom, 6)
            Button {
                model.unlock()
            } label: {
                Label("Mit \(VaultKeyManager.shared.biometryName) entsperren", systemImage: VaultKeyManager.shared.biometrySymbol)
                    .padding(.horizontal, 8)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            .disabled(model.vaultState == .unlocking)
            lockoutNote
            if model.vaultState == .unlocking {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    #if os(iOS)
                    Text("Warten auf \(VaultKeyManager.shared.biometryName) …").foregroundStyle(Theme.secondary)
                    #else
                    Text("Warte auf macOS …").foregroundStyle(Theme.secondary)
                    #endif
                }
                if waitingLong {
                    Label(waitingHint, systemImage: "exclamationmark.bubble")
                        .appFont(.callout)
                        .foregroundStyle(Theme.warning)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 460)
                }
            }
            if let error {
                Text(error).appFont(.callout).foregroundStyle(Theme.negative).multilineTextAlignment(.center)
                    .textSelection(.enabled)
                if model.isMissingKeyRecoveryAllowed {
                    Button("Schlüssel einfügen …", systemImage: "square.and.pencil") { showKeySheet = true }
                        .buttonStyle(.bordered)
                }
            }
            if model.lockPreview && !AppModel.vaultMayHoldRealData && model.vaultState != .unlocking {
                Button("Zurück zur Demo") { model.endLockPreview() }
                    .buttonStyle(.borderless)
            }
        }
        .padding(40)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(MacLaunchBackground())
    }
}

struct MainSplitView: View {
    @Environment(AppModel.self) private var model
    @State private var cancelNoticeShown = false
    @Environment(\.reportRedaction) private var redaction
    @Environment(\.surfaceStyle) private var surfaceStyle
    @AppStorage(EnableBankingKeySync.noticeSuppressedKey) private var enableBankingNoticeSuppressed = false
    @Environment(\.textScale) private var textScale
    @AppStorage(ViewLayout.inspectorKey) private var showInspector = true
    #if os(macOS)
    @State private var columns: NavigationSplitViewVisibility = .all
    /// Per window: two main windows can have different sidebar states.
    @State private var toolbarGeometry = MacToolbarGeometry()
    @State private var inspectorWidth: CGFloat = InspectorWidth.standard
    @State private var inspectorDragStart: CGFloat?
    /// Booking column while the inspector splitter is dragged: it keeps its width (cut off at the
    /// edge) and lays out once on release; laying it out at every mouse step took ~190 ms (#2914).
    @State private var bookingHold = SplitDragGate()
    /// Its width as a reference: it changes with every window resize, which must not run `body`.
    @State private var bookingWidth = ColumnWidth()
    @State private var splitterHovered = false
    @State private var splitterCursorPushed = false
    @Environment(\.openSettings) private var openSettings
    #else
    @State private var returnsToAccounts = false
    @State private var showsAccounts = LaunchOptions.current.demoSheetName.map {
        $0 == "sidebar" || $0.hasPrefix("icon-color")
    } ?? false
    @State private var lastDestination: [MobileArea: SidebarItem] = [:]
    /// iPad landscape: the sidebar can be hidden with the system toggle; visible by default. The choice
    /// survives a rotation and a resize within the session.
    @State private var columns: NavigationSplitViewVisibility = .all
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @State private var span = WindowSpan()
    #endif

    #if os(macOS)
    private final class ColumnWidth { var value: CGFloat = 0 }
    #endif

    private var sidebarMinimumWidth: CGFloat { 240 * textScale }

    private var sidebar: some View {
        SidebarView()
            .frame(minHeight: 0, maxHeight: .infinity)
            #if os(macOS)
            .toolbar(removing: .sidebarToggle)
            #endif
            // wider with larger text (#343): balances must not be cut off
            .macColumnWidth(min: sidebarMinimumWidth, ideal: 280 * textScale, max: 480 * textScale)
    }

    private var bookingColumn: some View {
        Group {
            switch model.mainColumn {
            case .documents: DocumentsView()
            case .planned: PlannedPaymentsView()
            case .directDebits: DirectDebitsView()
            case .subscriptions: SubscriptionsView()
            case .wealth: WealthView()
            case .bookings: AccountColumn()
            }
        }
        #if os(iOS)
        // the booking list and the asset account bring their own ⋯ menu (`MainToolbar`)
        .modifier(ColumnAppMenu(column: model.mainColumn))
        #else
        // Keep the window's title for the Window menu and accessibility.
        .modifier(WindowTitle())
        #endif
        .frame(minHeight: 0, maxHeight: .infinity)
    }

    #if os(macOS)
    /// macOS: the right pane sits next to the booking column in the `detail`
    /// column instead of the system `.inspector`. On macOS 27 the inspector
    /// renders its content a few points below where it hit-tests, so clicks in
    /// it land one row off (#492); a plain view does not have that offset.
    private var splitView: some View {
        NavigationSplitView(columnVisibility: $columns) {
            sidebar
        } detail: {
            HStack(spacing: 0) {
                bookingColumn
                    .heldAtWidth(bookingHold.frozenWidth) { bookingWidth.value = $0 }
                    .environment(\.inspectorReplacesRowDetails, model.inspectorReplacesRowDetails(shown: showInspector))
                // Belege & Postbox has its own preview and Vermögen no booking list (#1808): the booking
                // inspector has nothing to show there.
                if showInspector, model.showsBookingInspector {
                    inspectorSplitter
                        .zIndex(1) // the grab zone overlaps the inspector's edge
                    InspectorView()
                        .frame(width: inspectorWidth * textScale)
                        .frame(minHeight: 0, maxHeight: .infinity)
                }
            }
            .frame(minHeight: 0, maxHeight: .infinity)
            // while the sidebar divider is dragged the columns keep their width until release (#2914)
            .freezesWidthWhileDraggingDivider()
            // min widths: 240 (sidebar) + 560 + 280 (inspector) keep the minimum window size.
            // Must not depend on `inspectorWidth`: the split view re-lays out whenever these
            // change, which made the column jump while the splitter was dragged (#828).
            .macColumnWidth(min: showInspector && model.showsBookingInspector ? 560 + InspectorWidth.minimum * textScale : 560,
                            ideal: showInspector && model.showsBookingInspector ? 700 + InspectorWidth.standard * textScale : 700)
        }
        .navigationSplitViewStyle(.balanced)
        .modifier(BookingListCommands())
        .containerBackground(Theme.surfaces(surfaceStyle).row.color, for: .window)
        .background(Theme.row)
        .toolbarBackground(Theme.surfaces(surfaceStyle).row.color, for: .windowToolbar)
        .toolbarBackgroundVisibility(.visible, for: .windowToolbar)
        .toolbar(removing: .sidebarToggle)
        .toolbar {
            ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: max(38, 38 * textScale)).accessibilityHidden(true) }
        }
        .background {
            MacTitlebarAccessory(showsToolbar: ToolbarLayoutStore.shared.layout.toolbarShown,
                                 height: max(38, 38 * textScale), geometry: toolbarGeometry) {
                MacWindowToolbar(columns: $columns, geometry: toolbarGeometry)
            }
            .frame(width: 0, height: 0)
            .accessibilityHidden(true)
        }
        .sidebarDividerToTop(minimumSidebarWidth: sidebarMinimumWidth, geometry: toolbarGeometry)
    }

    /// Draggable grip between the booking column and the inspector; the system
    /// `.inspector` provided one, so the replacement HStack re-implements it.
    /// It takes 1 pt in the layout (the hairline); the 10 pt grab zone lies over it (INS-12).
    private var inspectorSplitter: some View {
        Theme.systemSeparator.frame(width: 1).frame(maxHeight: .infinity)
            .overlay { inspectorSplitterGrip }
    }

    private var inspectorSplitterGrip: some View {
        Color.clear
            .frame(width: 10)
            .contentShape(Rectangle())
            .onHover { inside in
                splitterHovered = inside
                updateSplitterCursor()
            }
            .onDisappear {
                splitterHovered = false
                inspectorDragStart = nil
                bookingHold.release()
                updateSplitterCursor()
            }
            .gesture(
                // The splitter moves with the column while it is dragged, so its own (local)
                // coordinates would shift under the pointer and feed back into the width (#828).
                // Window coordinates stay put.
                DragGesture(minimumDistance: 0, coordinateSpace: .global)
                    .onChanged { value in
                        if inspectorDragStart == nil {
                            inspectorDragStart = inspectorWidth
                            bookingHold.hold(liveWidth: bookingWidth.value)
                        }
                        inspectorWidth = InspectorWidth.dragged(from: inspectorDragStart ?? inspectorWidth,
                                                                translation: value.translation.width,
                                                                textScale: textScale)
                        updateSplitterCursor()
                    }
                    .onEnded { _ in
                        bookingHold.release()
                        inspectorDragStart = nil
                        updateSplitterCursor()
                    }
            )
    }

    /// Resize cursor while hovering or dragging; push and pop stay paired so it cannot stick.
    private func updateSplitterCursor() {
        let wanted = splitterHovered || inspectorDragStart != nil
        if wanted, !splitterCursorPushed {
            NSCursor.resizeLeftRight.push()
            splitterCursorPushed = true
        } else if !wanted, splitterCursorPushed {
            NSCursor.pop()
            splitterCursorPushed = false
        }
    }
    #else
    @Environment(\.reportRedaction) private var reportRedaction

    /// The booking column is wide enough for ‹ › in its toolbar (iPad).
    @State private var navigationFits = false

    /// The detail column is on screen (iPad, wide window): it follows `columnHasContent` with a short delay on closing.
    @State private var detailColumnOpen = false

    /// An iPhone inspector title reflects the current detail type. Booking titles use
    /// the merchant or the same booking text as the list row.
    private var bookingSheetTitle: String {
        if model.mainColumn == .planned {
            return model.plannedPayments.first { $0.id == model.selectedPlannedID }?.kindText ?? String(localized: "Geplant")
        }
        if model.mainColumn == .directDebits { return String(localized: "Mandat") }
        if model.mainColumn == .subscriptions { return String(localized: "Vertrag") }
        guard let b = model.selectedBooking else { return String(localized: "Buchung") }
        let name = b.merchant.name.isEmpty ? b.bookingText : b.merchant.name
        return name.isEmpty ? String(localized: "Buchung") : name
    }

    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// Use the shape of the window, including when it occupies only part of the display.
    /// A compact landscape window still needs the main view to fit next to its sidebar.
    private var usesSplitSidebar: Bool { isPad && span.full > span.height && span.full >= 700 }

    /// The sidebar column is on screen (split layout, not hidden by the user).
    private var sidebarColumnShown: Bool { usesSplitSidebar && columns != .detailOnly }

    private var splitView: some View {
        HStack(spacing: 0) {
            if usesSplitSidebar {
                NavigationSplitView(columnVisibility: $columns) {
                    sidebar
                        .navigationSplitViewColumnWidth(min: 260, ideal: 300, max: 360)
                } detail: {
                    mobileBookingColumn
                }
                .navigationSplitViewStyle(.balanced)
                mobileInspectorColumn
            } else {
                mobileTabs
            }
        }
        .background {
            Color.clear
                .onGeometryChange(for: WindowSpan.self) {
                    WindowSpan(width: $0.size.width, height: $0.size.height,
                               leading: $0.safeAreaInsets.leading, trailing: $0.safeAreaInsets.trailing)
                } action: { span = $0 }
                .ignoresSafeArea(.keyboard)
        }
        .task(id: isPad && columnHasContent) { await followContent() }
        .capturableSheet(isPresented: Binding(
            get: { showsAccounts && !usesSplitSidebar },
            set: { showsAccounts = $0 }
        )) { accountsSheet }
        .capturableSheet(isPresented: Binding(
            get: { bookingSheetShown },
            // Only a dismissal by the user ends it: when the window gets wide
            // enough the sheet gives way to the column and returns with the
            // same booking once the window is narrow again.
            set: { if !$0, !usesInspectorColumn { model.showBookingSheet = false } }
        )) {
            // The booking title can contain the merchant. Generic detail titles
            // can stay visible in the bug report.
            NavigationStack {
                InspectorView()
                    .navigationTitle(model.mainColumn == .bookings ? reportRedaction.masking(bookingSheetTitle) : bookingSheetTitle)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Fertig") { model.showBookingSheet = false }
                        }
                    }
            }
            // The presentation can retain the dark launch appearance while
            // the booking list has already switched to its effective scheme.
            .preferredColorScheme(colorScheme)
            .modifier(SplitCategoryQuestion())
            .presentationDetents(dynamicTypeSize.isAccessibilitySize ? [.large] : [.medium, .large])
            .presentationDragIndicator(.visible)
        }
        // Clear any pending sheet request when navigating to a view that hides the inspector.
        .onChange(of: model.showsBookingInspector) { _, shows in
            if !shows { model.showBookingSheet = false }
        }
        .onChange(of: usesSplitSidebar) { _, fixed in
            if fixed { showsAccounts = false }
        }
        .onChange(of: model.sidebarSelection, initial: true) { old, item in
            guard let item else { return }
            if old != item { showsAccounts = false }
            lastDestination[MobileArea(MainColumn(item))] = item
        }
        .onChange(of: model.vaultRevision) { _, _ in lastDestination.removeAll() }
        // Settings and other sheets belong to the root: the sidebar sheet gives way to them.
        .onChange(of: model.showSettings) { _, shown in
            guard shown else { return }
            returnsToAccounts = showsAccounts && !usesSplitSidebar && model.settingsCustomizePath == [.sidebar]
            showsAccounts = false
        }
        // „Seitenleiste anpassen“ leads back to the sidebar it was opened in, unless a sync closed the page.
        .onChange(of: model.settingsCustomizePath) { _, path in
            guard path == nil, returnsToAccounts else { return }
            returnsToAccounts = false
            showsAccounts = !usesSplitSidebar && model.syncRun == nil
        }
        .onChange(of: model.showAddBank) { _, shown in if shown { showsAccounts = false } }
        .onChange(of: model.offlineStore.showNewAccount) { _, shown in if shown { showsAccounts = false } }
        .onChange(of: model.cryptoStore.showNewAccount) { _, shown in if shown { showsAccounts = false } }
        // the sheet would cover why no own account can be added
        .onChange(of: model.ownVaultRefusals) { showsAccounts = false }
    }

    private var mobileTabs: some View {
        TabView(selection: Binding(
            get: { MobileArea(model.mainColumn) },
            set: selectArea
        )) {
            Tab("Umsätze", systemImage: "list.bullet.rectangle", value: MobileArea.bookings) {
                mobileTabContent(.bookings)
            }
            Tab("Vermögen", systemImage: "chart.pie", value: MobileArea.wealth) {
                mobileTabContent(.wealth)
            }
            Tab("Zahlungen", systemImage: "arrow.left.arrow.right", value: MobileArea.payments) {
                mobileTabContent(.payments)
            }
            Tab("Belege", systemImage: "doc.on.doc", value: MobileArea.documents) {
                mobileTabContent(.documents)
            }
        }
        .tabViewStyle(.tabBarOnly)
    }

    private func selectArea(_ area: MobileArea) {
        guard area != MobileArea(model.mainColumn) else { return }
        let previous = lastDestination[area]
        model.interactiveSidebarSelection = previous.flatMap {
            model.exists(ViewLocation(item: $0)) ? $0 : nil
        } ?? area.initialDestination
        model.pickDistributionsAgain()
    }

    @ViewBuilder
    private func mobileTabContent(_ area: MobileArea) -> some View {
        // AppModel owns one live main column. Keep inactive tabs from creating copies
        // of its lists and starting duplicate loads.
        if area == MobileArea(model.mainColumn) {
            NavigationStack {
                if area == .bookings {
                    mobileBookingColumn
                } else {
                    mobileBookingColumn
                }
            }
        }
    }

    @ViewBuilder
    private var mobileInspectorColumn: some View {
        if inspectorShown {
            Divider().ignoresSafeArea()
            InspectorView()
                .frame(width: inspectorWidth)
                .frame(minHeight: 0, maxHeight: .infinity)
                .background(Theme.systemBackground.ignoresSafeArea())
                .transition(.move(edge: .trailing))
        }
    }

    private var mobileBookingColumn: some View {
        HStack(spacing: 0) {
            bookingColumn
                .onGeometryChange(for: Bool.self) { $0.size.width >= 520 * textScale } action: { navigationFits = $0 }
            // In a tab, the detail pane shares the content, leaving the full top bar for navigation.
            if !usesSplitSidebar { mobileInspectorColumn }
        }
        .environment(\.toolbarActionSlots, toolbarActionSlots)
        .toolbar {
            if !usesSplitSidebar {
                ToolbarItem(placement: .topBarLeading) {
                    Button {
                        showsAccounts = true
                    } label: {
                        Label("Konten und Kategorien", systemImage: "sidebar.leading")
                    }
                    .accessibilityIdentifier("navigation.accounts")
                }
            }
            if !usesSplitSidebar && MobileArea(model.mainColumn) == .payments {
                ToolbarItem(placement: .topBarLeading) { paymentDestinationMenu }
            }
            // On smaller windows, reserve the trailing toolbar for search and actions.
            if model.mainColumn == .bookings || model.mainColumn == .wealth {
                ToolbarItem(placement: .topBarLeading) { DiagramToolbarToggle() }
            }
            if isPad && usesSplitSidebar && navigationFits { NavigationToolbar() }
            if inspectorFits {
                ToolbarItem(placement: .primaryAction) { inspectorToggle }
            }
        }
    }

    /// On an upright iPad the tabs share the bar with the buttons. Below 1000 pt not all of them fit beside the tabs,
    /// and the system would move „Mehr“ into a second ⋯ menu.
    private var toolbarActionSlots: Int {
        guard isPad, !usesSplitSidebar, span.full < 1000 else { return 2 }
        return inspectorFits || span.full < 800 ? 0 : 1
    }

    /// Konten, Kategorien, Zahlungsansichten and Belege: the sidebar as a sheet over every tab.
    private var accountsSheet: some View {
        NavigationStack {
            sidebar
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Fertig") { showsAccounts = false }
                            .accessibilityIdentifier("navigation.accounts.done")
                    }
                }
        }
        .environment(\.sidebarPicked) { showsAccounts = false }
        .preferredColorScheme(colorScheme)
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
    }

    private var paymentDestinationMenu: some View {
        Menu {
            Picker("Zahlungsansicht", selection: Binding(
                get: { model.sidebarSelection ?? .planned },
                set: { model.interactiveSidebarSelection = $0 }
            )) {
                Label("Geplant", systemImage: "calendar.badge.clock").tag(SidebarItem.planned)
                Label("Lastschriften", systemImage: "arrow.down.left.arrow.up.right.square").tag(SidebarItem.directDebits)
                Label("Abos & Verträge", systemImage: "repeat.circle").tag(SidebarItem.subscriptions)
            }
        } label: {
            Label("Zahlungsansicht", systemImage: "list.bullet")
        }
        .accessibilityIdentifier("navigation.payments")
    }

    /// Reserve room for the fixed sidebar before deciding whether a detail pane fits.
    private var inspectorFits: Bool {
        let available = span.full - (sidebarColumnShown ? 340 : 0)
        return model.showsBookingInspector && available >= 760 * textScale
    }

    /// The detail column is on screen: there is room for it and the user has not
    /// hidden it. Hidden, the detail opens as a sheet like in a narrow window (#1746).
    private var usesInspectorColumn: Bool { showInspector && inspectorFits }

    private var inspectorShown: Bool { usesInspectorColumn && (!isPad || detailColumnOpen) }

    /// The detail column has something to show: a selection, or the loan card of a loan account.
    /// Without either the booking column gets the room.
    private var columnHasContent: Bool {
        if hasDetailSelection || (model.mainColumn == .bookings && model.isMultiSelection) { return true }
        if model.mainColumn == .bookings, case .account(let id) = model.shownSelection {
            return model.account(for: id)?.kind == .loan
        }
        return false
    }

    /// Opens with the first content at once; closes only when the selection stays empty for a moment,
    /// so arrow-key navigation, which briefly has no selection while the list reloads, does not make
    /// the column open and close again.
    private func followContent() async {
        if columnHasContent {
            if !detailColumnOpen { withAnimation(Motion.animation(.snappy(duration: 0.25))) { detailColumnOpen = true } }
        } else if detailColumnOpen {
            try? await Task.sleep(for: .milliseconds(450))
            guard !Task.isCancelled else { return }
            withAnimation(Motion.animation(.snappy(duration: 0.25))) { detailColumnOpen = false }
        }
    }

    /// Hides or shows the detail column; the choice is kept like on the Mac
    /// (`ViewLayout.inspectorKey`, the same switch as „Informationen ausblenden“ there).
    private var inspectorToggle: some View {
        Button {
            // A booking tapped while the column was showing asked for no sheet:
            // hiding the column must not open one for it.
            if showInspector { model.showBookingSheet = false }
            showInspector.toggle()
        } label: {
            Label(showInspector ? "Informationen ausblenden" : "Informationen einblenden", systemImage: "sidebar.trailing")
        }
    }

    /// The detail is open as a sheet (iPhone, narrow iPad window).
    private var bookingSheetShown: Bool { !usesInspectorColumn && model.showBookingSheet && hasDetailSelection }

    /// The list in the booking column has a selection the detail sheet can show.
    private var hasDetailSelection: Bool {
        switch model.mainColumn {
        case .bookings: model.showsBookingInspector && model.selectedBookingID != nil
        case .planned: model.selectedPlannedID != nil
        case .directDebits: model.selectedMandateID != nil
        case .subscriptions: model.selectedSubscriptionID != nil
        case .documents, .wealth: false
        }
    }

    /// Up to about 1000 pt the two columns meet on the centre line of the window,
    /// which is the fold of an open iPhone Duo; wider windows give the list more.
    private var inspectorWidth: CGFloat {
        if span.full < 1000 { return span.width - (span.full / 2 - span.leading) }
        return min(max(span.width * 0.4, 320 * textScale), 440 * textScale)
    }

    private enum MobileArea: Hashable {
        case bookings, wealth, payments, documents

        init(_ column: MainColumn) {
            switch column {
            case .bookings: self = .bookings
            case .wealth: self = .wealth
            case .planned, .directDebits, .subscriptions: self = .payments
            case .documents: self = .documents
            }
        }

        var initialDestination: SidebarItem {
            switch self {
            case .bookings: .allAccounts
            case .wealth: .wealth
            case .payments: .planned
            case .documents: .documents
            }
        }
    }

    /// The window span, measured independently of the keyboard.
    private struct WindowSpan: Equatable {
        var width: CGFloat = 0
        var height: CGFloat = 0
        var leading: CGFloat = 0
        var trailing: CGFloat = 0
        var full: CGFloat { width + leading + trailing }
    }
    #endif

    /// A sync prompt presented from the main window only outside "Alle abrufen": during a
    /// run the sync window hosts it, and a dismissal there must not clear it here.
    private func outsideSyncRun<T>(_ key: ReferenceWritableKeyPath<AppModel, T?>) -> Binding<T?> {
        Binding(get: { model.syncRun == nil ? model[keyPath: key] : nil },
                set: { if model.syncRun == nil { model[keyPath: key] = $0 } })
    }

    var body: some View {
        @Bindable var model = model
        splitView
        .quickLookPreview($model.quickLookURL)
        .accountGroupDialogs($model.groupDialog)
        .newCategoryDialog()
        .manualLoanSheets(model)
        .savingsInterestSheets(model)
        .openingBalanceSheet(model)
        .offlineAccountSheets(model)
        .bookingDeletionAlert(model)
        .cryptoHoldingSheets(model)
        .tangibleAssetSheets(model)
        .modifier(AdvanziaBackgroundModifier())
        #if os(macOS)
        // AppModel.openSettings(_:), e.g. the merchant-logo tip → Settings › Darstellung › Logos
        .onChange(of: model.settingsRequested) { _, requested in
            guard requested else { return }
            model.settingsRequested = false
            openSettings()
        }
        #endif
        .capturableSheet(isPresented: $model.showGroupManager) {
            GroupManagerSheet()
                .environment(model)
        }
        .capturableSheet(isPresented: $model.showCategoryManager) {
            CategoryManagerSheet()
                .environment(model)
        }
        #if os(macOS)
        // the draft is stored once the sheet is really gone, not when another
        // sheet opens on top of it
        .capturableSheet(isPresented: $model.showTagManager, onDismiss: { model.applyTagDraft() }) {
            TagManagerView()
                .environment(model)
        }
        #endif
        #if os(iOS)
        .capturableSheet(isPresented: $model.showRuleEditor) {
            RuleEditorView()
                .toastOverlay() // instead of the root's, which is behind the sheet
                .environment(model)
        }
        #endif
        .capturableSheet(isPresented: $model.showCommandPalette, onDismiss: {
            // Follow-up sheet/popover chosen in the palette: opened once the
            // palette is really gone, instead of after a guessed delay.
            let next = model.afterPaletteDismiss
            model.afterPaletteDismiss = nil
            next?()
        }) {
            CommandPaletteView()
                .environment(model)
        }
        .capturableSheet(item: $model.accountSelectionConnection) { c in
            AccountSelectionSheet(connection: c)
                .environment(model)
        }
        .capturableSheet(isPresented: $model.showAddBank, onDismiss: { model.advanziaWorkflow?.start() }) {
            AddBankSheet()
                .environment(model)
        }
        .capturableSheet(isPresented: $model.showMoneyMoneyImport) {
            MoneyMoneyImportSheet()
                .environment(model)
        }
        .capturableSheet(isPresented: $model.showRecurringSheet) {
            RecurringSheet()
                .environment(model)
        }
        .capturableSheet(isPresented: $model.showDuplicatesSheet) {
            DuplicatesSheet()
                .environment(model)
        }
        .capturableSheet(item: $model.customRecurringBooking, onDismiss: { model.bookingWindowDismissed() }) { b in
            CustomDatesSheet(initialDates: model.recurringSeries(for: b).flatMap { $0.interval == .custom ? $0.customDates : nil } ?? [],
                             gone: model.goneBookingIDs.contains(b.id)) { dates in
                model.markRecurring(b, .custom, customDates: dates)
            }
            .environment(model)
        }
        .capturableSheet(isPresented: $model.showCategorizer) {
            CategorizerSheet()
                .environment(model)
        }
        .capturableSheet(isPresented: $model.showBatchSheet) {
            BatchTransferSheet()
                .environment(model)
                .interactiveDismissDisabled(model.transferBusy)
        }
        .capturableSheet(isPresented: $model.showStandingSheet) {
            StandingOrderSheet()
                .environment(model)
                .interactiveDismissDisabled(model.transferBusy)
        }
        .capturableSheet(isPresented: $model.showScheduledSheet) {
            ScheduledTransferSheet()
                .environment(model)
                .interactiveDismissDisabled(model.transferBusy)
        }
        .alert("Status der Terminüberweisung unklar", isPresented: Binding(get: { model.scheduledUnknown != nil }, set: { if !$0 { model.scheduledUnknown = nil } })) {
            Button("Verstanden", role: .cancel) { model.scheduledUnknown = nil }
        } message: {
            Text("Der Auftrag hat die Bank erreicht, aber die Antwort ist nicht eindeutig. Bitte zuerst im Online-Banking prüfen, ob die Terminüberweisung geändert oder gelöscht wurde, bevor Sie es erneut versuchen.\n\nBank: \(model.scheduledUnknown ?? "")")
        }
        .alert("Status des Dauerauftrags unklar", isPresented: Binding(get: { model.standingUnknown != nil }, set: { if !$0 { model.standingUnknown = nil } })) {
            Button("Verstanden", role: .cancel) { model.standingUnknown = nil }
        } message: {
            Text("Der Auftrag hat die Bank erreicht, aber die Antwort ist nicht eindeutig. Bitte zuerst im Online-Banking prüfen, ob der Dauerauftrag angelegt, geändert oder gelöscht wurde, bevor Sie es erneut versuchen.\n\nBank: \(model.standingUnknown ?? "")")
        }
        .overlay {
            // the transfer sheet closes on sending; until the bank answers (a TAN request, the name check)
            // nothing else would show that the app is working
            if model.transferBusy || model.orderEnding, !model.showsOrderSheet {  // a collection's click that still waits: nothing was sent yet
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text(model.orderEnding ? "Der abgebrochene Auftrag wird noch beendet …" : "Auftrag wird an die Bank übermittelt …").appFont(.callout)
                }
                .padding(.horizontal, 16).padding(.vertical, 12)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
                .shadow(radius: 8, y: 2)
                .accessibilityElement(children: .combine)
            }
        }
        .capturableSheet(isPresented: $model.showTransferSheet) {
            TransferSheetView()
                .environment(model)
                .interactiveDismissDisabled(model.transferBusy)
        }
        .capturableSheet(
            isPresented: Binding(get: { model.splitBooking != nil }, set: { if !$0 { model.splitBooking = nil } }),
            onDismiss: { model.bookingWindowDismissed() }
        ) {
            if let b = model.splitBooking { SplitSheet(booking: b, presetPercent: model.splitPresetPercent).environment(model) }
        }
        .capturableSheet(isPresented: Binding(get: { model.refundPickerBooking != nil }, set: { if !$0 { model.refundPickerBooking = nil } })) {
            if let booking = model.refundPickerBooking {
                RefundPickerSheet(booking: booking).environment(model).id("\(model.vaultRevision)|\(booking.id)")
            }
        }
        .capturableSheet(isPresented: Binding(get: { model.refundGroupIDs != nil }, set: { if !$0 { model.refundGroupIDs = nil } })) {
            if let ids = model.refundGroupIDs { RefundGroupSheet(ids: ids).environment(model).id(model.vaultRevision) }
        }
        .capturableSheet(item: $model.payeeCheck) { _ in
            PayeeCheckSheet()
                .environment(model)
                .interactiveDismissDisabled()
        }
        // "Alle abrufen" over several logins: one window for the whole run, which hosts
        // the prompts below (docs/ABRUF_UI.md); they show here only outside a run.
        .capturableSheet(isPresented: Binding(get: { model.syncRun != nil },
                                              set: { if !$0 { model.closeSyncRun() } })) {
            SyncRunSheet()
                .environment(model)
                .interactiveDismissDisabled()
        }
        .capturableSheet(item: outsideSyncRun(\.activeChallenge)) { _ in
            TwoFactorSheet()
                .environment(model)
                .interactiveDismissDisabled()
        }
        .capturableSheet(item: outsideSyncRun(\.webLoginConnection), onDismiss: { model.loginPromptDismissed() }) { c in
            WebLoginContent(connection: c)
                // "Alle Konten abrufen": where the batch stands, and a way to end it from here
                .safeAreaInset(edge: .top, spacing: 0) {
                    if model.isPortalInSyncBatch(c) {
                        HStack {
                            SyncBatchProgressLabel()
                            Spacer()
                            Button("Alle abbrechen") { model.cancelAllSync() }
                        }
                        .padding(.horizontal, 12).padding(.vertical, 6)
                        .background(.bar)
                    }
                }
                .environment(model)
        }
        .capturableSheet(item: outsideSyncRun(\.setupRequest), onDismiss: { model.loginPromptDismissed() }) { req in
            BankSetupSheet(request: req).id(req.id)
                .environment(model)
        }
        .capturableSheet(item: outsideSyncRun(\.pendingLogin), onDismiss: { model.loginPromptDismissed() }) { login in
            // another login's prompt can take its place: never with the PIN typed for this one
            PinSheet(connection: login.connection).id(login.id)
                .environment(model)
        }
        #if os(iOS)
        .capturableSheet(isPresented: $model.showSettings, onDismiss: {
            model.settingsCustomizePath = nil
            model.settingsDismissed()
        }) {
            Group {
                if let path = model.settingsCustomizePath {
                    ViewCustomizeSheet(path: path)
                } else {
                    NavigationStack { SettingsView() }
                }
            }
                .environment(model)
        }
        #endif
        .alert("Status der Überweisung unklar", isPresented: Binding(get: { model.transferUnknown != nil }, set: { if !$0 { model.transferUnknown = nil } })) {
            Button("Verstanden", role: .cancel) { model.transferUnknown = nil }
        } message: {
            if let u = model.transferUnknown {
                Text(String(format: String(localized: "Der Auftrag hat die Bank erreicht, aber die Antwort ist nicht eindeutig. Die Überweisung wurde möglicherweise bereits ausgeführt.\n\nBitte prüfen Sie zuerst Ihr Konto (Umsätze oder Online-Banking), bevor Sie sie erneut senden. In GiroCrab ist sie als „Status unklar“ vorgemerkt.\n\nReferenz (EndToEnd-ID): %@\nBank: %@"), u.endToEndId, u.reason))
            }
        }
        #if os(iOS)
        .modifier(SplitCategoryQuestion(active: !bookingSheetShown))
        #else
        .modifier(SplitCategoryQuestion())
        #endif
        // iOS drops an alert asked for while another one closes or right after unlocking: asked for a little later.
        // Only its buttons clear the notice, so one that still goes missing is told by the next approval (`startOrder`).
        .task(id: model.transferCancelNotice?.id) {
            cancelNoticeShown = false
            guard model.transferCancelNotice != nil else { return }
            // Over a form opened meanwhile, the iPhone would show neither: the notice waits until it is closed.
            repeat { try? await Task.sleep(for: .milliseconds(600)) } while model.showsOrderSheet && !Task.isCancelled
            cancelNoticeShown = !Task.isCancelled
        }
        .alert("Stornierung nicht bestätigt", isPresented: $cancelNoticeShown) {
            if model.transferCancelNotice?.session != nil {
                Button("Status erneut prüfen") { model.recheckTransferCancel() }
            }
            Button("Schließen", role: .cancel) { model.transferCancelNotice = nil }
        } message: {
            Text(model.transferCancelNotice.map { $0.text(reference: $0.reference.map { redaction.masking($0) }) } ?? "")
        }
        // while the sync window is open, its own copy of the alert shows instead
        .modifier(ModelErrorAlert(enabled: model.syncRun == nil))
        // After the upgrade: GiroCrab's own FinTS registration or keep the user's (asked once).
        .alert("Welche FinTS-Registrierung soll GiroCrab verwenden?",
               isPresented: Binding(get: { model.offerProductIDChoice }, set: { _ in })) {
            Button("GiroCrab-Registrierung verwenden (empfohlen)") { model.setFintsProductIDMode("builtin") }
                .keyboardShortcut(.defaultAction)
            Button("Meine eigene behalten") { model.setFintsProductIDMode("own") }
        } message: {
            Text("GiroCrab hat jetzt eine eigene FinTS-Produktregistrierung. Sie müssen dafür nichts mehr tun. Ihre eigene Registrierung bleibt gespeichert, und Sie können jederzeit in den Einstellungen wechseln.")
        }
        // own host view: the "don't show again" toggle must not reach other dialogs
        .background {
            Color.clear
                .alert("Enable-Banking-Anwendung synchronisiert",
                       isPresented: Binding(get: { model.enableBankingAdoptNotice != nil },
                                            set: { if !$0 { model.enableBankingAdoptNotice = nil } }),
                       presenting: model.enableBankingAdoptNotice) { _ in
                    Button("OK") {}
                } message: { notice in
                    Text(notice.message)
                }
                .dialogSuppressionToggle(isSuppressed: $enableBankingNoticeSuppressed)
        }
        .background {
            Color.clear
                .alert("Enable-Banking-Anwendung synchronisiert",
                       // after the default application's notice, never on top of it
                       isPresented: Binding(get: { model.enableBankingLoginNotice != nil && model.enableBankingAdoptNotice == nil },
                                            set: { if !$0 { model.enableBankingLoginNotice = nil } }),
                       presenting: model.enableBankingLoginNotice) { _ in
                    Button("OK") {}
                } message: { notice in
                    Text(notice.message)
                }
                .dialogSuppressionToggle(isSuppressed: $enableBankingNoticeSuppressed)
        }
        .toastOverlay(behindSheet: model.showRuleEditor)
    }
}

/// A securities depot and a Sachwerte account each have their own view on the shared holdings frame
/// (`AssetAccountFrame`); everything else shows bookings. `.id` keeps no state of another account.
/// A view of its own so that only it follows the selected account, not the whole split view.
private struct AccountColumn: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        switch model.presentation {
        case .securities:
            if let depot = model.selectedSecuritiesDepot { DepotDetailView(account: depot).id(depot.id) }
        case .tangible:
            if let account = model.selectedTangibleAccount { TangibleAccountDetailView(account: account).id(account.id) }
        case .bookings:
            BookingStreamView()
                #if os(macOS)
                .task(id: model.groupingRequest) { await model.loadGroupedPage() }
                #endif
        }
    }
}

/// Full-window background of the Mac start and lock screen: soft light surface (#F8FAFC to #EEF2F6)
/// in Light Mode, deep slate navy (#0B1120 to #162033) in Dark Mode.
struct MacLaunchBackground: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        LinearGradient(
            colors: scheme == .dark
                ? [Color(hex: 0x0B1120), Color(hex: 0x162033)]
                : [Color(hex: 0xF8FAFC), Color(hex: 0xEEF2F6)],
            startPoint: .top, endPoint: .bottom
        )
        .ignoresSafeArea()
    }
}

/// Hero icon for start and lock screen in a Mac window: the cut-out crab (no app-icon squircle),
/// 270 pt wide, with a soft contact shadow; in Dark Mode with a subtle ambient glow.
struct MacHeroIcon: View {
    var phase: AnimatedCrabLogoView.Phase
    var size: CGFloat = 270
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let dark = scheme == .dark
        ZStack {
            if dark {
                Circle()
                    .fill(RadialGradient(
                        colors: [Color(hex: 0x3B4C6B, opacity: 0.45), Color(hex: 0x3B4C6B, opacity: 0)],
                        center: .center, startRadius: size * 0.1, endRadius: size * 0.95))
                    .frame(width: size * 2, height: size * 2)
                    .allowsHitTesting(false)
            }
            AnimatedCrabLogoView(size: size, phase: phase, showBackgroundSquircle: false)
                .shadow(color: .black.opacity(dark ? 0.45 : 0.20), radius: size * 0.074, x: 0, y: size * 0.063)
                .shadow(color: .black.opacity(dark ? 0.30 : 0.10), radius: size * 0.016, x: 0, y: size * 0.011)
        }
        .frame(width: size * 1.3, height: size * 1.3)
    }
}

#if os(macOS)
import AppKit

/// Bearbeiten › Suchen … (⌘F): puts the cursor into the window's toolbar search field:
/// a `.searchable(placement: .toolbar)` field (`searchFocused` needs macOS 15), else the booking
/// list's own `ToolbarSearchField` (via `focusRequest`). When no rendered field takes the request
/// (the toolbar item sits in the `»` overflow of a narrow window), `fallbackRequest` opens the
/// list's `ToolbarSearchFallback` instead (#3225).
enum ToolbarSearch {
    static let focusRequest = Notification.Name("ToolbarSearch.focusRequest")
    /// `object` is the window ⌘F was pressed in; only the list in that window answers.
    static let fallbackRequest = Notification.Name("ToolbarSearch.fallbackRequest")
    /// Set by a rendered `ToolbarSearchField` while it handles `focusRequest` (delivered synchronously).
    @MainActor static var fieldHandled = false

    @MainActor
    static func focus() {
        let window = NSApp.keyWindow ?? NSApp.mainWindow ?? NSApp.windows.first { $0.toolbar != nil }
        if let window, let item = window.toolbar?.items.compactMap({ $0 as? NSSearchToolbarItem }).first {
            window.makeFirstResponder(item.searchField)
        } else {
            requestFocus(window: window)
        }
    }

    /// A view without search does not listen: ⌘F does nothing there.
    @MainActor
    static func requestFocus(center: NotificationCenter = .default, window: NSWindow? = nil) {
        fieldHandled = false
        center.post(name: focusRequest, object: nil)
        if !fieldHandled {
            center.post(name: fallbackRequest, object: window)
        }
    }

    /// Whether a `fallbackRequest` came from `window` (not from e.g. the help window in front of it).
    @MainActor
    static func isRequest(_ request: Notification, from window: NSWindow?) -> Bool {
        guard let window, let sender = request.object as? NSWindow else { return false }
        return sender === window
    }

    /// Ends text editing in every window before a state change removes the main toolbar (lock, reset).
    /// With a toolbar search field still focused, AppKit ends its input session inside `NSWindow.setToolbar`
    /// and waits there for the input method, spinning the run loop; SwiftUI then updates the same
    /// toolbar a second time and AppKit throws (KVO observer removed twice: crash on ⌃⌘L while searching).
    @MainActor
    static func endEditing() {
        // `NSApp` is nil in unit tests, which run without an application.
        guard let app = NSApp else { return }
        for window in app.windows where window.firstResponder is NSText {
            window.makeFirstResponder(nil)
        }
    }
}

/// Toolbar search of the booking list (macOS), a capsule in the style of `PillSearchField`:
/// `.searchable(placement: .toolbar)` gets AppKit's square `NSSearchFieldCell` bezel drawn over
/// any rounding. ⌘F focuses it (`ToolbarSearch`), Escape clears it and gives up the focus.
/// Whether the toolbar's search field has the focus: each density of the toolbar builds its own field (#4159).
@MainActor
final class ToolbarSearchFocus {
    var held = false
}

extension EnvironmentValues {
    @Entry var toolbarSearchFocus: ToolbarSearchFocus?
}

struct ToolbarSearchField: View {
    @Binding var text: String
    let showsLiteralSearch: Bool
    let searchLiterally: () -> Void
    @FocusState private var focused: Bool
    /// `ViewThatFits` keeps a field that does not fit alive without showing it: it must not
    /// claim ⌘F, or the search over the list never opens.
    @State private var onScreen = false
    @Environment(\.textScale) private var textScale
    @Environment(\.toolbarSearchFocus) private var keptFocus
    @State private var host = SearchHostView()

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(Theme.tertiary)
                .accessibilityHidden(true)
                .allowsHitTesting(false) // clicks go to the backdrop
            TextField("Suchen (Händler, Tag, IBAN) …", text: $text)
                .textFieldStyle(.plain)
                .focused($focused)
                .onExitCommand {
                    text = ""
                    focused = false
                }
                .sensitive()
            if showsLiteralSearch {
                Button(action: searchLiterally) {
                    Label("Wörtlich suchen", systemImage: "text.magnifyingglass")
                        .labelStyle(.iconOnly)
                        .foregroundStyle(Theme.accent)
                }
                .buttonStyle(.plain)
                .help("Wörtlich suchen")
            }
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Theme.tertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Suche löschen")
                .toolbarHelp(String(localized: "Suche löschen"))
            }
        }
        .appFont(.callout)
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        // narrower where the toolbar is full; the toolbar shows a button below the minimum
        .frame(minWidth: 130 * textScale, idealWidth: 208 * textScale, maxWidth: 208 * textScale)
        .background { SearchFieldBackdrop { focused = true }.accessibilityHidden(true) }
        .modifier(SearchCapsule())
        .background(SearchHostReader(host: host))
        .onAppear {
            onScreen = true
            if keptFocus?.held == true { takeOverFocus() }
        }
        .onDisappear { onScreen = false }
        // a field that leaves the screen loses the focus too: that one must not forget it
        .onChange(of: focused) { _, now in if onScreen { keptFocus?.held = now } }
        .onReceive(NotificationCenter.default.publisher(for: ToolbarSearch.focusRequest)) { _ in
            guard onScreen else { return }
            ToolbarSearch.fieldHandled = true
            focused = true
        }
    }

    /// Focusing selects the whole query; the cursor goes to its end so typing continues it.
    private func takeOverFocus() {
        DispatchQueue.main.async {
            focused = true
            DispatchQueue.main.async {
                (host.view?.window?.firstResponder as? NSTextView)?.moveToEndOfDocument(nil)
            }
        }
    }
}

/// A search row above `content`, which moves down instead of being covered (#4158).
struct ToolbarSearchRow<Bar: View>: ViewModifier {
    let shown: Bool
    @ViewBuilder let bar: () -> Bar

    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .top, spacing: 0) {
            if shown {
                bar()
                    .padding(8)
                    .frame(maxWidth: .infinity)
                    .background(.bar)
                    .overlay(alignment: .bottom) { Divider() }
            }
        }
    }
}

/// ⌘F while the toolbar search field is not on screen (overflow of a narrow window, #3225):
/// shows the same field in its own row above the list and focuses it. It also shows while a search is active
/// and the whole toolbar is hidden.
struct ToolbarSearchFallback: ViewModifier {
    @Binding var text: String
    let showsLiteralSearch: Bool
    let searchLiterally: () -> Void
    @State private var shown = false
    @State private var host = SearchHostView()

    private var toolbarShown: Bool { ToolbarLayoutStore.shared.layout.toolbarShown }

    func body(content: Content) -> some View {
        content
            .background(SearchHostReader(host: host))
            .modifier(ToolbarSearchRow(shown: shown) {
                HStack(spacing: 8) {
                    ToolbarSearchField(text: $text, showsLiteralSearch: showsLiteralSearch,
                                       searchLiterally: searchLiterally)
                        .background(.regularMaterial, in: Capsule())
                    // text, not a second ✕ next to the field's clear button
                    Button("Schließen") {
                        // no filtered list without a visible search field
                        text = ""
                        shown = false
                    }
                    .buttonStyle(.borderless)
                    .appFont(.callout)
                    .fixedSize()
                }
            })
            // nothing filters unseen, also while the whole toolbar is hidden
            .onChange(of: !toolbarShown && !text.isEmpty, initial: true) { _, unseen in if unseen { shown = true } }
            .onChange(of: toolbarShown) { _, visible in if visible { shown = false } }
            .onReceive(NotificationCenter.default.publisher(for: ToolbarSearch.fallbackRequest)) { request in
                guard ToolbarSearch.isRequest(request, from: host.view?.window) else { return }
                shown = true
                // the row's field exists after this pass: it takes the focus then
                DispatchQueue.main.async {
                    NotificationCenter.default.post(name: ToolbarSearch.focusRequest, object: nil)
                }
            }
    }
}

/// The AppKit view behind `ToolbarSearchFallback`; its `window` is the window the list is in.
private final class SearchHostView {
    weak var view: NSView?
}

private struct SearchHostReader: NSViewRepresentable {
    let host: SearchHostView

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        host.view = view
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {}
}

/// Behind the content of `ToolbarSearchField`: a click beside its text line focuses the field and does not drag the
/// window, as in a system search field. Marks the area whose double-clicks `ToolbarAccessoryController` keeps.
struct SearchFieldBackdrop: NSViewRepresentable {
    let focus: () -> Void

    final class Backdrop: NSView {
        var focus: () -> Void = {}
        override var mouseDownCanMoveWindow: Bool { false }
        override func mouseDown(with event: NSEvent) { focus() }
    }

    func makeNSView(context: Context) -> Backdrop { Backdrop() }
    func updateNSView(_ view: Backdrop, context: Context) { view.focus = focus }

    /// Whether `event` is over the visible part of a search field somewhere below `root`.
    @MainActor
    static func contains(_ event: NSEvent, in root: NSView) -> Bool {
        if root is NSClipView, !root.bounds.contains(root.convert(event.locationInWindow, from: nil)) { return false }
        if root is Backdrop { return root.bounds.contains(root.convert(event.locationInWindow, from: nil)) }
        return root.subviews.contains { contains(event, in: $0) }
    }
}

/// The search field's surface when hosted in the toolbar row or the fallback overlay.
private struct SearchCapsule: ViewModifier {
    func body(content: Content) -> some View {
        content
            .background(Theme.systemSurface, in: Capsule())
            .overlay { Capsule().strokeBorder(Theme.border, lineWidth: 1) }
    }
}
#endif

