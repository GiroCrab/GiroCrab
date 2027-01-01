#if os(iOS)
import SwiftUI

/// A page behind a row of „Ansicht anpassen“.
enum ViewCustomizeSubpage: Hashable {
    case accountHeader, sidebar
}

/// „Ansicht anpassen“ on iPhone and iPad: one page for what the app shows, opened from ⋯ „Mehr“ and from
/// Einstellungen › Darstellung. The Mac has a window with tabs (`ViewCustomizeWindow`) for the same stored values.
/// Rules: docs/ANSICHTEN_UI.md.
struct ViewCustomizePage: View {
    @AppStorage(ViewLayout.compactHeaderKey) private var diagramHidden = false
    @AppStorage(ViewLayout.statisticsKey) private var showStatistics = true
    @AppStorage(ViewLayout.budgetsKey) private var showBudgets = true
    @AppStorage(BookingDensity.defaultsKey) private var density: BookingDensity = .standard
    @AppStorage(ViewLayout.categoryChipsKey) private var showCategoryChips = true
    @AppStorage(ViewLayout.runningBalanceKey) private var showRunningBalance = false
    @AppStorage(InspectorDetail.defaultsKey) private var detail: InspectorDetail = .advanced

    var body: some View {
        Form {
            Section {
                Toggle("Diagramm", isOn: Binding(get: { !diagramHidden }, set: { diagramHidden = !$0 }))
                SettingsInfoRow("Auswertungen", help: Text("Zeigt Kennzahlen und die Cashflow-Karte über den Buchungen. Diagramm und Budgets haben eigene Schalter.")) {
                    Toggle("Auswertungen", isOn: $showStatistics)
                }
                Toggle("Budgets", isOn: $showBudgets)
                NavigationLink("Kontokopf", value: ViewCustomizeSubpage.accountHeader)
            } header: { Text("Über der Liste").appSectionHeader() }
            Section {
                SettingsInfoRow("Buchungsdichte", help: Text("Kompakt zeigt Details nur für die gewählte Buchung. Standard kürzt den Verwendungszweck. Großzügig zeigt mehr Details pro Zeile.")) {
                    Picker("Buchungsdichte", selection: $density) {
                        ForEach(BookingDensity.allCases) { Text($0.title).appFont(.body).tag($0) }
                    }
                }
                SettingsInfoRow("Kategorie in Buchungen", help: Text("Zeigt die Kategorie in jeder Buchungszeile. Ausgeschaltet steht sie nur noch in den Details der Buchung. Im Menü eines Kontos lässt sie sich auch nur für dieses Konto ausblenden.")) {
                    Toggle("Kategorie in Buchungen", isOn: $showCategoryChips)
                }
                SettingsInfoRow("Saldo", help: Text("Zeigt den Saldo nach jeder Buchung und zum Tagesende. Bei mehreren Konten werden Euro-Konten ohne Depots und Darlehen summiert. Die Reihenfolge am selben Tag kann vom Kontoauszug abweichen.")) {
                    Toggle("Saldo", isOn: $showRunningBalance)
                }
            } header: { Text("In der Liste").appSectionHeader() }
            Section {
                SettingsInfoRow("Ausführliche Buchungsdetails", help: Text("Zeigt in den Details einer Buchung alle Abschnitte, die sich dort mit „Anpassen“ ordnen lassen. Ausgeschaltet stehen dort Kopf, Aktionen und eine Zeile je Angabe.")) {
                    Toggle("Ausführliche Buchungsdetails", isOn: InspectorDetail.isAdvanced($detail))
                }
            } header: { Text("Einzelne Buchung").appSectionHeader() }
            Section {
                NavigationLink("Seitenleiste", value: ViewCustomizeSubpage.sidebar)
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Ansicht anpassen")
        .modifier(CustomizePageBar())
        .navigationDestination(for: ViewCustomizeSubpage.self) { page in
            switch page {
            case .accountHeader: AccountHeaderCustomizePage()
            case .sidebar: SidebarCustomizePage()
            }
        }
    }
}

/// „Ansicht anpassen“ as a sheet of its own; „Fertig“ stands on every page of it.
struct ViewCustomizeSheet: View {
    @Environment(AppModel.self) private var model
    @State var path: [ViewCustomizeSubpage]

    var body: some View {
        NavigationStack(path: $path) { ViewCustomizePage() }
            .environment(\.customizeDone) { model.showSettings = false }
    }
}

/// The line below the name of an account (`BalanceHeaderView.accountIdentityLine`), like „Kontoinformationen“ on the Mac.
private struct AccountHeaderCustomizePage: View {
    @AppStorage(ViewLayout.headerBankNameKey) private var showBankName = true
    @AppStorage(ViewLayout.headerAccountIdentifierKey) private var showIBAN = true
    @AppStorage(ViewLayout.headerAccountHolderKey) private var showHolder = true
    @AppStorage(ViewLayout.lastFetchKey) private var showLastFetch = true
    @AppStorage(ViewLayout.headerAccountNoteKey) private var showNote = true

    var body: some View {
        Form {
            Section {
                Toggle("Bankname", isOn: $showBankName)
                Toggle("IBAN", isOn: $showIBAN)
                SettingsInfoRow("Kontoinhaber", help: Text("Zeigt den in den Kontoeinstellungen hinterlegten Namen.")) {
                    Toggle("Kontoinhaber", isOn: $showHolder)
                }
                SettingsInfoRow("Abrufzeit", help: Text("Zeigt, wann Konten, Depots und Gruppen zuletzt abgerufen wurden.")) {
                    Toggle("Abrufzeit", isOn: $showLastFetch)
                }
                Toggle("Kontonotiz", isOn: $showNote)
            } header: { Text("Kontoinformationen").appSectionHeader() }
        }
        .formStyle(.grouped)
        .navigationTitle("Kontokopf")
        .modifier(CustomizePageBar())
    }
}

/// What the sidebar shows; its footer button opens this page.
private struct SidebarCustomizePage: View {
    @Environment(AppModel.self) private var model
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue

    var body: some View {
        @Bindable var model = model
        Form {
            Section {
                SidebarPartToggles(model: model)
            } header: { Text("In der Seitenleiste anzeigen").appSectionHeader() }
            Section {
                Picker("Konten anzeigen", selection: $model.accountView) {
                    ForEach(AccountSidebarMode.allCases) { Text($0.title).tag($0) }
                }
                SettingsInfoRow("Dichte", help: Text("Kompakt zeigt Konten meist einzeilig. Großzügig ergänzt Bank und bei mehreren Kontoinhabern deren Initialen. Der Saldo bleibt in beiden Ansichten sichtbar.")) {
                    Picker("Dichte", selection: $density) {
                        ForEach(SidebarDensity.allCases) { Text($0.title).appFont(.body).tag($0) }
                    }
                }
                if model.hasArchivedAccounts {
                    Toggle("Archivierte Konten anzeigen", isOn: $model.showArchivedAccounts)
                }
            } header: { Text("Darstellung").appSectionHeader() }
        }
        .formStyle(.grouped)
        .navigationTitle("Seitenleiste")
        .modifier(CustomizePageBar())
    }
}

private struct CustomizePageBar: ViewModifier {
    @Environment(\.customizeDone) private var done

    func body(content: Content) -> some View {
        content
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if let done { ToolbarItem(placement: .confirmationAction) { Button("Fertig", action: done) } }
            }
    }
}

private extension EnvironmentValues {
    /// Set in the sheet only: in the settings the page has their back button.
    @Entry var customizeDone: (() -> Void)?
}

extension AppModel {
    /// ⋯ › „Ansicht anpassen …“, or one of its pages directly. The sheet is the one of the settings, so everything that
    /// makes way for it (a sync, the sidebar sheet, a report) already does.
    func openViewCustomize(_ page: ViewCustomizeSubpage? = nil) {
        settingsCustomizePath = page.map { [$0] } ?? []
        showSettings = true
    }
}
#endif
