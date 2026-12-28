import SwiftUI
import GiroCrabCore
#if os(macOS)
import AppKit
#endif

/// Einstellungen: Bankzugänge, eigene FinTS-Produkt-ID und API-Schlüssel
/// (im verschlüsselten SQLCipher-Tresor), Händlererkennung und -Logos, Sicherheit.
struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @State private var showKeySheet = false

    var body: some View {
        @Bindable var model = model
        TabView(selection: $model.settingsTab) {
            GeneralSettings()
                .settingsPane(height: 560)
                .tabItem { Label("Allgemein", systemImage: "gearshape") }
                .tag(SettingsTab.general)
            AppearanceSettings()
                .settingsPane(height: 620)
                .tabItem { Label("Darstellung", systemImage: "paintbrush") }
                .tag(SettingsTab.appearance)
            BankConnectionsSettings()
                .settingsPane(height: 600)
                .disabled(!model.isUnlocked)
                .tabItem { Label("Banken", systemImage: "building.columns") }
                .tag(SettingsTab.banks)
            MerchantRecognitionSettings()
                .settingsPane(height: 640)   // the bundled list scrolls
                .disabled(!model.isUnlocked)
                .tabItem { Label("Händler", systemImage: "storefront") }
                .tag(SettingsTab.merchants)
            #if os(macOS)
            DocumentFolderSettings()
                .settingsPane(height: 420)
                .disabled(!model.isUnlocked)
                .tabItem { Label("Dokumente", systemImage: "doc.on.doc") }
                .tag(SettingsTab.documents)
            #endif
            SecuritySettings(showKeySheet: $showKeySheet)
                .settingsPane(height: 760)   // incl. "Sicherheitssperre für Bankverbindungen"
                .tabItem { Label("Sicherheit", systemImage: "lock.shield") }
                .tag(SettingsTab.security)
            #if os(macOS)
            ExternalAccessSettings()
                .settingsPane(height: 640)
                .disabled(!model.isUnlocked)
                .tabItem { Label("Analyse", systemImage: "chart.bar.doc.horizontal") }
                .tag(SettingsTab.externalAccess)
            UpdateSettings()
                .settingsPane(height: 420)
                .tabItem { Label("Updates", systemImage: "arrow.down.circle") }
                .tag(SettingsTab.updates)
            #endif
        }
        #if os(iOS)
        .navigationTitle("Einstellungen")
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }
}

/// App behavior and per-device preferences.
struct GeneralSettings: View {
    @Environment(AppModel.self) private var model
    @State private var showHelp = false
    @AppStorage(NaturalSearch.defaultsKey) private var naturalSearch = false
    @AppStorage(InspectorDetail.defaultsKey) private var inspectorDetail: InspectorDetail = .advanced

    var body: some View {
        @Bindable var model = model
        Form {
            #if os(iOS)
            // The Mac has these in its menus (Hilfe › GiroCrab-Hilfe, Ansicht › Demo-Daten anzeigen).
            Section {
                Button { showHelp = true } label: {
                    Label("Hilfe & FAQ", systemImage: "questionmark.circle")
                }
                BugReportButton()
            }
            #endif
            LanguageSettingsSection()
            #if os(iOS)
            AnnouncementsSettingsSection()
            #endif
            Section {
                SettingsInfoRow("Als geprüft markieren", help: Text(model.autoReviewDelay.helpText)) {
                    Picker("Als geprüft markieren", selection: $model.autoReviewDelay) {
                        ForEach(AutoReviewDelay.allCases) { Text($0.title).tag($0) }
                    }
                }
                #if os(iOS)
                SettingsInfoRow("Detailgrad", help: Text("Einfach zeigt im Inspektor Kopf, Aktionen und eine Zeile je Angabe. Erweitert zeigt alle Abschnitte und lässt sich mit „Anpassen“ ordnen. Der Schalter im Kopf des Inspektors ändert dieselbe Einstellung.")) {
                    Picker("Detailgrad", selection: $inspectorDetail) {
                        ForEach(InspectorDetail.allCases) { Text($0.title).tag($0) }
                    }
                }
                #endif
                if NaturalSearch.isAvailable {
                    SettingsInfoRow("Suche in natürlicher Sprache", help: Text("Suche zum Beispiel nach „Lebensmittel letzten Monat über 50 €“. Die Suche läuft auf diesem Gerät und nutzt Suchtext, Datum und Kategorienamen.")) {
                        Toggle("Suche in natürlicher Sprache", isOn: $naturalSearch)
                    }
                }
            } header: { Text("Buchungen").appSectionHeader() }
            Section {
                // core setting of the vault (#714): every statistic reloads
                SettingsInfoRow("Erstattungen mit der Ursprungsbuchung verrechnen", help: Text("Verknüpfte Erstattungen senken die Ausgabe im Monat der ursprünglichen Buchung, wenn beide Konten in der Auswertung enthalten sind. Kontostände bleiben gleich.")) {
                    Toggle("Erstattungen mit der Ursprungsbuchung verrechnen", isOn: Binding(
                        get: { model.netRefundsInStats },
                        set: { on in Task { await model.setNetRefundsInStats(on) } }
                    ))
                    .disabled(!model.isUnlocked)
                }
            } header: { Text("Auswertungen").appSectionHeader() }
            TransferSettingsSection()
            #if os(macOS)
            DockAndMenuBarSettingsSection()
            #endif
            #if os(iOS)
            Section {
                Button {
                    model.loadDemoData()
                    model.settingsRequested = false
                } label: {
                    Label("Demo-Tresor / Demo-Daten laden", systemImage: "play.circle")
                }
                Text("Lädt einen Wegwerf-Tresor mit fiktiven Konten bei sieben Banken. „Alle abrufen“, TAN-Dialoge und Überweisungen laufen simuliert, ohne Netzwerk. Ihre eigenen Daten bleiben unberührt.")
                    .appFont(.caption).foregroundStyle(.secondary)
            } header: { Text("Demo").appSectionHeader() }
            #endif
        }
        .formStyle(.grouped)
        #if os(iOS)
        .capturableSheet(isPresented: $showHelp) { HelpSheet() }
        #endif
    }
}

struct AppearanceSettings: View {
    @Environment(AppModel.self) private var model
    @AppStorage(NegativeAmountStyle.defaultsKey) private var negativeAmountStyle: NegativeAmountStyle = .neutral
    @AppStorage(AppTextSize.defaultsKey) private var textSize: AppTextSize = .standard
    @AppStorage(PrivacyMode.enabledKey) private var privacyMode = false
    @AppStorage(PrivacyMode.scopeKey) private var privacyScope = PrivacyMode.defaultScope
    @AppStorage(AppAppearance.defaultsKey) private var appearance: AppAppearance = .system
    @AppStorage(AppSurfaceStyle.defaultsKey) private var surfaceStyle: AppSurfaceStyle = .tinted
    @AppStorage(HeaderBandEmphasis.defaultsKey) private var headerStyle: HeaderBandEmphasis = .defaultValue
    @AppStorage(ViewLayout.reduceTransparencyKey) private var reduceTransparency = false

    #if os(iOS)
    @AppStorage(ViewLayout.statisticsKey) private var showStatistics = true
    @AppStorage(ViewLayout.budgetsKey) private var showBudgets = true
    @AppStorage(ViewLayout.runningBalanceKey) private var showRunningBalance = false
    @AppStorage(ViewLayout.lastFetchKey) private var showLastFetch = false
    @AppStorage(BookingDensity.defaultsKey) private var bookingDensity: BookingDensity = .standard
    @AppStorage(SidebarDensity.defaultsKey) private var sidebarDensity: SidebarDensity = .defaultValue
    @AppStorage(ViewLayout.categoryChipsKey) private var showCategoryChips = true
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var stackSurfaceStyle: Bool { sizeClass == .compact }
    #else
    private let stackSurfaceStyle = false
    #endif

    private var colorLook: Binding<AppColorLook> {
        Binding(get: { AppColorLook(surface: surfaceStyle, emphasis: headerStyle) },
                set: { surfaceStyle = $0.surface; headerStyle = $0.emphasis })
    }

    var body: some View {
        Form {
            Section {
                #if os(macOS)
                SettingsInfoRow("Seitenleiste, Leisten, Buchungsliste und Infospalte", help: Text("Öffnet das Fenster „Ansicht anpassen“: was die einzelnen Bereiche zeigen, in welcher Reihenfolge und wie dicht. Änderungen sind sofort zu sehen. Es gibt zwei Ansichten, jede merkt sich ihre eigenen Anpassungen. ⌥⌘E wechselt.")) {
                    CustomizeViewButton(model: model)
                }
                #endif
                Picker("Erscheinungsbild", selection: $appearance) {
                    ForEach(AppAppearance.allCases) { Text($0.title).tag($0) }
                }
                ColorLookChooser(look: colorLook, startsExpanded: model.demoSettingsSheet == "open", help: Text("Färbt Kopfband, Seitenleiste, Zeilen und die Auswahl. Schiefer ist bläulich, Graphit grau; der Unterschied ist nur im dunklen Erscheinungsbild sichtbar. Akzent hebt das Kopfband deutlich ab, Dezent kaum."), stackControl: stackSurfaceStyle)
                SettingsInfoRow("Transparenz reduzieren", help: Text("Schaltet durchscheinende Hintergründe aus. Die Bedienungshilfe des Systems hat Vorrang.")) {
                    Toggle("Transparenz reduzieren", isOn: $reduceTransparency)
                        .appFont(.body)
                }
                #if os(macOS)
                // iOS: the system's Dynamic Type setting (Einstellungen › Anzeige & Helligkeit).
                SettingsInfoRow("Schriftgröße", help: Text("Ändert die Schriftgröße in GiroCrab. Tastenkürzel: ⌘+, ⌘− und ⌘0.")) {
                    Picker("Schriftgröße", selection: $textSize) {
                        ForEach(AppTextSize.allCases) { Text($0.title).tag($0) }
                    }
                }
                negativeAmounts
                #endif
            } header: { Text("Erscheinungsbild").appSectionHeader() }
            #if os(iOS)
            // Mac: „Ansicht anpassen“
            Section {
                SettingsInfoRow("Buchungsdichte", help: Text("Kompakt zeigt Details nur für die gewählte Buchung. Standard kürzt den Verwendungszweck. Großzügig zeigt mehr Details pro Zeile.")) {
                    Picker("Buchungsdichte", selection: $bookingDensity) {
                        ForEach(BookingDensity.allCases) { Text($0.title).appFont(.body).tag($0) }
                    }
                }
                SettingsInfoRow("Kategorie in Buchungen anzeigen", help: Text("Zeigt die Kategorie in jeder Buchungszeile. Ausgeschaltet steht sie nur noch in den Details der Buchung. Im Menü eines Kontos lässt sie sich auch nur für dieses Konto ausblenden.")) {
                    Toggle("Kategorie in Buchungen anzeigen", isOn: $showCategoryChips)
                        .appFont(.body)
                }
                SettingsInfoRow("Seitenleiste", help: Text("Kompakt zeigt Konten meist einzeilig. Großzügig ergänzt Bank und bei mehreren Kontoinhabern deren Initialen. Der Saldo bleibt in beiden Ansichten sichtbar.")) {
                    Picker("Seitenleiste", selection: $sidebarDensity) {
                        ForEach(SidebarDensity.allCases) { Text($0.title).appFont(.body).tag($0) }
                    }
                }
                negativeAmounts
            } header: { Text("Buchungen").appSectionHeader() }
            Section {
                SettingsInfoRow("Auswertungen in der Übersicht anzeigen", help: Text("Zeigt Kennzahlen und die Cashflow-Karte über den Buchungen. Diagramm und Budgets haben eigene Schalter.")) {
                    Toggle("Auswertungen in der Übersicht anzeigen", isOn: $showStatistics)
                }
                Toggle("Budgets anzeigen", isOn: $showBudgets)
                SettingsInfoRow("Saldo in der Buchungsliste anzeigen", help: Text("Zeigt den Saldo nach jeder Buchung und zum Tagesende. Bei mehreren Konten werden Euro-Konten ohne Depots und Darlehen summiert. Die Reihenfolge am selben Tag kann vom Kontoauszug abweichen.")) {
                    Toggle("Saldo in der Buchungsliste anzeigen", isOn: $showRunningBalance)
                }
                Toggle("Letzten Abruf anzeigen", isOn: $showLastFetch)
            } header: { Text("Übersicht").appSectionHeader() }
            #endif
            BalanceChartSettingsSection()
            LogoSettingsSection()
            Section {
                Toggle("Privatmodus", isOn: $privacyMode)
                SettingsInfoRow("Im Privatmodus ausblenden", help: Text("Wähle, ob nur Beträge oder auch Namen, Kontonummern und Verwendungszwecke verdeckt werden.")) {
                    Picker("Im Privatmodus ausblenden", selection: $privacyScope) {
                        ForEach(PrivacyMode.Scope.allCases) { Text($0.title).tag($0) }
                    }
                }
            } header: { Text("Privatmodus").appSectionHeader() }
        }
        .formStyle(.grouped)
    }

    private var negativeAmounts: some View {
        SettingsInfoRow("Negative Beträge", help: Text("Negative Beträge können neutral, rot oder kontrastreich dargestellt werden. Das Minuszeichen bleibt sichtbar.")) {
            Picker("Negative Beträge", selection: $negativeAmountStyle) {
                ForEach(NegativeAmountStyle.allCases) { Text($0.title).tag($0) }
            }
        }
    }
}

/// Überweisungen: opt-in clipboard check when the form opens (#663), per device.
struct TransferSettingsSection: View {
    @AppStorage(ClipboardPaymentCheck.enabledKey) private var clipboardCheck = ClipboardPaymentCheck.enabledDefault

    var body: some View {
        Section {
            SettingsInfoRow("Zwischenablage beim Öffnen einer Überweisung prüfen", help: Text("GiroCrab prüft nur ein leeres Formular. Daten aus der Zwischenablage bleiben auf dem Gerät. GiroCrab füllt Felder erst nach deiner Bestätigung aus.")) {
                Toggle("Zwischenablage beim Öffnen einer Überweisung prüfen", isOn: $clipboardCheck)
            }
        } header: { Text("Überweisungen").appSectionHeader() }
    }
}

/// Bar width of the balance history in the header (GitHub #203); the chart type itself
/// is chosen below the chart (#634).
struct BalanceChartSettingsSection: View {
    @AppStorage(BalanceBarUnit.defaultsKey) private var barUnit: BalanceBarUnit = .automatic

    var body: some View {
        Section {
            SettingsInfoRow("Balken je", help: Text("Jeder Balken zeigt einen Durchschnittssaldo. Bei „Automatisch“ richtet sich die Balkenbreite nach dem Zeitraum. Gestrichelte Linien markieren Jahreswechsel.")) {
                Picker("Balken je", selection: $barUnit) {
                    ForEach(BalanceBarUnit.balanceCases) { Text($0.title).tag($0) }
                }
            }
        } header: { Text("Saldoverlauf").appSectionHeader() }
    }
}

/// A native settings control with its own independently focusable help button.
struct SettingsInfoRow<Control: View>: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    private let title: LocalizedStringKey
    private let help: Text
    private let control: Control
    private let stackControl: Bool

    init(_ title: LocalizedStringKey, help: Text, stackControl: Bool = false, @ViewBuilder control: () -> Control) {
        self.title = title
        self.help = help
        self.stackControl = stackControl
        self.control = control()
    }

    var body: some View {
        if stackControl || typeSize.isAccessibilitySize {
            stackedRow
        } else {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    infoLabel
                    Spacer(minLength: 0)
                    settingControl
                }
                stackedRow
            }
        }
    }

    private var stackedRow: some View {
        VStack(alignment: .leading, spacing: 4) {
            infoLabel
            settingControl
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
    }

    private var infoLabel: some View {
        SettingsInfoLabel(title, help: help) {
            Text(title)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityHidden(true)
        }
    }

    private var settingControl: some View {
        control
            .labelsHidden()
            .accessibilityLabel(Text(title))
            .lineLimit(1)
            .truncationMode(.tail)
    }
}

/// Keeps help next to the text and independent of the setting's control.
struct SettingsInfoLabel<Content: View>: View {
    private let title: LocalizedStringKey
    private let help: Text
    private let content: Content

    init(_ title: LocalizedStringKey, help: Text, @ViewBuilder content: () -> Content) {
        self.title = title
        self.help = help
        self.content = content()
    }

    var body: some View {
        HStack(spacing: 5) {
            content
            SettingsInfoButton(title, help: help)
        }
    }
}

/// Native tooltip for pointer use, with a popover for keyboard activation and touch.
struct SettingsInfoButton: View {
    private let title: LocalizedStringKey
    private let help: Text
    @State private var showsHelp = false

    init(_ title: LocalizedStringKey, help: Text) {
        self.title = title
        self.help = help
    }

    var body: some View {
        Button {
            showsHelp.toggle()
        } label: {
            Image(systemName: "info.circle")
                .foregroundStyle(.secondary)
                #if os(iOS)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
                #endif
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(Text("Informationen zu \(Text(title))"))
        #if os(macOS)
        .help(help)
        #endif
        .capturablePopover(isPresented: $showsHelp, arrowEdge: .trailing) {
            ViewThatFits(in: .vertical) {
                help.fixedSize(horizontal: false, vertical: true)
                ScrollView { help.frame(maxWidth: .infinity, alignment: .leading) }
            }
            .appFont(.body)
            .padding()
            .frame(width: 290)
            .frame(maxHeight: 340)
            #if os(iOS)
            .presentationCompactAdaptation(.popover)
            #endif
        }
    }
}

/// Tabs of the settings window (macOS) / sheet (iOS).
enum SettingsTab: Hashable {
    case general, appearance, banks, merchants, documents, security, externalAccess, updates

    /// `--demo-settings <name>` (screenshots).
    init?(demoName: String) {
        switch demoName {
        case "general": self = .general
        case "banks": self = .banks
        case "credentials": self = .banks   // FinTS registration now lives under "Banken"
        case "merchants": self = .merchants
        case "appearance", "logos": self = .appearance
        case "documents": self = .documents
        case "security": self = .security
        case "external": self = .externalAccess
        case "updates": self = .updates
        default: return nil
        }
    }
}

/// Einstellungen › Banken. Layout and rules: `docs/BANKEN_EINSTELLUNGEN_UI.md`.
struct BankConnectionsSettings: View {
    @Environment(\.reportRedaction) private var redaction
    @Environment(AppModel.self) private var model
    @State private var showAddBank = false
    @State private var editing: BankConnection?
    @State private var syncAfterEdit: (connectionID: Int64, revision: Int)?
    @State private var confirmRemove: BankConnection?

    /// Core setting `sync.days_back`: how far the first fetch of a new login reaches back,
    /// `max` (as far as the bank delivers, #1043) or days.
    private var firstFetchPeriod: Binding<String> {
        Binding(
            get: { model.settingEntry("sync.days_back")?.value ?? "max" },
            set: { model.saveSetting("sync.days_back", $0) }
        )
    }

    var body: some View {
        Form {
            if model.demoActive {
                Section {
                    Label(model.hasOwnVault
                          ? "Sie sehen gerade Demo-Daten. Neue Bankzugänge werden in Ihrem eigenen Tresor angelegt – die App wechselt dabei automatisch dorthin."
                          : "Demo-Modus: Bankzugänge werden hier nur simuliert. Für echte Konten zuerst den eigenen Tresor öffnen.",
                          systemImage: "theatermasks")
                        .appFont(.callout)
                        .foregroundStyle(.secondary)
                    if !model.hasOwnVault {
                        Button("Eigenen Tresor öffnen") { model.showOwnVault() }
                    }
                }
            }
            Section {
                if model.connections.isEmpty {
                    Text("Noch keine Bank hinzugefügt.").foregroundStyle(.secondary)
                }
                ForEach(model.connections) { c in
                    HStack(spacing: 10) {
                        let monogramTile = RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(c.tint.opacity(0.12))
                            .overlay(Text(c.monogram).appFont(.caption, weight: .bold).foregroundStyle(c.tint).sensitive())
                            .frame(width: 30, height: 30)
                        if let domain = institutionDomainForConnection(connector: c.connector) {
                            InstitutionLogoIcon(domain: domain, size: 30) { monogramTile }
                        } else {
                            monogramTile
                        }
                        VStack(alignment: .leading, spacing: 1) {
                            Text(c.displayName).fontWeight(ViewLayout.rowTitleWeight).sensitive()
                            Text(protocolName(c.connector) + (c.loginName.isEmpty ? "" : " · \(redaction.masking(c.loginName))"))
                                .appFont(.caption).foregroundStyle(.secondary)
                            #if os(iOS)
                            // the name gets the width: three buttons sit at the trailing edge, so on a phone the time goes below it
                            if let t = c.lastSyncUnix {
                                Text(Date(timeIntervalSince1970: TimeInterval(t)), style: .relative)
                                    .appFont(.caption).foregroundStyle(.secondary)
                            }
                            #endif
                        }
                        Spacer()
                        #if os(macOS)
                        if let t = c.lastSyncUnix {
                            Text(Date(timeIntervalSince1970: TimeInterval(t)), style: .relative)
                                .appFont(.caption).foregroundStyle(.secondary)
                        }
                        #endif
                        Button { editing = c } label: { Image(systemName: "slider.horizontal.3") }
                            .buttonStyle(.borderless)
                            .help("Bearbeiten / Details")
                            .accessibilityLabel("Bearbeiten / Details")
                        Button { model.requestFullSync(c) } label: { Image(systemName: "arrow.triangle.2.circlepath") }
                            .buttonStyle(.borderless)
                            .help(model.bankingGate(for: c)?.message ?? String(localized: "Jetzt abrufen"))
                            .accessibilityLabel("Jetzt abrufen")
                            .accessibilityHint(Text(verbatim: model.bankingGate(for: c)?.message ?? ""))
                            .disabled(model.bankingGate(for: c) != nil)
                        Button(role: .destructive) { confirmRemove = c } label: { Label("Bankzugang entfernen …", systemImage: "trash") }
                            .labelStyle(.iconOnly)
                            .buttonStyle(.borderless)
                            .help("Bankzugang entfernen …")
                    }
                    .contentShape(Rectangle())
                    .onTapGesture { editing = c }
                }
            } header: { Text("Verbundene Banken").appSectionHeader() }
            Section {
                SettingsInfoLabel("Bank suchen und hinzufügen …", help: Text("Suche nach Bankname, BLZ oder IBAN: FinTS-Banken, Banken mit eigener API (bunq, comdirect, Trade Republic, PayPal) und PSD2-Banken (N26, Revolut, C24 …).")) {
                    Button { showAddBank = true } label: {
                        Label("Bank suchen und hinzufügen …", systemImage: "magnifyingglass")
                    }
                    .buttonStyle(.borderless)
                }
            } header: { Text("Bank hinzufügen").appSectionHeader() }
            Section {
                SettingsInfoRow("Zeitraum beim ersten Abruf", help: Text("„Maximum“ lädt so weit zurück, wie die Bank es erlaubt. Die Auswahl gilt für neue Bankzugänge.")) {
                    Picker("Zeitraum beim ersten Abruf", selection: firstFetchPeriod) {
                        Text("90 Tage").tag("90")
                        Text("1 Jahr").tag("365")
                        Text("2 Jahre").tag("730")
                        Text("Maximum").tag("max")
                        // a value set elsewhere (e.g. synced from another device) stays selectable
                        if !["90", "365", "730", "max"].contains(firstFetchPeriod.wrappedValue) {
                            Text("\(Int(firstFetchPeriod.wrappedValue) ?? 90) Tage").tag(firstFetchPeriod.wrappedValue)
                        }
                    }
                }
                Text("Für mehr als 90 Tage verlangen viele Banken eine TAN.")
                    .appFont(.caption).foregroundStyle(.secondary)
            } header: { Text("Erster Abruf").appSectionHeader() }
            fintsRegistrationSection
        }
        .formStyle(.grouped)
        .capturableSheet(isPresented: $showAddBank) {
            AddBankSheet()
                .environment(model)
        }
        .capturableSheet(item: $editing, onDismiss: {
            guard let request = syncAfterEdit else { return }
            syncAfterEdit = nil
            guard model.vaultRevision == request.revision,
                  let c = model.connections.first(where: { $0.id == request.connectionID }) else { return }
            model.requestFullSync(c)
        }) { c in
            ConnectionEditSheet(connection: c, onSyncAfterDismiss: { id, revision in
                syncAfterEdit = (id, revision)
            })
            .environment(model)
        }
        .confirmRemoveConnection($confirmRemove)
        .task {
            // --demo-settings banks:edit / banks:add (screenshots)
            switch model.demoSettingsSheet {
            case "edit": editing = model.connections.first
            case "select": editing = model.connections.last
            case "add": showAddBank = true
            case "remove": confirmRemove = model.connections.first
            default: break
            }
            model.demoSettingsSheet = nil
        }
    }

    /// Which FinTS product registration is used for all FinTS banks. The server
    /// address and the keys of the other connectors are edited per bank
    /// (sheet "Bearbeiten / Details").
    @ViewBuilder private var fintsRegistrationSection: some View {
        Section {
            if model.fintsBuiltinAvailable {
                Label("Offizielle FinTS-Produktregistrierung von GiroCrab aktiv", systemImage: "checkmark.seal.fill")
                    .appFont(.callout)
                    .foregroundStyle(.secondary)
            } else {
                Label("Diese App-Version enthält keine FinTS-Registrierung. Für echte FinTS-Abrufe brauchen Sie eine eigene Registrierungsnummer.",
                      systemImage: "exclamationmark.triangle")
                    .appFont(.callout)
                    .foregroundStyle(Theme.warning)
                // Own product ID is only needed in self-built / developer binaries without embedded ID (#1092).
                OwnProductIDField()
            }
        } header: {
            SettingsInfoLabel("FinTS-Registrierung",
                            help: Text("Eigene API-Zugänge, etwa für comdirect oder PayPal, richten Sie beim jeweiligen Bankzugang ein. Zugangsdaten liegen verschlüsselt im Tresor.")) {
                Text("FinTS-Registrierung").appSectionHeader()
            }
        }
    }

    private func protocolName(_ k: ConnectorKind) -> String {
        bankCatalog().first { $0.kind == k }?.protocol ?? ""
    }
}

/// Logos from the internet (GitHub #33), a section of Einstellungen › Darstellung: one provider for the
/// logos of merchants (bookings), banks and brokers (sidebar, bank connections). Layout and rules:
/// `docs/LOGOS_UI.md`. Needs an open vault.
struct LogoSettingsSection: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Section {
            SettingsInfoRow("Logos aus dem Internet laden", help: Text("Der Anbieter liefert Logos für Händler, Banken und Wertpapiere. Er erhält nur die Website-Domain. Ohne Anbieter nutzt GiroCrab eingebaute Logos, Initialen oder Symbole.")) {
                Picker("Logos aus dem Internet laden", selection: Binding(
                    get: { model.logoProvider },
                    // `logoProvider` follows once the core has stored it: the core gates
                    // cached logos on the same setting, so an earlier switch would load nothing (#422).
                    set: { model.saveSettingInBackground("merchants.online_logos", $0) }
                )) {
                    Text("Aus").tag("off")
                    Text("DuckDuckGo").tag("duckduckgo")
                    Text("Google").tag("google")
                }
            }
            Toggle("Bank-Logos in der Seitenleiste", isOn: Binding(
                get: { model.settings.first { $0.key == "logos.accounts" }?.value != "0" },
                set: { model.saveSettingInBackground("logos.accounts", $0 ? "1" : "0") }
            ))
            .disabled(!model.onlineLogos)
            Toggle("Logos in der Depotansicht", isOn: Binding(
                get: { model.settings.first { $0.key == "logos.positions" }?.value != "0" },
                set: { model.saveSettingInBackground("logos.positions", $0 ? "1" : "0") }
            ))
            .disabled(!model.onlineLogos)
            Button("Logo-Cache leeren") { model.clearLogoCache() }
        } header: {
            Text("Logos").appSectionHeader()
        }
        .disabled(!model.isUnlocked)
    }
}

#if os(macOS)
/// Automatic copy of all documents (statements, receipts, Postbox) into a
/// folder, e.g. in iCloud Drive (GitHub #57).
struct DocumentFolderSettings: View {
    @Environment(AppModel.self) private var model
    @State private var choosing = false

    var body: some View {
        Form {
            Section {
                SettingsInfoRow("Dokumente automatisch in einen Ordner sichern",
                                help: Text("Nach einem Abruf kopiert GiroCrab Belege, Kontoauszüge und Postbox-Dokumente nach Konto und Jahr sortiert. Vorhandene Dateien bleiben erhalten.")) {
                    Toggle("Dokumente automatisch in einen Ordner sichern", isOn: Binding(
                        get: { model.documentMirrorPath != nil },
                        set: { on in
                            if !on { model.setDocumentMirror(nil) }
                            else if let url = AppModel.suggestedMirrorURL { model.setDocumentMirror(url) }
                            else { choosing = true }
                        }
                    ))
                }
                if let path = model.documentMirrorPath {
                    LabeledContent("Ordner") {
                        HStack {
                            Text(ICloudFolderMigration.readablePath(path))
                                .lineLimit(1)
                                .truncationMode(.middle)
                                .sensitive() // the path names the user
                                .help(path)
                            Button("Ändern …") { choosing = true }
                            Button("Im Finder zeigen") {
                                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
                            }
                        }
                    }
                    LabeledContent("Status") {
                        HStack {
                            Text(model.documentMirrorStatus ?? "–").foregroundStyle(.secondary)
                            Button("Jetzt sichern") { model.mirrorDocumentsIfEnabled() }
                        }
                    }
                }
                Label("PDF-Kopien sind unverschlüsselt, auch in iCloud Drive.", systemImage: "exclamationmark.triangle")
                    .appFont(.caption)
                    .foregroundStyle(Theme.warning)
            } header: { Text("Dokumentenordner").appSectionHeader() }
        }
        .formStyle(.grouped)
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.folder]) { result in
            if case .success(let url) = result { model.setDocumentMirror(url) }
        }
    }
}
#endif

struct SecuritySettings: View {
    @Environment(AppModel.self) private var model
    @State private var requireBiometrics = VaultKeyManager.shared.requireBiometrics
    /// Read once per vault: the core call takes the vault mutex, so not in `body`.
    @State private var vaultPath = "–"
    /// iOS/iPadOS: the file name only. The sandbox path is long, changes with every
    /// install and tells the user nothing; macOS shows where the file lies.
    private var vaultFileLabel: String {
        #if os(iOS)
        vaultPath == "–" ? vaultPath : URL(fileURLWithPath: vaultPath).lastPathComponent
        #else
        vaultPath
        #endif
    }
    @State private var confirmReset = false
    @Binding var showKeySheet: Bool

    /// What stays on the device. Names the one exception for PINs, off by default.
    static var privacyNote: String {
        String(localized: "GiroCrab verbindet sich direkt von diesem Gerät mit Ihren Banken. Es gibt keinen GiroCrab-Server und kein Tracking. Nur wenn Sie den Abgleich oben einschalten, liegt der verschlüsselte Tresor in dem Ordner, den Sie dafür wählen (iCloud Drive oder ein eigener Ordner). TANs liegen nur für einen Abruf im Speicher und werden danach gelöscht. PINs ebenso, außer Sie schalten beim Zugang „PIN im Tresor speichern“ ein: Dann liegt die PIN verschlüsselt im Tresor.")
    }

    var body: some View {
        Form {
            Section {
                LabeledContent("Verschlüsselung", value: "SQLCipher 4 (AES-256)")
                LabeledContent("Hauptschlüssel", value: model.isDemo ? String(localized: "Demo-Schlüssel (Wegwerf)") : String(localized: "Schlüsselbund, geschützt durch \(VaultKeyManager.shared.biometryName)"))
                #if os(macOS)
                // `--demo-settings security:touchid` shows these rows in the demo (screenshots)
                if !model.isDemo || model.demoSettingsSheet == "touchid" {
                    Toggle("Beim Entsperren \(VaultKeyManager.shared.biometryName) verlangen", isOn: $requireBiometrics)
                        .disabled(model.isDemo || !model.isUnlocked)
                        .onChange(of: requireBiometrics) { _, on in
                            // the demo (screenshot rows) never changes the real key protection
                            guard !model.isDemo, on != VaultKeyManager.shared.requireBiometrics else { return }
                            Task {
                                do { try await VaultKeyManager.shared.setRequireBiometrics(on) }
                                catch {
                                    requireBiometrics = VaultKeyManager.shared.requireBiometrics
                                    model.toast = error.localizedDescription
                                }
                            }
                        }
                    // read-only in the demo: these are the real device settings
                    if requireBiometrics { MacAutoLockRows().disabled(model.isDemo || !model.isUnlocked) }
                }
                #endif
                LabeledContent("Datei") { Text(vaultFileLabel).sensitive() } // the path names the user
                    .textSelection(.enabled)
                LabeledContent("Version", value: AppVersionDisplay.current(core: coreVersion()))
                    .textSelection(.enabled)
            } header: { Text("Tresor").appSectionHeader() }
            if model.hasOwnVault { VaultBackupSection() }
            SyncFolderSection(showKeySheet: $showKeySheet)
            BankingPolicySection()
            Section {
                Text(Self.privacyNote)
                    .appFont(.callout).foregroundStyle(.secondary)
            } header: { Text("Datenschutz").appSectionHeader() }
            if model.hasOwnVault && !model.isDemo {
                Section {
                    Button("Jetzt sperren", systemImage: "lock.fill") { model.lock() }
                }
            }
            Section {
                Button("App zurücksetzen …", systemImage: "trash", role: .destructive) { confirmReset = true }
                    .disabled(model.isResettingApp)
                Text("Löscht Tresor, Schlüssel, Einstellungen und Zwischenspeicher auf diesem Gerät und beginnt neu. Das lässt sich nicht rückgängig machen.")
                    .appFont(.callout).foregroundStyle(.secondary)
            } header: { Text("Zurücksetzen").appSectionHeader() }
        }
        .formStyle(.grouped)
        // Present from the stable Form, not a Section that iOS distributes
        // across its rows. Otherwise opening this nested sheet can tear down
        // the Settings sheet as well (#768).
        .capturableSheet(isPresented: $showKeySheet) {
            KeyPasteSheet().environment(model)
        }
        .vaultBackupPresenter()
        .task(id: model.isDemo) { vaultPath = model.vaultFilePath ?? "–" }
        // the choice is stored with the key and known only after the first unlock
        .onChange(of: model.isUnlocked) { requireBiometrics = VaultKeyManager.shared.requireBiometrics }
        .confirmationDialog("GiroCrab zurücksetzen?", isPresented: $confirmReset, titleVisibility: .visible) {
            Button("Alles löschen", role: .destructive) { Task { await model.resetApp() } }
            Button("Abbrechen", role: .cancel) {}
        } message: {
            Text("Der Tresor mit allen Konten und Buchungen, der Tresor-Schlüssel (auch im iCloud-Schlüsselbund und damit auf Ihren anderen Geräten, z. B. am Mac: dort angelegte Tresore und iCloud-Drive-Sicherungen sind dann nicht mehr lesbar), Ihr Enable-Banking-Zugang und alle Einstellungen werden gelöscht. Ohne eigenes Backup sind die Daten verloren. Zugriffe bei Ihren Banken und Dokumente in Ihrem Dokumentenordner bleiben bestehen. Zur Bestätigung werden Sie nach \(VaultKeyManager.shared.biometryName) oder Ihrem Gerätecode gefragt.")
        }
    }
}

#if os(macOS)
/// Einstellungen › Sicherheit › Tresor, below "Beim Entsperren Touch ID verlangen" (only while
/// that is on): lock when the main window goes into the Dock or the app is hidden, and after a time
/// without input (`MacAutoLock`).
struct MacAutoLockRows: View {
    @AppStorage(MacAutoLock.onMinimizeKey, store: AppDefaults.store) private var lockOnMinimize = false
    @AppStorage(MacAutoLock.idleKey, store: AppDefaults.store) private var lockWhenIdle = false
    @AppStorage(MacAutoLock.idleMinutesKey, store: AppDefaults.store) private var idleMinutes = MacAutoLock.defaultIdleMinutes
    @Environment(\.textScale) private var textScale

    var body: some View {
        Toggle("Sperren beim Ablegen im Dock", isOn: $lockOnMinimize)
            .toggleStyle(.checkbox)
            .help("Sperrt, sobald das Hauptfenster im Dock abgelegt (⌘M) oder GiroCrab ausgeblendet wird (⌘H).")
        Toggle(isOn: $lockWhenIdle) {
            HStack(spacing: 6) {
                Text("Sperren nach")
                TextField("Minuten", value: minutes, format: .number)
                    .labelsHidden()
                    .multilineTextAlignment(.trailing)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 52 * textScale)
                    .disabled(!lockWhenIdle)
                Stepper("Minuten", value: minutes, in: MacAutoLock.idleMinutesRange)
                    .labelsHidden()
                    .disabled(!lockWhenIdle)
                Text("Minuten Inaktivität")
            }
        }
        .toggleStyle(.checkbox)
    }

    /// The stored minutes, kept inside `MacAutoLock.idleMinutesRange`.
    private var minutes: Binding<Int> {
        Binding(
            get: { MacAutoLock.idleMinutes(in: AppDefaults.store) },
            set: { idleMinutes = min(max($0, MacAutoLock.idleMinutesRange.lowerBound), MacAutoLock.idleMinutesRange.upperBound) }
        )
    }
}

/// Einstellungen › Updates (nur im Developer-ID-Build mit Sparkle; im App-Store-
/// oder Xcode-Build ist kein Updater registriert und der Tab fehlt). Bedienbar
/// auch ohne geöffneten Tresor.
///
/// Die Kanäle Beta und Nightly sind bewusst versteckt: Die Auswahl erscheint
/// erst, wenn bei geöffnetem Tab die Wahltaste (⌥) gedrückt wird, und bleibt
/// dann sichtbar, bis die Einstellungen geschlossen werden – oder immer, wenn
/// schon ein Vorabkanal aktiv ist, damit man ihn jederzeit verlassen kann. Der
/// Wechsel in einen weniger stabilen Kanal muss bestätigt werden; „Abbrechen“
/// ist dabei die Standardtaste (HIG: riskante Aktion nie als Default).
struct UpdateSettings: View {
    @Bindable private var updates = AppUpdates.shared
    @State private var channelRevealed = NSEvent.modifierFlags.contains(.option)
    @State private var flagsMonitor: Any?
    @State private var pendingChannel: AppUpdateChannel?

    private var showsChannelPicker: Bool {
        channelRevealed || updates.channel != .stable
    }

    var body: some View {
        Form {
            if updates.isAvailable {
                softwareUpdateSections
            } else {
                Section {
                    Text("In diesem Build ist die Update-Suche nicht verfügbar.")
                        .foregroundStyle(.secondary)
                }
            }
            AnnouncementsSettingsSection()
        }
        .formStyle(.grouped)
        .alert(
            pendingChannel == .nightly ? "Nightly-Builds erhalten?" : "Beta-Versionen erhalten?",
            isPresented: Binding(get: { pendingChannel != nil }, set: { if !$0 { pendingChannel = nil } }),
            presenting: pendingChannel
        ) { channel in
            Button(channel == .nightly ? "Nightly-Builds aktivieren" : "Beta-Versionen aktivieren", role: .destructive) {
                updates.setChannel(channel)
            }
            Button("Abbrechen", role: .cancel) {}
                .keyboardShortcut(.defaultAction)
        } message: { channel in
            if channel == .nightly {
                Text("Nightly-Builds entstehen aus dem aktuellen Entwicklungsstand und sind nicht getestet. Sie können Fehler enthalten oder Ihre Daten so verändern, dass ältere Versionen sie nicht mehr lesen können. Legen Sie vorher eine Sicherung Ihres Tresors an.")
            } else {
                Text("Beta-Versionen sind Vorabversionen zum Testen. Sie können Fehler enthalten oder Ihre Daten so verändern, dass ältere Versionen sie nicht mehr lesen können. Legen Sie vorher eine Sicherung Ihres Tresors an.")
            }
        }
        .onAppear {
            flagsMonitor = NSEvent.addLocalMonitorForEvents(matching: .flagsChanged) { event in
                if event.modifierFlags.contains(.option) { channelRevealed = true }
                return event
            }
        }
        .onDisappear {
            if let flagsMonitor { NSEvent.removeMonitor(flagsMonitor) }
            flagsMonitor = nil
            channelRevealed = false
        }
    }

    @ViewBuilder private var softwareUpdateSections: some View {
        Section {
            Toggle("Automatisch nach Updates suchen", isOn: $updates.automaticallyChecksForUpdates)
            Toggle("Updates automatisch laden und installieren", isOn: $updates.automaticallyDownloadsUpdates)
                .disabled(!updates.automaticallyChecksForUpdates || !updates.allowsAutomaticUpdates)
        }
        Section {
            if showsChannelPicker {
                Picker(selection: Binding(
                    get: { updates.channel },
                    set: { new in
                        if new.risk > updates.channel.risk { pendingChannel = new } else { updates.setChannel(new) }
                    }
                )) {
                    Text("Stabil").tag(AppUpdateChannel.stable)
                    Text("Beta").tag(AppUpdateChannel.beta)
                    Text("Nightly").tag(AppUpdateChannel.nightly)
                } label: {
                    if updates.channel == .stable {
                        Text("Update-Kanal")
                    } else {
                        Label("Update-Kanal", systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(Theme.warning)
                    }
                }
            }
            LabeledContent("Zuletzt gesucht") {
                if let date = updates.lastUpdateCheckDate {
                    Text(date, format: .relative(presentation: .named))
                } else {
                    Text("Noch nie")
                }
            }
            Button("Nach Updates suchen …") { updates.checkForUpdates() }
                .disabled(!updates.canCheckForUpdates)
        } footer: {
            Group { switch updates.channel {
            case .stable:
                Text("Updates werden nur installiert, wenn sie mit dem GiroCrab-Schlüssel signiert und von Apple notarisiert sind.")
            case .beta:
                Text("Beta-Versionen sind Vorabversionen zum Testen. Neuere stabile Versionen erhalten Sie weiterhin. Ein Wechsel zurück installiert keine ältere Version.")
            case .nightly:
                Text("Nightly-Builds sind ungetestete Entwicklungsstände. Neuere Beta- und stabile Versionen erhalten Sie weiterhin. Ein Wechsel zurück installiert keine ältere Version.")
            } }
            .leadingFooter()
        }
    }
}
#endif

/// Kompakter Sync über einen Ordner (nur die verschlüsselte Tresordatei): iCloud Drive oder
/// ein Ordner eigener Wahl, den ein anderes Programm verteilt (Syncthing, Nextcloud, WebDAV, #2024).
struct SyncFolderSection: View {
    @Environment(AppModel.self) private var model
    @State private var sync = CloudSyncManager.shared
    @State private var picking = false
    @State private var pendingFolder: URL?
    @State private var wrongFolderHint: String?
    @State private var officialFolderPicked = false
    @State private var keychainSync = VaultKeyManager.shared.syncViaICloudKeychain
    @Binding var showKeySheet: Bool
    /// When the copied key leaves the clipboard; the button counts down to it (#909).
    @State private var keyCopiedUntil: Date?
    @State private var confirmKeyCopy = false
    /// Shown in the section: a toast would land in the main window, behind Settings on macOS.
    @State private var keyCopyError: String?

    @ViewBuilder private var keychainTradeOff: some View {
        if let text = KeychainSyncNote.tradeOff(available: VaultKeyManager.canShareViaICloudKeychain,
                                                shared: keychainSync, syncEnabled: sync.isEnabled) {
            Text(text).appFont(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    var body: some View {
        Section {
            Toggle("Tresor zwischen Geräten abgleichen", isOn: Bindable(sync).isEnabled)
                .onChange(of: sync.isEnabled) { _, on in
                    guard on else { return }
                    Task {
                        // Share the vault key via iCloud Keychain (not as a file in iCloud Drive).
                        if !keychainSync {
                            if (try? await VaultKeyManager.shared.setICloudKeychainSync(true)) != nil { keychainSync = true }
                        }
                        model.syncNow()
                    }
                }
            Text("Der verschlüsselte Tresor liegt in einem Ordner: in Ihrer iCloud Drive oder in einem Ordner Ihrer Wahl.")
                .appFont(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            // before the switch is turned: it shares the key as well (#1798)
            if !sync.isEnabled { keychainTradeOff }
            if sync.isEnabled {
                LabeledContent("Ordner") { Text(sync.folderName ?? "iCloud Drive / GiroCrab").sensitive() }
                if sync.folderChosen {
                    Text("Den Dateitransport übernimmt das Programm, das diesen Ordner abgleicht – zum Beispiel Syncthing, der Nextcloud-Desktop oder ein WebDAV-Mount.")
                        .appFont(.caption).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if sync.folderNotice {
                    Text("Der Ordner „GiroCrab“ in iCloud Drive enthält bereits andere Dateien. Ihre bisherigen Daten bleiben unverändert im bisherigen Ordner und werden dort weiter synchronisiert.")
                        .appFont(.caption).foregroundStyle(Theme.warning)
                }
                if sync.legacyFolderWritten {
                    Text("Ein anderes Gerät nutzt noch eine ältere GiroCrab-Version und schreibt in den alten Ordner. Bitte alle Geräte aktualisieren.")
                        .appFont(.caption).foregroundStyle(Theme.warning)
                }
                if sync.folderBothVaults {
                    Text("Der bisherige Ordner und der Ordner „GiroCrab“ in iCloud Drive enthalten beide einen Tresor. GiroCrab wechselt nicht automatisch und nutzt weiter den bisherigen Ordner. Bitte prüfen Sie, welcher Tresor aktuell ist, bevor Sie Daten zusammenführen.")
                        .appFont(.caption).foregroundStyle(Theme.warning)
                }
                if sync.repickFolderHint {
                    Label("Die Daten wurden in den Ordner „GiroCrab“ in iCloud Drive verschoben. Bitte wechseln Sie über „Ordner wählen …“ zu diesem Ordner, damit alle Geräte denselben Ordner nutzen.", systemImage: "exclamationmark.triangle.fill")
                        .appFont(.callout).foregroundStyle(Theme.warning)
                }
                if sync.location == .folder {
                    #if os(iOS)
                    FolderPickHint()
                    #endif
                    HStack {
                        Button("Ordner wählen …", systemImage: "folder.badge.gearshape") { picking = true }
                        #if os(macOS)
                        Button("Im Finder zeigen", systemImage: "folder") { revealFolder() }
                        #endif
                    }
                    if sync.folderChosen && sync.containerAvailable {
                        Button("Wieder über iCloud synchronisieren", systemImage: "icloud") {
                            sync.useContainerAgain(); model.syncNow()
                        }
                    }
                } else {
                    // The app's own container is invisible in iCloud Drive: a device
                    // without one (e.g. a Mac) syncs via the folder "GiroCrab" instead (#484).
                    Text("Nutzt ein anderes Gerät (etwa die Mac-App) den Ordner „GiroCrab“ in iCloud Drive, wählen Sie diesen Ordner, damit beide denselben Tresor sehen.")
                        .appFont(.caption).foregroundStyle(.secondary)
                    #if os(iOS)
                    FolderPickHint()
                    #endif
                    Button("Ordner wählen …", systemImage: "folder.badge.gearshape") { picking = true }
                }
                Button(sync.isSyncing ? LocalizedStringKey("Synchronisiere …") : LocalizedStringKey("Jetzt synchronisieren"), systemImage: "arrow.triangle.2.circlepath") {
                    model.syncNow()
                }
                .disabled(sync.isSyncing || !model.hasOwnVault)
                if sync.isSyncing { ProgressView().controlSize(.small) }
                if let d = sync.lastSync {
                    LabeledContent("Letzter Sync", value: d.formatted(date: .abbreviated, time: .shortened))
                }
                if let s = sync.lastStats { Text(s).appFont(.caption).foregroundStyle(.secondary) }
                if let e = sync.lastError { Text(e).appFont(.caption).foregroundStyle(Theme.negative) }
                #if os(macOS)
                // „Ordner wählen …“ above grants access as well, without the system settings.
                if sync.folderAccessDenied {
                    Button("Systemeinstellungen öffnen", systemImage: "gearshape") { openFilesAndFoldersSettings() }
                }
                #endif
                Toggle("Tresor-Schlüssel über iCloud-Schlüsselbund teilen", isOn: $keychainSync)
                    .onChange(of: keychainSync) { _, on in
                        guard on != VaultKeyManager.shared.syncViaICloudKeychain else { return }
                        Task {
                            do { try await VaultKeyManager.shared.setICloudKeychainSync(on) }
                            catch { keychainSync = VaultKeyManager.shared.syncViaICloudKeychain; model.toast = error.localizedDescription }
                        }
                    }
                    // without the entitlement it could only fail (#909); switching off always works
                    .disabled(!VaultKeyManager.canShareViaICloudKeychain && !keychainSync)
                if let note = KeychainSyncNote.text(available: VaultKeyManager.canShareViaICloudKeychain) {
                    Text(note).appFont(.caption).foregroundStyle(.secondary)
                }
                if sync.folderChosen {
                    Text("Der iCloud-Schlüsselbund teilt den Schlüssel unabhängig vom Ordner, solange der Schalter oben an ist. Ist er aus – oder nutzt das andere Gerät einen anderen Apple Account –, übertragen Sie den Schlüssel einmalig mit „Tresor-Schlüssel kopieren“ und „Schlüssel einfügen …“; das läuft über die geteilte Zwischenablage und braucht denselben Apple Account.")
                        .appFont(.caption).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                keychainTradeOff
                HStack {
                    Button {
                        confirmKeyCopy = true
                    } label: {
                        // ticks every second while the key is on the clipboard, then offers copying again
                        TimelineView(.periodic(from: .now, by: 1)) { tick in
                            Label(KeyCopyCountdown.title(secondsLeft: KeyCopyCountdown.secondsLeft(until: keyCopiedUntil, now: tick.date)),
                                  systemImage: "key")
                                .monospacedDigit()
                        }
                    }
                    .disabled(!model.isUnlocked)
                    .confirmationDialog("Tresor-Schlüssel kopieren?", isPresented: $confirmKeyCopy, titleVisibility: .visible) {
                        Button("Schlüssel kopieren") {
                            Task {
                                // keychain failures show in the section; a cancelled unlock stays silent
                                keyCopyError = nil
                                do {
                                    VaultKeyManager.copyKeyToPasteboard(try await VaultKeyManager.shared.exportKeyBase64())
                                    keyCopiedUntil = Date().addingTimeInterval(VaultKeyManager.keyClipboardLifetime)
                                } catch VaultKeyManager.KeyError.cancelled {
                                } catch {
                                    keyCopyError = describe(error)
                                }
                            }
                        }
                        Button("Abbrechen", role: .cancel) {}
                    } message: {
                        Text("Der Schlüssel entschlüsselt Ihren gesamten Tresor. Er liegt 60 Sekunden in der Zwischenablage, nicht als Text. Über die geteilte Zwischenablage (Handoff, gleicher Apple Account) übernehmen Sie ihn auf dem anderen Gerät mit „Schlüssel einfügen …“ › „Aus Zwischenablage einfügen“; danach wird er dort aus der Zwischenablage gelöscht.")
                    }
                    Button("Schlüssel einfügen …", systemImage: "square.and.pencil") { showKeySheet = true }
                        .disabled(!model.isUnlocked && !model.isMissingKeyRecoveryAllowed)
                }
                #if os(iOS)
                // Two plain buttons in one Form row: iOS fires both on every tap, so
                // "Tresor-Schlüssel kopieren" opened the paste sheet too (#909).
                .buttonStyle(.borderless)
                #endif
                if let keyCopyError {
                    Label(keyCopyError, systemImage: "exclamationmark.triangle.fill")
                        .appFont(.caption).foregroundStyle(Theme.negative)
                }
                if sync.keyMismatch {
                    Label("Der Tresor im Ordner nutzt einen anderen Schlüssel. Fügen Sie den Schlüssel von Ihrem anderen Gerät ein.", systemImage: "exclamationmark.triangle.fill")
                        .appFont(.caption).foregroundStyle(Theme.warning)
                }
            }
            Text("Synchronisiert Ihren verschlüsselten Tresor über einen Ordner: iCloud Drive oder einen Ordner Ihrer Wahl. Der Schlüssel liegt nie im Ordner: Er wird über den iCloud-Schlüsselbund geteilt oder einmalig auf dem zweiten Gerät eingefügt.")
                .appFont(.caption).foregroundStyle(.secondary)
        } header: { Text("Abgleich zwischen Geräten").appSectionHeader() }
        .onChange(of: sync.keyMismatch) { _, bad in if bad { showKeySheet = true } }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.folder]) { r in
            if case .success(let url) = r {
                Task {
                    switch await ICloudFolderMigration.inspectPicked(url) {
                    case .subfolder(let sub): wrongFolderHint = sub
                    case .officialApp: officialFolderPicked = true
                    case .empty: pendingFolder = url
                    case .found: do { try sync.setFolder(url, chosen: true); model.syncNow() } catch { }
                    }
                }
            }
        }
        .alert("Tresor liegt in einem Unterordner", isPresented: Binding(get: { wrongFolderHint != nil }, set: { if !$0 { wrongFolderHint = nil } })) {
            Button("OK", role: .cancel) { wrongFolderHint = nil }
        } message: {
            Text("Der gewählte Ordner enthält einen Unterordner „\(wrongFolderHint ?? "GiroCrab")“ mit Ihrem Tresor. Wählen Sie bitte genau diesen Unterordner aus, damit kein neuer Tresor angelegt wird.")
        }
        .alert("Ordner der offiziellen App", isPresented: $officialFolderPicked) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(verbatim: KeyAdoptionState.pickedFolderMessage(.officialApp) ?? "")
        }
        // the alert holds the folder itself, so the text never shows empty quotes while it closes
        .alert("Neuen Tresor in diesem Ordner anlegen?", isPresented: Binding(get: { pendingFolder != nil }, set: { if !$0 { pendingFolder = nil } }), presenting: pendingFolder) { url in
            Button("Neuen Tresor anlegen") {
                do { try sync.setFolder(url, chosen: true); model.syncNow() } catch { }
                pendingFolder = nil
            }
            Button("Abbrechen", role: .cancel) { pendingFolder = nil }
        } message: { url in
            // say where (#909): when the picker jumps back, the user can't tell where the vault would land
            Text("Der gewählte Ordner „\(ICloudFolderMigration.readablePath(url.path))“ enthält noch keinen GiroCrab-Tresor. Dort wird ein neuer Tresor angelegt. Erwarten Sie Ihre Daten in einem anderen Ordner, brechen Sie ab und wählen Sie diesen.")
        }
        #if os(macOS)
        .fileDialogDefaultDirectory(Self.syncFolderOrCloudDocs)
        #endif
    }

    #if os(macOS)
    private static var cloudDocs: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Mobile Documents/com~apple~CloudDocs", isDirectory: true)
    }

    /// The sync folder in iCloud Drive ("GiroCrab"), or nil before it exists.
    private static var syncFolder: URL? {
        let url = ICloudFolderMigration.resolve(cloudDocs: cloudDocs, create: false, migratedByThisApp: CloudSyncManager.migratedByThisApp).url
        return FileManager.default.fileExists(atPath: url.path) ? url : nil
    }

    /// „Ordner wählen …“ opens inside the sync folder: „Öffnen“ alone picks it.
    private static var syncFolderOrCloudDocs: URL { syncFolder ?? cloudDocs }

    private func revealFolder() {
        if let url = Self.syncFolder {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        } else {
            NSWorkspace.shared.open(Self.cloudDocs)
        }
    }

    /// Datenschutz & Sicherheit › Dateien und Ordner.
    private func openFilesAndFoldersSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders") {
            NSWorkspace.shared.open(url)
        }
    }
    #endif
}

#if os(iOS)
/// How to pick the sync folder: the picker takes folders only and greys out the vault files
/// in it, which looks as if nothing could be chosen (#3957).
private struct FolderPickHint: View {
    var body: some View {
        Text("In der Ordnerauswahl: Öffnen Sie den Ordner (meist „\(AppVariant.folderName)“ in iCloud Drive) und tippen Sie oben rechts auf „Öffnen“. Die Dateien darin sind ausgegraut, das ist normal.")
            .appFont(.caption).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}
#endif

/// Fallback when the iCloud snapshot uses another key: paste the vault key
/// copied from the first device ("Tresor-Schlüssel kopieren").
struct KeyPasteSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var picking = false

    private var valid: Bool { (try? VaultKeyManager.parseKey(text)) != nil }
    private var working: Bool { model.keyAdoption == .working }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Tresor-Schlüssel einfügen").appFont(.headline)
            Text("Kopieren Sie den Schlüssel auf Ihrem anderen Gerät (Einstellungen › Sicherheit › Abgleich zwischen Geräten › „Tresor-Schlüssel kopieren“) und fügen Sie ihn hier ein. Er wird im Schlüsselbund gespeichert, nie im Ordner.")
                .appFont(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            SecureField("Schlüssel (Base64 oder Hex)", text: $text)
                .textFieldStyle(.roundedBorder)
                .autocorrectionDisabled()
                .sensitive()
                .disabled(working)
            Button("Aus Zwischenablage einfügen", systemImage: "doc.on.clipboard") {
                if let k = VaultKeyManager.keyFromPasteboard() { text = k }
            }
            .disabled(working)
            if case .failed(let message) = model.keyAdoption {
                Label(message, systemImage: "exclamationmark.triangle.fill")
                    .appFont(.caption).foregroundStyle(Theme.negative)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if case .notFound(let message, let searched) = model.keyAdoption {
                // The other device may sync via a folder in iCloud Drive (#1503).
                Label(message, systemImage: "exclamationmark.triangle.fill")
                    .appFont(.caption).foregroundStyle(Theme.warning)
                    .fixedSize(horizontal: false, vertical: true)
                if let searched {
                    LabeledContent("Gesucht in") { Text(searched).sensitive() }
                        .appFont(.caption)
                }
            }
            if model.keyAdoption.offersFolderPick {
                #if os(iOS)
                FolderPickHint()
                #endif
                Button("Ordner wählen …", systemImage: "folder.badge.gearshape") { picking = true }
                    .disabled(!valid)
            }
            HStack {
                Button("Abbrechen", role: .cancel) { model.cancelKeyAdoption(); dismiss() }.keyboardShortcut(.cancelAction)
                Spacer()
                if working { ProgressView().controlSize(.small) }
                Button("Übernehmen") { model.adoptSyncKey(text) }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(!valid || working)
            }
        }
        .padding(24)
        .macFrame(minWidth: 420)
        .interactiveDismissDisabled(working)
        .onAppear { model.keyAdoption = .idle }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.folder]) { r in
            if case .success(let url) = r { model.adoptSyncKey(text, folder: url) }
        }
        .onChange(of: model.keyAdoption) { _, state in
            if state == .done { text = ""; dismiss() }
        }
    }
}

private extension View {
    /// macOS: each Settings tab has its own size and the window follows it
    /// (HIG: no large empty panes); iOS: the sheet decides.
    func settingsPane(height: CGFloat) -> some View {
        // Own row under the pane: a grouped Form scrolls beneath a safe-area inset.
        let pane = VStack(spacing: 0) {
            self
            AppVersionFooter()
        }
        #if os(macOS)
        // wider with larger text (#343); the panes scroll, so the height stays
        return pane.modifier(SettingsPaneFrame(height: height))
        #else
        return pane
        #endif
    }
}


#if os(macOS)
private struct SettingsPaneFrame: ViewModifier {
    @Environment(\.textScale) private var scale
    let height: CGFloat

    private var clampedHeight: CGFloat {
        let visible = NSScreen.main?.visibleFrame.height ?? 900
        // Leave room for the macOS window title bar and tab toolbar so the footer is never clipped.
        return max(360, min(height, visible - 110))
    }

    func body(content: Content) -> some View {
        content.frame(width: 680 * scale, height: clampedHeight)
    }
}
#endif

/// Einstellungen › Mitteilungen: one switch, on by default (quiet banner only).
struct AnnouncementsSettingsSection: View {
    @State private var center = AnnouncementCenter.shared

    var body: some View {
        Section {
            SettingsInfoRow("Mitteilungen des GiroCrab-Projekts anzeigen", help: Text("GiroCrab lädt Projektneuigkeiten ohne Tracking von GitHub. Sicherheitswarnungen bleiben auch bei ausgeschalteten Mitteilungen sichtbar.")) {
                Toggle("Mitteilungen des GiroCrab-Projekts anzeigen", isOn: $center.isEnabled)
            }
        } header: { Text("Mitteilungen").appSectionHeader() }
    }
}

/// The user's own FinTS product registration. Applies like every other setting: on Return
/// and when the field is left, no extra button. The value stays hidden (it is not shared).
struct OwnProductIDField: View {
    @Environment(AppModel.self) private var model
    @State private var text = ""
    @FocusState private var focused: Bool

    private var hasValue: Bool { model.settingEntry("fints.product_id")?.hasValue == true }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("Eigene Produktregistrierung")
                Spacer()
                SecureField("Eigene Produktregistrierung", text: $text,
                            prompt: Text(hasValue ? "Gespeichert – zum Ersetzen neu eingeben" : "Registrierungsnummer eintragen"))
                    .labelsHidden()
                    .frame(maxWidth: 340)
                    .multilineTextAlignment(.trailing)
                    .focused($focused)
                    .onSubmit(commit)
            }
            Text("Nur nötig, wenn Sie Ihre eigene Registrierung statt der von GiroCrab verwenden. Sie bleibt gespeichert, auch wenn Sie die von GiroCrab nutzen.")
                .appFont(.caption).foregroundStyle(.secondary)
            Link("Produktregistrierung bei der Deutschen Kreditwirtschaft beantragen",
                 destination: URL(string: "https://www.fints.org/de/hersteller/produktregistrierung")!)
                .appFont(.caption)
        }
        .onAppear(perform: focusIfAsked)
        .onChange(of: model.focusOwnProductID) { _, _ in focusIfAsked() }
        .onChange(of: focused) { _, isFocused in if !isFocused { commit() } }
        #if os(macOS)
        .onDisappear(perform: commit)
        #endif
    }

    /// An empty field changes nothing (the stored value is never shown or cleared by accident).
    private func commit() {
        let value = text.trimmingCharacters(in: .whitespaces)
        text = ""
        guard !value.isEmpty else { return }
        model.saveSettingInBackground("fints.product_id", value)
        model.setFintsProductIDMode("own")
    }

    /// After a rejected registration the alert sends the user here.
    private func focusIfAsked() {
        guard model.focusOwnProductID else { return }
        model.focusOwnProductID = false
        focused = true
    }
}

/// The notes on sharing the vault key via iCloud Keychain.
enum KeychainSyncNote {
    /// What sharing costs: a synchronizable keychain item cannot carry `userPresence` (#1798).
    /// Nil when it can neither be on nor be turned on in this build.
    static func tradeOff(available: Bool, shared: Bool, syncEnabled: Bool) -> String? {
        guard available || shared else { return nil }
        let cost = String(localized: "Geteilt ist der Schlüssel nicht an Touch ID, Face ID oder den Gerätecode gebunden: Eine Abfrage beim Entsperren kommt dann nur noch von GiroCrab, nicht mehr vom Schlüsselbund. Umso wichtiger ist ein gut geschützter Apple Account.")
        if syncEnabled { return cost } // below the key's own switch
        let state = shared // turning the sync off does not unshare the key
            ? String(localized: "Der Tresor-Schlüssel wird weiterhin über den iCloud-Schlüsselbund geteilt.")
            : String(localized: "Beim Einschalten wird auch der Tresor-Schlüssel über den iCloud-Schlüsselbund geteilt.")
        return state + " " + cost
    }

    /// Why the switch is off in this build (#909), or nil when it works.
    static func text(available: Bool) -> String? {
        available ? nil : String(localized: "In dieser Version nicht verfügbar. Übertragen Sie den Schlüssel mit „Tresor-Schlüssel kopieren“ und fügen Sie ihn auf dem anderen Gerät mit „Schlüssel einfügen …“ ein.")
    }
}

/// Label of "Tresor-Schlüssel kopieren": while the key is on the clipboard, how
/// long it stays there (#909; a fixed "(60 s)" stayed after the key was gone).
enum KeyCopyCountdown {
    /// Whole seconds until `until`, rounded up; nil once it has passed.
    static func secondsLeft(until: Date?, now: Date) -> Int? {
        guard let until, until > now else { return nil }
        return Int(until.timeIntervalSince(now).rounded(.up))
    }

    static func title(secondsLeft: Int?) -> String {
        guard let secondsLeft else { return String(localized: "Tresor-Schlüssel kopieren") }
        return String(localized: "Schlüssel noch \(secondsLeft) s in der Zwischenablage")
    }
}
