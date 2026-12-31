#if os(macOS)
import AppKit
import SwiftUI
import GiroCrabCore

/// MoneyMoney database import as an assistant (HIG: a longer task in a sheet
/// goes step by step, Back / Continue at the bottom right):
///
///  1. Source – MoneyMoney's data folder (database plus statement PDFs) or a
///     single `MoneyMoney.sqlite` (backup), and the database password;
///  2. Accounts and data – which accounts, account type, target, what else;
///  3. Bank connections – one connection type per bank login (FinTS, the
///     bank's own API, Enable Banking), preset by priority;
///  4. Enable Banking – set up the user's application, only when needed;
///  then the import runs and the result shows the next step.
///
/// Everything is only read (never changed); the password is dropped from the
/// view state afterwards.
struct MoneyMoneyDatabaseImportView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    @Environment(\.dismiss) private var dismiss
    @Environment(\.textScale) private var textScale
    /// Tells the sheet that an import is running.
    @Binding var running: Bool
    /// Database or export file – switchable on the first step only.
    @Binding var source: MoneyMoneyImportSheet.Source

    enum Step: Hashable { case source, accounts, banks, enableBanking, importing, done }

    struct Choice: Equatable {
        var selected: Bool
        var kind: AccountKind
        /// nil = new account
        var target: Int64?
        /// The import needs a valid target before it can continue.
        var undecided = false
        /// The user picked the target; otherwise it follows the preview.
        var picked = false

        /// What the preview suggests for `a`.
        static func suggested(_ a: MoneyMoneyDbAccount) -> Choice {
            Choice(selected: true, kind: a.suggestedKind, target: a.existingAccountId, undecided: a.targetNeedsChoice || a.reusedAccountId != nil)
        }

        /// This choice after the preview was read again (statements folder): selection and
        /// kind stay, a target nobody picked follows the new suggestion.
        func refreshed(by a: MoneyMoneyDbAccount) -> Choice {
            guard !picked else { return self }
            var c = self
            c.target = a.existingAccountId
            c.undecided = a.targetNeedsChoice || a.reusedAccountId != nil
            return c
        }

        var pickerTarget: Target {
            if undecided && !picked { return .undecided }
            return target.map(Target.account) ?? .new
        }

        mutating func select(_ selection: Target, for account: MoneyMoneyDbAccount) {
            switch selection {
            case .undecided: return
            case .new: target = nil
            case .account(let id): target = id
            }
            picked = true
            undecided = selection == .new && account.reusedAccountId != nil
        }

        /// Whether the accounts step can go on: an account to import, each with a target.
        static func ready(_ choices: some Collection<Choice>) -> Bool {
            choices.contains(where: \.selected) && !choices.contains { $0.selected && $0.undecided }
        }
    }

    /// The value of the "Ziel" picker.
    enum Target: Hashable { case undecided, new, account(Int64) }

    /// Whether an account in `currency` can take the bookings of one in `source`: the import
    /// refuses another known currency (#1993), so the picker leaves it out.
    static func currencyFits(_ currency: String, source: String) -> Bool {
        let c = currency.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        return c.isEmpty || c == source.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
    }

    /// One table row.
    enum StatementSearch: Equatable {
        case idle
        case searching(MoneyMoneyStatementSearch.Progress)
        /// The core checks the files found against their checksums.
        case checking
        /// `added` PDFs more than before the search.
        case done(added: Int)
        case cancelled
    }

    struct AccountRow: Identifiable {
        let a: MoneyMoneyDbAccount
        var id: Int64 { a.mmId }
    }

    @State private var step: Step = .source
    @State private var fileURL: URL?
    /// Folder with the statement PDFs when the database is a lone file (backup).
    @State private var statementsURL: URL?
    @State private var importStatements = true
    @State private var password = ""
    @State private var preview: MoneyMoneyDbPreview?
    @State private var choices: [Int64: Choice] = [:]
    /// Connection per MoneyMoney bank login: option key, "" = don't connect.
    @State private var bankChoice: [Int64: String] = [:]
    /// Rows selected in the account table (Space toggles their import).
    @State private var tableSelection = Set<Int64>()
    @State private var importCategories = true
    /// The database's categories with the user's moves and new names (#2260).
    @State private var categoryTree: MoneyMoneyCategoryTree?
    @State private var showCategoryTree = false
    /// The search on this Mac for PDFs the statements folder lacks (#2260); it runs in the
    /// background once the accounts step shows.
    @State private var statementSearch = StatementSearch.idle
    @State private var statementSearchTask: Task<Void, Never>?
    /// When the current phase of the search began, for the running clock in its row.
    @State private var statementPhaseStart = Date()
    /// Changes with every new or stopped search, so an older one never writes its result.
    @State private var statementSearchID = UUID()
    /// PDFs the search found; the import takes them along (`extraStatementFiles`).
    @State private var statementFiles: [String] = []
    /// PDFs the search has found but the check has not confirmed yet; an import started meanwhile takes them along.
    @State private var foundStatementFiles: [String] = []
    @State private var importNotes = true
    @State private var importGroups = true
    @State private var importTemplates = true
    @State private var createConnections = true
    /// Enable Banking credentials entered in the assistant.
    @State private var ebValues: [String: String] = [:]
    @State private var loading = false
    @State private var progress = ImportProgressState()
    /// Kept while the import runs: "Import abbrechen" tells the core through it.
    @State private var relay: ImportProgressRelay?
    @State private var cancelling = false
    @State private var error: String?
    @State private var result: MoneyMoneyDbImportResult?

    /// The content area keeps one size on every step, like an assistant.
    private let contentHeight: CGFloat = 470

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            header
            Group {
                switch step {
                case .source: sourceStep
                case .accounts: accountsStep
                case .banks: banksStep
                case .enableBanking: enableBankingStep
                case .importing: importingStep
                case .done: doneStep
                }
            }
            .frame(maxWidth: .infinity, minHeight: contentHeight, maxHeight: contentHeight, alignment: .top)
            if let error {
                Label(error, systemImage: "exclamationmark.triangle")
                    .appFont(.callout).foregroundStyle(Theme.warning)
                    .fixedSize(horizontal: false, vertical: true) // wrap, never truncate
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .textSelection(.enabled)
            }
            footer
        }
        .interactiveDismissDisabled(step == .importing)
        .onChange(of: step) { _, now in running = now == .importing }
        .onAppear {
            if let demo = model.demoDbPreview {
                fileURL = URL(fileURLWithPath: "/Users/max/Documents/Import")
                password = "demo-passwort"
                apply(demo)
                step = .accounts
                if model.options.demoSheetName == "moneymoney-db:categories" { // screenshots
                    step = .banks
                    showCategoryTree = true
                }
                if model.options.demoSheetName == "moneymoney-db:done" { runImport() } // the summary
            }
        }
        .onDisappear {
            password = ""
            stopStatementSearch()
        }
    }

    // MARK: - Header and footer

    @ViewBuilder
    private var header: some View {
        if step == .done, let r = result {
            let ok = Self.summaryChecksOK(r.accountChecks, issues: r.bookingIssues)
            ImportAssistantHeader(title: stepTitle, subtitle: stepSubtitle,
                                  symbol: ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill",
                                  tint: ok ? Theme.inflow : Theme.warning)
        } else {
            ImportAssistantHeader(title: stepTitle, subtitle: stepSubtitle)
        }
    }

    private var stepTitle: String {
        switch step {
        case .source: return String(localized: "Vorhandene Daten importieren")
        case .accounts: return String(localized: "Konten")
        case .banks: return String(localized: "Übernahme")
        case .enableBanking: return String(localized: "Enable Banking einrichten")
        case .importing: return String(localized: "Import läuft")
        case .done: return String(localized: "Import abgeschlossen")
        }
    }

    private var stepSubtitle: String {
        switch step {
        case .source:
            return String(localized: "Wählen Sie, woher die Daten kommen. Die Originaldaten bleiben unverändert.")
        case .accounts:
            guard let p = preview else { return "" }
            return [String(localized: "\(p.accounts.count) Konten"),
                    String(localized: "\(p.totalBookings.formatted()) Buchungen"),
                    yearSpan(p)].compactMap { $0 }.joined(separator: " · ")
        case .banks:
            return String(localized: "Was GiroCrab außerdem übernimmt und wie es künftig Umsätze abruft.")
        case .enableBanking:
            return String(localized: "Für \(ebBankNames) braucht GiroCrab eine kostenlose Enable-Banking-Anwendung.")
        case .importing:
            return String(localized: "Bitte warten Sie, bis der Import fertig ist.")
        case .done:
            guard let r = result else { return "" }
            let accounts = r.accountsCreated + r.accountsMerged
            let line = String(localized: "\(r.bookingsNew.formatted()) Buchungen aus \(accounts) Konten übernommen.")
            let checks = r.accountChecks
            let problems = checks.filter { !$0.ok }.count
            let issues = r.bookingIssues.count
            var parts = [line]
            if problems > 0 {
                parts.append(String(localized: "\(problems) von \(checks.count) Konten weichen von den importierten Daten ab."))
            } else if !checks.isEmpty {
                parts.append(checks.count == 1
                    ? String(localized: "Das Konto stimmt mit den importierten Daten überein.")
                    : String(localized: "Alle \(checks.count) Konten stimmen mit den importierten Daten überein."))
            }
            // the accounts can agree while single bookings came over otherwise
            if issues > 0 {
                parts.append(issues == 1
                    ? String(localized: "Eine Buchung fehlt oder weicht von den importierten Daten ab.")
                    : String(localized: "\(issues) Buchungen fehlen oder weichen von den importierten Daten ab."))
            }
            return parts.joined(separator: " ")
        }
    }

    /// The numbered steps this import goes through.
    private var visibleSteps: [Step] {
        var s: [Step] = [.source, .accounts, .banks]
        if needsEnableBankingSetup { s.append(.enableBanking) }
        return s
    }

    private var footer: some View {
        HStack(spacing: 8) {
            switch step {
            case .importing:
                Spacer()
                // closing would leave the import running unseen: cancel it instead
                Button(cancelling ? "Wird abgebrochen …" : "Import abbrechen") {
                    cancelling = true
                    relay?.cancel()
                }
                .keyboardShortcut(.cancelAction)
                .disabled(cancelling)
            case .done:
                Spacer()
                Button("Fertig") { dismiss() }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    // Esc / ⌘. close the finished import as well
                    .background(
                        Button("Schließen") { dismiss() }
                            .keyboardShortcut(.cancelAction)
                            .opacity(0)
                            .accessibilityHidden(true))
            default:
                AssistantFooter(
                    cancel: { password = ""; dismiss() },
                    back: step != .source ? { back() } : nil,
                    nextTitle: isLastStep ? "Importieren" : "Fortfahren",
                    nextDisabled: !canContinue,
                    busy: loading,
                    next: { next() }
                ) {
                    if step == .enableBanking {
                        Button("Später einrichten") { runImport() }
                    }
                }
            }
        }
    }

    private var isLastStep: Bool { visibleSteps.last == step }

    private var canContinue: Bool {
        // a preview being read again (statements folder) can still ask for a target (#1993)
        guard !loading else { return false }
        switch step {
        case .source: return fileURL != nil && !loading
        case .accounts: return Choice.ready(choices.values)
        // the "Daten" section with the categories toggle is on this step
        case .banks: return !categoriesAmbiguous
        default: return true
        }
    }

    /// Categories are to be imported, but some paths name no single category.
    private var categoriesAmbiguous: Bool {
        guard importCategories else { return false }
        guard let tree = currentCategoryTree else { return !ambiguousCategoryPaths.isEmpty }
        return !tree.isResolved
    }

    /// The category tree against the chosen accounts' ambiguous paths.
    private var currentCategoryTree: MoneyMoneyCategoryTree? {
        categoryTree?.with(ambiguousPaths: ambiguousCategoryPaths)
    }

    /// The tree's ambiguous paths plus those of the chosen accounts' bookings (#2133).
    private var ambiguousCategoryPaths: [String] {
        guard let p = preview else { return [] }
        var paths = p.ambiguousCategoryPaths
        for a in p.accounts where choices[a.mmId]?.selected ?? true {
            paths += a.ambiguousCategoryPaths.filter { !paths.contains($0) }
        }
        return paths
    }

    private func next() {
        error = nil
        switch step {
        case .source:
            loadPreview()
        case .enableBanking:
            for (k, v) in ebValues where !v.trimmingCharacters(in: .whitespaces).isEmpty {
                model.saveSetting(k, v)
            }
            runImport()
        default:
            if isLastStep {
                runImport()
            } else if let i = visibleSteps.firstIndex(of: step) {
                go(visibleSteps[i + 1])
            }
        }
    }

    private func back() {
        error = nil
        if let i = visibleSteps.firstIndex(of: step), i > 0 { go(visibleSteps[i - 1]) }
    }

    private func go(_ s: Step) {
        if s == .enableBanking { model.psd2LinkHints = plannedPsd2Links }
        step = s
    }

    // MARK: - 1. Source

    private var sourceStep: some View {
        Form {
            ImportSourceSection(source: $source)
            Section {
                ImportFileRow(title: "Importdaten", url: fileURL, name: fileURL?.lastPathComponent ?? "") { pickFile() }
                SecureField("Datenbank-Passwort", text: $password, prompt: Text("Erforderlich"))
                    .visibleInsertionPoint()
            } header: {
                Text("Datenbank").appSectionHeader()
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    footerText("Wählen Sie den Ordner mit Datenbank und Kontoauszügen, damit auch die Kontoauszüge übernommen werden. Eine einzelne Datenbankdatei (.sqlite), etwa aus einem Backup, geht auch.")
                    footerText("Kein Datenbank-Passwort festgelegt? Legen Sie vorher eines in dem Programm fest, das die Datenbank erstellt hat.")
                    footerText("Das Passwort der Datenbank wurde nicht in GiroCrab festgelegt. Tragen Sie es hier im Feld oben ein.")
                }
            }
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden) // flush with the sheet, like System Settings
        .scrollDisabled(true)
    }

    // MARK: - 2. Accounts and data

    private var accountsStep: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let p = preview {
                HStack {
                    let selected = choices.values.filter(\.selected).count
                    Text("\(selected) von \(p.accounts.count) Konten ausgewählt")
                        .appFont(.callout).foregroundStyle(Theme.secondary)
                    Spacer()
                    Button(selected == p.accounts.count ? "Alle abwählen" : "Alle auswählen") {
                        let all = selected != p.accounts.count
                        for id in choices.keys { choices[id]?.selected = all }
                    }
                    .controlSize(.small)
                }
                statementSearchRow(p)
                accountTable(p)
                    .frame(maxHeight: .infinity)
                    // Space switches the selected accounts on or off, like a checkbox
                    .onKeyPress(.space) {
                        guard !tableSelection.isEmpty else { return .ignored }
                        let on = !tableSelection.allSatisfy { choices[$0]?.selected ?? true }
                        for id in tableSelection { choices[id]?.selected = on }
                        return .handled
                    }
                if choices.values.contains(where: { $0.selected && $0.undecided }) {
                    let alreadyImported = p.accounts.contains {
                        $0.reusedAccountId != nil && choices[$0.mmId]?.selected == true
                            && choices[$0.mmId]?.undecided == true
                    }
                    let help: LocalizedStringKey = alreadyImported
                        ? "Dieses Konto wurde bereits importiert. Wählen Sie das vorhandene Konto als Ziel."
                        : "Bei „Bitte wählen“ passen mehrere Konten zur IBAN. Wählen Sie das Ziel, „Neues Konto“ oder nehmen Sie das Konto aus dem Import."
                    Text(help)
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    @ViewBuilder
    private func accountTable(_ p: MoneyMoneyDbPreview) -> some View {
        let rows = p.accounts.map(AccountRow.init)
        // "Ziel" only when GiroCrab already has accounts to merge into
        if model.allAccounts.isEmpty {
            Table(rows, selection: $tableSelection) {
                TableColumn("") { r in selectCell(r.a) }.width(22)
                TableColumn("Konto") { r in nameCell(r.a) }
                TableColumn("Buchungen") { r in bookingsCell(r.a) }.width(80 * textScale)
                TableColumn("Saldo") { r in balanceCell(r.a) }.width(110 * textScale)
                TableColumn("Kontoart") { r in kindCell(r.a) }.width(150 * textScale)
            }
        } else {
            Table(rows, selection: $tableSelection) {
                TableColumn("") { r in selectCell(r.a) }.width(22)
                TableColumn("Konto") { r in nameCell(r.a) }
                TableColumn("Buchungen") { r in bookingsCell(r.a) }.width((p.accounts.contains { $0.changedBookingCount > 0 } ? 132 : 80) * textScale)
                TableColumn("Saldo") { r in balanceCell(r.a) }.width(110 * textScale)
                TableColumn("Kontoart") { r in kindCell(r.a) }.width(150 * textScale)
                TableColumn("Ziel") { r in targetCell(r.a) }.width(170 * textScale)
            }
        }
    }

    private func selectCell(_ a: MoneyMoneyDbAccount) -> some View {
        Toggle("„\(a.name)“ importieren", isOn: binding(a).selected).labelsHidden()
    }

    private func nameCell(_ a: MoneyMoneyDbAccount) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(a.name).lineLimit(1)
            Text(accountSubtitle(a)).appFont(.caption).foregroundStyle(Theme.secondary).lineLimit(1)
        }
        .sensitive()
        .opacity(binding(a).wrappedValue.selected ? 1 : 0.5)
    }

    private func bookingsCell(_ a: MoneyMoneyDbAccount) -> some View {
        Group {
            if a.changedBookingCount > 0, binding(a).wrappedValue.target == a.existingAccountId {
                Text("\(a.changedBookingCount) geändert, \(a.newBookingCount) neu")
            } else {
                Text(a.bookingCount.formatted())
            }
        }
            .monospacedDigit()
            .frame(maxWidth: .infinity, alignment: .trailing)
            .help(bookingSummary(a))
    }

    private func balanceCell(_ a: MoneyMoneyDbAccount) -> some View {
        Text(Money.format(a.computedBalanceCents, currency: a.currency))
            .monospacedDigit()
            .sensitive(.amounts)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .help(a.balanceSource)
    }

    private func kindCell(_ a: MoneyMoneyDbAccount) -> some View {
        Picker("Kontoart", selection: binding(a).kind) {
            ForEach(AccountKind.importChoices, id: \.self) { k in Text(k.label).tag(k) }
        }
        .labelsHidden()
    }

    static func allowsTargetSelection(redaction: ReportRedaction) -> Bool {
        !redaction.contains(.personal)
    }

    private func targetCell(_ a: MoneyMoneyDbAccount) -> some View {
        let choice = binding(a)
        let target = Binding<Target>(
            get: { choice.wrappedValue.pickerTarget },
            set: { choice.wrappedValue.select($0, for: a) }
        )
        return Picker("Ziel", selection: target) {
            if choice.wrappedValue.pickerTarget == .undecided {
                Text("Bitte wählen").tag(Target.undecided)
            }
            Text("Neues Konto").tag(Target.new)
            // the chosen or suggested one stays, so the choice is visible
            ForEach(model.allAccounts.filter {
                Self.currencyFits($0.currency, source: a.currency) || $0.id == choice.wrappedValue.target || $0.id == a.existingAccountId
            }) { acc in
                Text(acc.id == a.existingAccountId ? String(localized: "\(acc.name) (gleiche IBAN)") : acc.name).tag(Target.account(acc.id))
            }
            if let id = a.existingAccountId, !model.allAccounts.contains(where: { $0.id == id }) {
                Text(a.existingAccountName ?? String(localized: "Vorhandenes Konto")).tag(Target.account(id))
            }
        }
        .labelsHidden()
        .disabled(!Self.allowsTargetSelection(redaction: redaction))
        .help(a.reusedAccountId == nil ? "" : String(localized: "Dieses Konto wurde bereits importiert. Wählen Sie das vorhandene Konto als Ziel."))
        // shows the chosen account's name (privacy mode); "Neues Konto" / "Bitte wählen" stay readable
        .sensitive(choice.wrappedValue.undecided || choice.wrappedValue.target == nil ? [] : .personal)
    }

    /// "Daten" section of step 3: what is taken over besides the bookings.
    @ViewBuilder
    private func dataSection(_ p: MoneyMoneyDbPreview) -> some View {
        Section {
            Toggle("Kategorien und Regeln (\(p.categoryPaths.count))", isOn: $importCategories)
            if importCategories, let tree = currentCategoryTree {
                categoryTreeButton(tree)
            }
            Toggle("Notizen (\(p.notesCount))", isOn: $importNotes)
            let groupCount = Set(p.accounts.map(\.groupName).filter { !$0.isEmpty }).count
            if groupCount > 0 {
                Toggle("Kontogruppen (\(groupCount))", isOn: $importGroups)
            }
            if p.transferTemplateCount > 0 {
                Toggle("Überweisungsvorlagen (\(p.transferTemplateCount))", isOn: $importTemplates)
            }
            if p.statementCount > 0 { statementOptions(p) }
        } header: {
            Text("Daten").appSectionHeader()
        } footer: {
            VStack(alignment: .leading, spacing: 6) {
                if let tree = currentCategoryTree, importCategories, !tree.unsolvablePaths.isEmpty {
                    // ambiguous paths no category of the database is on: the editor cannot solve them
                    footerText("Nicht eindeutige Kategorien: \(tree.unsolvablePaths.joined(separator: ", ")). Dort haben mehrere Kategorien denselben Namen, auch bei anderer Groß- und Kleinschreibung. Benennen Sie sie in GiroCrab eindeutig um, oder übernehmen Sie die Kategorien nicht.")
                        .sensitive(.labels)
                } else if currentCategoryTree == nil, categoriesAmbiguous {
                    // the import refuses them (#1992); category names are labels
                    footerText("Nicht eindeutige Kategorien: \(ambiguousCategoryPaths.joined(separator: ", ")). Dort haben mehrere Kategorien denselben Namen, auch bei anderer Groß- und Kleinschreibung. Benennen Sie sie in GiroCrab oder in dem Programm, das die Datenbank erstellt hat, eindeutig um, oder übernehmen Sie die Kategorien nicht.")
                        .sensitive(.labels)
                }
                if p.replacesStarterCategories && importCategories {
                    footerText("Die Kategorien ersetzen die GiroCrab-Startkategorien – Ihr Tresor enthält noch keine Buchungen.")
                }
            }
        }
    }

    /// Opens the category tree editor; counts the categories and, in red, the conflicts left.
    private func categoryTreeButton(_ tree: MoneyMoneyCategoryTree) -> some View {
        let conflicts = tree.conflicts.count
        return HStack {
            Button("Kategorien prüfen und ordnen (\(tree.entries.count)) …") { showCategoryTree = true }
                .sensitive(.amounts)
            Spacer()
            if conflicts > 0 {
                Label("Konflikte: \(conflicts)", systemImage: "exclamationmark.triangle.fill")
                    .appFont(.callout).foregroundStyle(Theme.negative)
                    .sensitive(.amounts)
            } else if !tree.categoryEdits.isEmpty {
                Text("\(tree.categoryEdits.count) geändert").appFont(.callout).foregroundStyle(Theme.secondary)
                    .sensitive(.amounts)
            }
        }
        .capturableSheet(isPresented: $showCategoryTree) {
            MoneyMoneyCategoryTreeEditor(
                tree: Binding(get: { currentCategoryTree ?? tree }, set: { categoryTree = $0 }),
                accounts: preview?.accounts ?? [])
        }
    }

    /// Statement PDFs: MoneyMoney's database only lists them, the files are
    /// in its `Statements` folder – or, for a backup, wherever the user saved them.
    @ViewBuilder
    private func statementOptions(_ p: MoneyMoneyDbPreview) -> some View {
        let size = ByteCountFormatter.string(fromByteCount: Int64(p.statementsBytes), countStyle: .file)
        Toggle(isOn: $importStatements) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Kontoauszüge und Dokumente (\(p.statementsFound), \(size))")
                if p.statementsFound < p.statementCount {
                    Text(p.statementsDir == nil
                         ? String(localized: "\(p.statementCount) PDFs liegen nicht bei dieser Datenbank. Wählen Sie den Ordner, falls Sie sie gesichert haben.")
                         : String(localized: "\(p.statementsFound) von \(p.statementCount) PDFs gefunden, die übrigen werden ausgelassen."))
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                }
            }
        }
        statementSearchRow(p)
        if p.statementsFound < p.statementCount {
            LabeledContent("Ordner mit Kontoauszügen") {
                Button(statementsURL == nil ? "Auswählen …" : "Ändern …") { pickStatementsFolder() }
                    .disabled(loading)
            }
        }
    }

    /// Live state of the search for missing PDFs on this Mac (#2260); counts only, no names.
    @ViewBuilder
    private func statementSearchRow(_ p: MoneyMoneyDbPreview) -> some View {
        switch statementSearch {
        case .idle:
            EmptyView()
        case .searching(let progress):
            LabeledContent {
                Button("Suche abbrechen") { statementSearchTask?.cancel() }
            } label: {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Suche fehlende Kontoauszüge auf diesem Mac …")
                        Text("\(progress.scanned) PDFs geprüft, \(progress.found) von \(p.missingStatementFilenames.count) fehlenden gefunden")
                            .appFont(.caption, monospacedDigit: true)
                            .foregroundStyle(Theme.secondary)
                        elapsedHint(String(localized: "Läuft seit"), String(localized: "Die Suche endet spätestens nach 90 Sekunden."))
                    }
                }
            }
        case .checking:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Gefundene Dateien werden geprüft …")
                    let done = progress.value.documentsDone, total = progress.value.documentsTotal
                    if total > 0 {
                        Text("\(done) von \(total) PDFs gelesen")
                            .appFont(.caption, monospacedDigit: true)
                            .foregroundStyle(Theme.secondary)
                    }
                    elapsedHint(String(localized: "Läuft seit"), String(localized: "Jede PDF wird gelesen; bei vielen Dateien kann das einige Minuten dauern."))
                }
            }
        case .done(let added):
            Text(added > 0
                 ? String(localized: "Auf diesem Mac gesucht: \(added) weitere PDFs gefunden.")
                 : String(localized: "Auf diesem Mac wurden keine weiteren der fehlenden PDFs gefunden."))
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
        case .cancelled:
            LabeledContent {
                Button("Erneut suchen") { startStatementSearch(p) }
            } label: {
                Text("Suche auf diesem Mac abgebrochen.")
                    .appFont(.caption)
                    .foregroundStyle(Theme.secondary)
            }
        }
    }

    /// A running clock and a note, so a long phase without counts visibly lives.
    private func elapsedHint(_ prefix: String, _ note: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            TimelineView(.periodic(from: statementPhaseStart, by: 1)) { context in
                let secs = max(0, Int(context.date.timeIntervalSince(statementPhaseStart)))
                Text(verbatim: "\(prefix) \(secs / 60):\(String(format: "%02d", secs % 60))")
                    .appFont(.caption, monospacedDigit: true)
            }
            Text(note).appFont(.caption)
        }
        .foregroundStyle(Theme.secondary)
    }

    // MARK: - 3. Bank connections

    private var banksStep: some View {
        Form {
            if let p = preview { dataSection(p) }
            Section {
                Toggle("Bankzugänge anlegen", isOn: $createConnections)
            } header: {
                Text("Bankzugänge").appSectionHeader()
            } footer: {
                footerText("Die Konten erscheinen unter ihrem Bankzugang. Der erste Abruf übernimmt sie, ohne Duplikate anzulegen.")
            }
            if let p = preview {
                Section {
                    ForEach(p.banks, id: \.mmId) { b in bankRow(b) }
                } footer: {
                    VStack(alignment: .leading, spacing: 4) {
                        if p.banks.contains(where: allClosed) {
                            footerText("Bei Zugängen, deren Konten alle aufgelöst sind, ist „Nicht verbinden“ vorgewählt.")
                        }
                        if createConnections, chosenEnableBanking, !enableBankingReady {
                            footerText("Enable Banking richten Sie im nächsten Schritt ein.")
                        }
                    }
                }
                .disabled(!createConnections)
            }
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden) // flush with the sheet, like System Settings
    }

    /// Section footer of a grouped form, aligned with the section (leading).
    private func footerText(_ text: LocalizedStringKey) -> some View {
        Text(text)
            .appFont(.caption).foregroundStyle(Theme.secondary)
            .leadingFooter()
    }

    private func bankRow(_ b: MoneyMoneyDbBank) -> some View {
        let options = connectionOptions(b)
        return LabeledContent {
            if let first = options.first {
                // "Nicht verbinden" for every login, preselected when all its accounts are closed (#1437)
                Picker("Verbindung für \(b.name)", selection: bankBinding(b)) {
                    ForEach(options, id: \.key) { o in
                        let existing = o.key == first.key && b.existingConnectionId != nil
                        Text(label(o) + (existing ? " · " + String(localized: "vorhanden") : "")).tag(o.key)
                    }
                    Divider()
                    Text("Nicht verbinden").tag("")
                }
                .labelsHidden()
                .fixedSize()
                .disabled(linkedAccounts(b).isEmpty) // no account linked: no login (#1437)
            } else {
                Text("Nicht verfügbar").foregroundStyle(Theme.tertiary)
            }
        } label: {
            VStack(alignment: .leading, spacing: 1) {
                Text(b.name.isEmpty ? (b.connector?.displayName ?? String(localized: "Bank")) : b.name)
                    .sensitive(b.name.isEmpty ? [] : .personal)
                let detail = bankDetail(b)
                if !detail.isEmpty {
                    Text(detail).appFont(.caption).foregroundStyle(Theme.secondary).sensitive() // login name
                }
            }
        }
    }

    /// Login name, and the bank code only when it is a real one (MoneyMoney
    /// stores placeholders such as "Amazon-Kreditkarte" there).
    private func bankDetail(_ b: MoneyMoneyDbBank) -> String {
        let code = b.bankCode.filter(\.isNumber)
        let blz = code.count == 8 && code == b.bankCode.filter { !$0.isWhitespace } ? String(localized: "BLZ \(code)") : nil
        return [b.loginName.isEmpty ? nil : b.loginName, blz].compactMap { $0 }.joined(separator: " · ")
    }

    private func label(_ o: MoneyMoneyDbConnectionOption) -> String {
        switch o.via {
        case .finTs: return String(localized: "Online-Banking (FinTS)")
        case .ownApi: return String(localized: "Schnittstelle der Bank")
        case .enableBanking:
            // the Enable Banking name only when it differs from MoneyMoney's
            return String(localized: "Enable Banking")
        }
    }

    // MARK: - 4. Enable Banking

    private var enableBankingStep: some View {
        ScrollView {
            EnableBankingSetupSection(values: $ebValues)
                .padding(.trailing, 6)
        }
    }

    // MARK: - Import and result

    private var importingStep: some View {
        let p = progress.value
        return VStack(spacing: 14) {
            Image(systemName: "square.and.arrow.down.on.square")
                .font(.system(size: 44)).foregroundStyle(Theme.accent)
                .accessibilityHidden(true)
            ProgressView(value: p.fraction)
                .progressViewStyle(.linear)
                .desktopFrame(width: 380)
            VStack(spacing: 4) {
                Text(progressStatus(p)).appFont(.callout).lineLimit(1).truncationMode(.middle)
                if p.bookingsTotal > 0 || p.documentsTotal > 0 {
                    Text(progressCounts(p)).appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                }
            }
            Text(cancelling
                 ? "Der Import wird abgebrochen …"
                 : "„Import abbrechen“ verwirft alles – es wird dann nichts übernommen.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func progressStatus(_ p: MoneyMoneyDbImportProgress) -> String {
        if p.accountIndex == 0 { return String(localized: "Datenbank wird gelesen …") }
        if p.accountIndex > p.accountCount { return String(localized: "Bankzugänge und Gruppen werden angelegt …") }
        return String(localized: "Konto \(p.accountIndex) von \(p.accountCount) · \(redaction.masking(p.accountName))")
    }

    private func progressCounts(_ p: MoneyMoneyDbImportProgress) -> String {
        var s = String(localized: "\(p.bookingsDone.formatted()) von \(p.bookingsTotal.formatted()) Buchungen")
        if p.documentsTotal > 0 {
            s += " · " + String(localized: "\(p.documentsDone.formatted()) von \(p.documentsTotal.formatted()) Dokumenten")
        }
        return s
    }

    @ViewBuilder
    private var doneStep: some View {
        if let r = result {
            let problems = r.accountChecks.filter { !$0.ok }
            Form {
                // what still needs the user comes first
                if !r.psd2Connections.isEmpty { consentSection(r.psd2Connections) }
                if !problems.isEmpty { checkSection(r.accountChecks, problems: problems) }
                issuesSection(r.bookingIssues)
                importedSection(r)
                skippedSection(r)
                if problems.isEmpty, !r.accountChecks.isEmpty { checkSection(r.accountChecks, problems: []) }
            }
            .formStyle(.grouped)
            .scrollContentBackground(.hidden)
        }
    }

    /// Enable Banking connections the import set up: the bank consent is next.
    private func consentSection(_ list: [MoneyMoneyDbPsd2Connection]) -> some View {
        Section {
            ForEach(list, id: \.connectionId) { c in
                LabeledContent {
                    Button("Freigeben …") { startConsent(c.connectionId) }
                } label: {
                    Text(c.bankName)
                    Text(c.accounts.map { a in
                        [a.name, a.iban.isEmpty ? (a.accountNumber.isEmpty ? nil : String(localized: "Konto \(a.accountNumber)")) : formatIBAN(a.iban)]
                            .compactMap { $0 }.joined(separator: " · ")
                    }.joined(separator: "\n"))
                    .monospacedDigit()
                    .textSelection(.enabled)
                    .sensitive()
                }
            }
        } header: {
            Text("Bankfreigaben").appSectionHeader()
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                footerText(enableBankingReady
                           ? "Konten, die noch nicht mit Ihrer Enable-Banking-Anwendung verknüpft sind, verknüpfen Sie auf enablebanking.com."
                           : "Die Enable-Banking-Anwendung wird bei der ersten Freigabe eingerichtet. Verknüpfen Sie dabei alle Konten dieser Banken auf einmal.")
                Link("Anwendungen auf enablebanking.com öffnen", destination: URL(string: "https://enablebanking.com/cp/applications")!)
                    .appFont(.caption)
            }
            .leadingFooter()
        }
    }

    /// Closes the import and starts the bank consent of that connection.
    private func startConsent(_ connectionID: Int64) {
        guard let conn = model.connections.first(where: { $0.id == connectionID }) else { return }
        dismiss()
        model.requestFullSync(conn)
    }

    /// The counts of what arrived in GiroCrab; zero rows are left out.
    private func importedSection(_ r: MoneyMoneyDbImportResult) -> some View {
        Section {
            let accounts = r.accountsCreated + r.accountsMerged
            countRow("Konten", accounts,
                     detail: r.accountsMerged > 0 ? String(localized: "\(r.accountsMerged) bestehende ergänzt") : nil)
            countRow("Buchungen", r.bookingsNew,
                     detail: r.bookingsDuplicates > 0 ? String(localized: "\(r.bookingsDuplicates.formatted()) waren bereits vorhanden") : nil)
            countRow("Kategorien", r.categoriesCreated)
            countRow("Notizen", r.notesImported)
            countRow("Regeln", r.rulesCreated,
                     detail: r.rulesDisabled > 0 ? String(localized: "\(r.rulesDisabled) davon ausgeschaltet") : nil)
            countRow("Kontogruppen", r.groupsCreated)
            documentsRow(r)
            countRow("Depotpositionen", r.holdingsImported)
            countRow("Überweisungsvorlagen", r.transferTemplatesCreated,
                     detail: r.transferTemplatesExisting > 0 ? String(localized: "\(r.transferTemplatesExisting) bereits vorhanden") : nil)
            countRow("Wertverlauf-Einträge", r.valueHistoryImported)
            countRow("Bankzugänge", r.connectionsCreated,
                     detail: r.connectionsExisting > 0 ? String(localized: "\(r.connectionsExisting) bereits vorhanden") : nil)
        } header: { Text("Übernommen").appSectionHeader() }
    }

    /// How many of the listed PDFs are in the archive now, and whether any is missing.
    @ViewBuilder
    private func documentsRow(_ r: MoneyMoneyDbImportResult) -> some View {
        let left = r.documentsMissing + r.documentsMismatched + r.documentsTooLarge
        let total = r.documentsImported + r.documentsExisting + left
        if total > 0 {
            LabeledContent {
                Text("\((total - left).formatted()) von \(total.formatted())").monospacedDigit()
            } label: {
                Text("Kontoauszüge und Dokumente")
                if left == 0 {
                    Text("Alle PDFs der übernommenen Konten gefunden")
                } else {
                    Text("\(left.formatted()) nicht übernommen, Gründe unten")
                }
            }
        }
    }

    @ViewBuilder
    private func countRow(_ title: LocalizedStringKey, _ n: UInt32, detail: String? = nil) -> some View {
        if n > 0 {
            LabeledContent {
                Text(n.formatted()).monospacedDigit()
            } label: {
                Text(title)
                if let detail { Text(detail) }
            }
        }
    }

    /// What the import left out, each with its reason.
    @ViewBuilder
    private func skippedSection(_ r: MoneyMoneyDbImportResult) -> some View {
        let documents = r.documentsMissing + r.documentsMismatched + r.documentsTooLarge
        if !r.banksSkippedNames.isEmpty || documents > 0 || r.pendingSkipped > 0 || r.transferTemplatesSkipped > 0 {
            Section {
                ForEach(Array(r.banksSkippedNames.enumerated()), id: \.offset) { _, name in
                    LabeledContent {
                        Text("Kein Abruf")
                    } label: {
                        Label { Text(name).sensitive() } icon: {
                            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Theme.warning)
                        }
                    }
                }
                if documents > 0 {
                    LabeledContent {
                        Text(documents.formatted()).monospacedDigit()
                    } label: {
                        Text("Dokumente ausgelassen")
                        Text("Nicht gefunden, beschädigt oder größer als 25 MB")
                    }
                }
                if r.pendingSkipped > 0 {
                    LabeledContent {
                        Text(r.pendingSkipped.formatted()).monospacedDigit()
                    } label: {
                        Text("Vorgemerkte Buchungen ausgelassen")
                        Text("Die Bank liefert sie gebucht erneut")
                    }
                }
                if r.transferTemplatesSkipped > 0 {
                    LabeledContent {
                        Text(r.transferTemplatesSkipped.formatted()).monospacedDigit()
                    } label: {
                        Text("Überweisungsvorlagen ausgelassen")
                        Text("Ohne Empfänger, ohne gültige IBAN oder nicht in Euro")
                    }
                }
            } header: {
                Text("Nicht übernommen").appSectionHeader()
            } footer: {
                if !r.banksSkippedNames.isEmpty {
                    footerText("Für diese Banken hat GiroCrab noch keinen Zugang. Ihre Konten und Buchungen sind übernommen, werden aber nicht automatisch aktualisiert.")
                }
            }
        }
    }

    static func summaryChecksOK(_ checks: [MoneyMoneyDbAccountCheck], issues: [MoneyMoneyDbBookingIssue]) -> Bool {
        checks.allSatisfy(\.ok) && issues.isEmpty
    }

    struct IssueGroup {
        let key: String
        let title: String
        let issues: [MoneyMoneyDbBookingIssue]
    }

    static func issueGroups(_ issues: [MoneyMoneyDbBookingIssue]) -> [IssueGroup] {
        let byKey = Dictionary(grouping: issues, by: \.mmAccountKey)
        var seen = Set<String>()
        let accounts = issues.filter { seen.insert($0.mmAccountKey).inserted }
        let byName = Dictionary(grouping: accounts, by: \.account)
        var occurrences: [String: Int] = [:]
        return accounts.map { issue in
            let name = issue.account
            let index = occurrences[name, default: 0] + 1
            occurrences[name] = index
            let title = (byName[name]?.count ?? 0) > 1 ? "\(name) (\(index))" : name
            return IssueGroup(key: issue.mmAccountKey, title: title, issues: byKey[issue.mmAccountKey] ?? [])
        }
    }

    /// Bookings that did not come over as in the imported data, each with its reason;
    /// grouped by account when there are several.
    @ViewBuilder
    private func issuesSection(_ issues: [MoneyMoneyDbBookingIssue]) -> some View {
        if !issues.isEmpty {
            let groups = Self.issueGroups(issues)
            Section {
                ForEach(groups, id: \.key) { group in
                    if groups.count > 1 {
                        Text(group.title).appFont(.caption, weight: .semibold).foregroundStyle(Theme.secondary).sensitive()
                    }
                    ForEach(Array(group.issues.enumerated()), id: \.offset) { _, i in
                        Self.issueRow(i)
                    }
                }
            } header: {
                Text("Abweichend übernommen").appSectionHeader()
            } footer: {
                footerText("Diese Buchungen fehlen in GiroCrab oder weichen dort von den importierten Daten ab. Prüfen Sie sie in der Buchungsliste.")
            }
        }
    }

    static func issueRow(_ i: MoneyMoneyDbBookingIssue) -> some View {
        LabeledContent {
            if let cents = i.amountCents {
                Text(Money.format(cents, currency: i.currency)).monospacedDigit().sensitive(.amounts)
            } else {
                Text("Ohne Betrag")
            }
        } label: {
            Label {
                VStack(alignment: .leading, spacing: 1) {
                    Text(i.name.isEmpty ? String(localized: "Ohne Namen") : i.name).lineLimit(1).sensitive()
                    Text((i.bookingDate.isEmpty ? String(localized: "Ohne Datum") : DateText.medium(i.bookingDate))
                         + " · " + Self.issueReason(i.kind))
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                }
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Theme.warning)
            }
        }
    }

    static func issueReason(_ kind: MoneyMoneyDbIssueKind) -> String {
        switch kind {
        case .missingDateOrAmount: String(localized: "Ohne Datum oder Betrag, nicht übernommen")
        case .splitSumDiffers: String(localized: "Teile ergeben nicht den Betrag")
        case .splitCurrencyDiffers: String(localized: "Ein Teil in anderer Währung, einzeln übernommen")
        case .splitWithoutBooking: String(localized: "Splitbuchung nicht gebucht, Teile einzeln übernommen")
        case .oldPartsAmbiguous: String(localized: "Frühere Teilbuchungen nicht eindeutig, bleiben einzeln")
        case .oldPartsChanged: String(localized: "Frühere Teilbuchung gelöscht oder aufgeteilt, Teile bleiben einzeln")
        case .oldPartsLinked: String(localized: "Frühere Teilbuchung mit Beleg oder Darlehen, Teile bleiben einzeln")
        case .bookingChanged: String(localized: "Buchung der Bank gelöscht oder aufgeteilt, Teile bleiben einzeln")
        case .oldPartsTaken: String(localized: "Frühere Teilbuchung gehört zu einer anderen Buchung, Teile bleiben einzeln")
        case .oldPartsIncomplete: String(localized: "Frühere Teilbuchungen nur zum Teil da, bitte prüfen")
        }
    }

    /// Reconciliation with MoneyMoney: deviations open, otherwise folded away.
    private func checkSection(_ checks: [MoneyMoneyDbAccountCheck], problems: [MoneyMoneyDbAccountCheck]) -> some View {
        Section {
            if problems.isEmpty {
                DisclosureGroup(checks.count == 1
                                ? String(localized: "Das Konto stimmt überein")
                                : String(localized: "Alle \(checks.count) Konten stimmen überein")) {
                    checkTable(checks)
                }
            } else {
                checkTable(problems + checks.filter(\.ok))
            }
        } header: {
            Text("Abgleich mit den importierten Daten").appSectionHeader()
        } footer: {
            if !problems.isEmpty {
                footerText("Bitte prüfen Sie die markierten Konten. Ein erneuter Import ergänzt fehlende Buchungen, ohne Duplikate anzulegen.")
            }
        }
    }

    /// All rows at full height (no inner scrolling: the form scrolls as a whole).
    private func checkTable(_ checks: [MoneyMoneyDbAccountCheck]) -> some View {
        Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 6) {
            GridRow {
                Text("Konto")
                Text("Buchungen").gridColumnAlignment(.trailing)
                Text("Saldo laut Import").gridColumnAlignment(.trailing)
                Text("Saldo GiroCrab").gridColumnAlignment(.trailing)
            }
            .appFont(.caption).foregroundStyle(Theme.secondary)
            ForEach(checks, id: \.mmId) { c in
                Divider().gridCellUnsizedAxes(.horizontal)
                GridRow(alignment: .firstTextBaseline) {
                    Label {
                        VStack(alignment: .leading, spacing: 1) {
                            Text(c.name).lineLimit(1).sensitive()
                            if let note = checkNote(c) {
                                Text(note).appFont(.caption).foregroundStyle(Theme.secondary)
                            }
                        }
                    } icon: {
                        Image(systemName: c.ok ? "checkmark.circle" : "exclamationmark.triangle.fill")
                            .foregroundStyle(c.ok ? Theme.inflow : Theme.warning)
                            .accessibilityLabel(c.ok ? Text("Stimmt") : Text("Weicht ab"))
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Text("\(c.foundBookings + c.deletedBookings) / \(c.mmBookings)")
                        .foregroundStyle(c.foundBookings + c.deletedBookings == c.mmBookings ? Theme.text : Theme.warning)
                    Text(Money.format(c.mmBalanceCents, currency: c.currency)).sensitive(.amounts)
                    Text(Money.format(c.girocrabBalanceCents, currency: c.currency))
                        .foregroundStyle(c.balanceFromBank || c.girocrabBalanceCents == c.mmBalanceCents ? Theme.text : Theme.warning)
                        .sensitive(.amounts)
                }
                .monospacedDigit()
            }
        }
        .padding(.vertical, 4)
    }

    /// Short explanation under the account name, only where something is special.
    private func checkNote(_ c: MoneyMoneyDbAccountCheck) -> String? {
        var parts: [String] = []
        let missing = Int(c.mmBookings) - Int(c.foundBookings + c.deletedBookings)
        if missing > 0 { parts.append(String(localized: "\(missing) Buchungen fehlen")) }
        if c.deletedBookings > 0 { parts.append(String(localized: "\(c.deletedBookings) in GiroCrab gelöscht")) }
        if c.otherBookings > 0 { parts.append(String(localized: "\(c.otherBookings) weitere von der Bank")) }
        if c.balanceFromBank { parts.append(String(localized: "Saldo von der Bank")) }
        if !c.mmBalanceShown { parts.append(String(localized: "Saldo aus Umsätzen berechnet")) }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    // MARK: - Helpers

    private func binding(_ a: MoneyMoneyDbAccount) -> Binding<Choice> {
        Binding(
            get: { choices[a.mmId] ?? Choice.suggested(a) },
            set: { choices[a.mmId] = $0 }
        )
    }

    private func accountSubtitle(_ a: MoneyMoneyDbAccount) -> String {
        var parts: [String] = []
        if !a.bankName.isEmpty { parts.append(a.bankName) }
        if !a.iban.isEmpty { parts.append(TransferSheetView.groupedIBAN(a.iban)) } else if !a.accountNumber.isEmpty { parts.append(String(localized: "Konto \(a.accountNumber)")) }
        if a.currency != "EUR" { parts.append(a.currency) }
        return parts.joined(separator: " · ")
    }

    private func bookingSummary(_ a: MoneyMoneyDbAccount) -> String {
        var parts: [String] = []
        if let f = a.firstDate, let l = a.lastDate { parts.append("\(DateText.medium(f)) – \(DateText.medium(l))") }
        if a.pendingCount > 0 { parts.append(String(localized: "\(a.pendingCount) vorgemerkt")) }
        if a.holdingCount > 0 { parts.append(String(localized: "\(a.holdingCount) Depotpositionen")) }
        if a.valueHistoryCount > 0 { parts.append(String(localized: "\(a.valueHistoryCount) Wertverlauf-Einträge")) }
        if a.statementCount > 0 { parts.append(String(localized: "\(a.statementCount) Dokumente")) }
        if !a.groupName.isEmpty { parts.append(String(localized: "Gruppe „\(a.groupName)“")) }
        return parts.joined(separator: " · ")
    }

    private func yearSpan(_ p: MoneyMoneyDbPreview) -> String? {
        let span = [p.dateRangeStart, p.dateRangeEnd].compactMap { $0.map { String($0.prefix(4)) } }
        guard span.count == 2 else { return nil }
        return span[0] == span[1] ? span[0] : "\(span[0])–\(span[1])"
    }

    /// The bank's connection options. Once Enable Banking's live list is
    /// loaded (the user's application is set up), it decides: Enable Banking
    /// is offered only for banks listed there, with their exact name – the
    /// built-in catalogue is best effort (e.g. Advanzia isn't offered).
    private func connectionOptions(_ b: MoneyMoneyDbBank) -> [MoneyMoneyDbConnectionOption] {
        let live = model.livePsd2Banks
        // easybank: Enable Banking has no German one, whatever the live list names (#2256)
        guard !live.isEmpty, b.connector != .easybank else { return b.connectionOptions }
        var list = b.connectionOptions.filter { $0.via != .enableBanking }
        let catalogue = b.connectionOptions.first { $0.via == .enableBanking }?.psd2Bank
        let candidates = Self.psd2Candidates(live, bankCode: b.bankCode)
        let hit = catalogue.flatMap { c in
            candidates.first { $0.country == c.country && $0.aspsp.caseInsensitiveCompare(c.aspsp) == .orderedSame }
        } ?? matchPsd2BankByName(bankName: b.name, candidates: candidates)
        if let x = hit {
            list.append(MoneyMoneyDbConnectionOption(via: .enableBanking, connector: .enableBanking,
                                                     key: "enablebanking:\(x.country):\(x.aspsp)", psd2Bank: x))
        }
        return list
    }

    /// A German bank code (8 digits) never means a bank of another country with a similar name
    /// (#2256); the core applies the same rule to its built-in catalogue.
    static func psd2Candidates(_ live: [Psd2Bank], bankCode: String) -> [Psd2Bank] {
        guard bankCode.filter(\.isNumber).count == 8 else { return live }
        return live.filter { $0.country == "DE" }
    }

    private func bankBinding(_ b: MoneyMoneyDbBank) -> Binding<String> {
        Binding(
            get: { linkedAccounts(b).isEmpty ? "" : bankChoice[b.mmId] ?? defaultKey(b) },
            set: { bankChoice[b.mmId] = $0 }
        )
    }

    /// The accounts the import links to login `b`, the core's rule (#1437): chosen for import and
    /// going into a new account or one an earlier import owns. One merged into a bank-synced
    /// account still brings its bookings, but no connection for its login. "Neues Konto" goes
    /// where the core sends it: an earlier import or the bank account that one was folded into.
    /// One already under a login is moved only by its own MoneyMoney account.
    private func linkedAccounts(_ b: MoneyMoneyDbBank) -> [MoneyMoneyDbAccount] {
        let owned = Set(preview?.ownedAccountIds ?? [])
        let connected = Set(preview?.connectedAccountIds ?? [])
        // (source, its login, target, may move the target to that login)
        var planned: [(MoneyMoneyDbAccount, Int64, Int64?, Bool)] = []
        for a in preview?.accounts ?? [] {
            let c = binding(a).wrappedValue
            let target = c.target ?? a.reusedAccountId
            guard c.selected, let bank = a.mmBankId, target.map(owned.contains) ?? true else { continue }
            let moves = target.map { !connected.contains($0) || $0 == a.reusedAccountId } ?? true
            planned.append((a, bank, target, moves))
        }
        // an account several sources go into links the login of the first one that may move
        // it (import order); the other sources of that login count too, moving it or not
        var loginOf: [Int64: Int64] = [:]
        for (_, bank, target, moves) in planned where moves {
            if let target, loginOf[target] == nil { loginOf[target] = bank }
        }
        return planned.compactMap { a, bank, target, _ in
            guard bank == b.mmId, target.map({ loginOf[$0] == bank }) ?? true else { return nil }
            return a
        }
    }

    /// Every account linked to the login is closed in MoneyMoney (#1437).
    private func allClosed(_ b: MoneyMoneyDbBank) -> Bool {
        let accounts = linkedAccounts(b)
        return !accounts.isEmpty && accounts.allSatisfy(\.closed)
    }

    /// The preselected connection: the best one, none ("") for a login whose
    /// linked accounts are all closed (#1437).
    private func defaultKey(_ b: MoneyMoneyDbBank) -> String {
        allClosed(b) ? "" : connectionOptions(b).first?.key ?? ""
    }

    /// The connection chosen for a bank (nil = none). A login without a
    /// linked account gets none: the import would leave it empty (#1437).
    private func chosenOption(_ b: MoneyMoneyDbBank) -> MoneyMoneyDbConnectionOption? {
        guard !linkedAccounts(b).isEmpty else { return nil }
        let key = bankChoice[b.mmId] ?? defaultKey(b)
        return connectionOptions(b).first { $0.key == key }
    }

    private var chosenEnableBanking: Bool {
        preview?.banks.contains { chosenOption($0)?.via == .enableBanking } ?? false
    }

    /// The user's own Enable Banking application is set up.
    private var enableBankingReady: Bool {
        model.settingEntry("enablebanking.application_id")?.hasValue == true
            && model.settingEntry("enablebanking.private_key_pem")?.hasValue == true
    }

    private var needsEnableBankingSetup: Bool {
        createConnections && chosenEnableBanking && !enableBankingReady
    }

    private var ebBankNames: String {
        (preview?.banks ?? []).filter { chosenOption($0)?.via == .enableBanking }
            .map(\.name).formatted(.list(type: .and))
    }

    /// The Enable Banking banks of this import with their linked accounts –
    /// shown in the setup so they can be linked while activating the application.
    private var plannedPsd2Links: [MoneyMoneyDbPsd2Connection] {
        guard let p = preview else { return [] }
        return p.banks.filter { chosenOption($0)?.via == .enableBanking }.map { b in
            MoneyMoneyDbPsd2Connection(
                connectionId: -b.mmId, bankName: b.name, created: true,
                accounts: linkedAccounts(b)
                    .map { MoneyMoneyDbPsd2Account(name: $0.name, iban: $0.iban, accountNumber: $0.accountNumber) })
        }
    }

    private func apply(_ p: MoneyMoneyDbPreview) {
        preview = p
        model.loadLivePsd2Banks()
        var c: [Int64: Choice] = [:]
        for a in p.accounts {
            c[a.mmId] = choices[a.mmId]?.refreshed(by: a) ?? Choice.suggested(a)
        }
        choices = c
        // the tree's edits survive a preview read again (statements folder)
        categoryTree = p.categories.isEmpty ? nil
            : categoryTree?.refreshed(categories: p.categories, groupPaths: p.categoryGroupPaths, ambiguousPaths: [])
                ?? MoneyMoneyCategoryTree(categories: p.categories, groupPaths: p.categoryGroupPaths, ambiguousPaths: [])
    }

    // MARK: - Actions

    private func pickFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        // the folder brings the statement PDFs along; a single file is a backup
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.message = String(localized: "Ordner mit Datenbank und Kontoauszügen auswählen – oder eine einzelne Datenbank, z. B. ein Backup (.sqlite)")
        panel.prompt = String(localized: "Auswählen")
        panel.treatsFilePackagesAsDirectories = true
        panel.directoryURL = MoneyMoneyLocations.importDirectory()
        if panel.runModal() == .OK, let url = panel.url {
            fileURL = url
            statementsURL = nil
            stopStatementSearch()
            statementFiles = []
            foundStatementFiles = []
            preview = nil
            choices = [:]
            categoryTree = nil
            bankChoice = [:]
            error = nil
        }
    }

    /// Folder with separately saved statement PDFs (for a backup database).
    private func pickStatementsFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.message = String(localized: "Ordner mit den gesicherten Kontoauszügen (PDF) auswählen – Unterordner werden mit durchsucht")
        panel.prompt = String(localized: "Auswählen")
        panel.directoryURL = MoneyMoneyLocations.statementsPickerDirectory(near: fileURL)
        if panel.runModal() == .OK, let url = panel.url {
            statementsURL = url
            loadPreview(stay: true)
        }
    }

    /// Reads the database quickly (PDFs only at their place) and goes on right away; the
    /// search for the missing PDFs follows in the background (#2260).
    /// `stay` = keep the current step (statements folder changed).
    private func loadPreview(stay: Bool = false) {
        guard fileURL != nil else { return }
        stopStatementSearch()
        guard let pin = model.pinVault() else { return }
        loading = true; error = nil
        Task {
            let result = await readPreview(files: statementFiles, scanChecksums: false, pin: pin)
            loading = false
            guard model.isCurrent(pin) else { return }
            switch result {
            case .success(let p):
                apply(p)
                if !stay { go(.accounts) }
                startStatementSearch(p, pin: pin)
            case .failure(let e):
                if case CoreError.Authentication(let m) = e { error = m } else { error = describe(e) }
            }
        }
    }

    private func readPreview(files: [String], scanChecksums: Bool, pin: VaultPin, observer: ImportProgressRelay? = nil) async -> Result<MoneyMoneyDbPreview, Error> {
        guard let url = fileURL else { return .failure(CancellationError()) }
        let statements = statementsURL
        let pw = password
        return await Result(catchingAsync: {
            try await pin.run { vault in
                try withSecurityScope(url, statements) {
                    try vault.previewMoneymoneyDatabaseWithProgress(
                        path: url.path, password: pw,
                        statementsDir: (statements ?? MoneyMoneyLocations.autoStatementsDirectory(near: url))?.path,
                        extraStatementFiles: files, scanChecksums: scanChecksums, observer: observer)
                }
            }
        })
    }

    /// Looks for the PDFs `p` misses on this Mac, then reads the database again with the
    /// files found and the checksum search in the statements folder (#2260).
    private func startStatementSearch(_ p: MoneyMoneyDbPreview, pin: VaultPin? = nil) {
        stopStatementSearch()
        guard p.statementCount > 0, p.statementsFound < p.statementCount, model.demoDbPreview == nil else { return }
        guard let pin = pin ?? model.pinVault() else { return }
        let id = UUID()
        statementSearchID = id
        foundStatementFiles = []
        let before = p.statementsFound
        statementPhaseStart = Date()
        statementSearch = .searching(.init())
        statementSearchTask = Task {
            let found = await MoneyMoneyStatementSearch.run(missing: p.missingStatementFilenames) { progress in
                if statementSearchID == id, case .searching = statementSearch { statementSearch = .searching(progress) }
            }
            guard statementSearchID == id else { return }
            guard !Task.isCancelled else { statementSearch = .cancelled; return }
            statementPhaseStart = Date()
            statementSearch = .checking
            let files = Array(Set(statementFiles + found)).sorted()
            foundStatementFiles = files
            progress.value = MoneyMoneyDbImportProgress(fraction: 0, accountIndex: 0, accountCount: 0, accountName: "", bookingsDone: 0, bookingsTotal: 0, documentsDone: 0, documentsTotal: 0)
            let result = await readPreview(files: files, scanChecksums: true, pin: pin, observer: ImportProgressRelay(state: progress))
            guard statementSearchID == id, model.isCurrent(pin) else { return }
            guard !Task.isCancelled else { statementSearch = .cancelled; return }
            if case .success(let checked) = result {
                statementFiles = files
                apply(checked)
                statementSearch = .done(added: Int(checked.statementsFound) - Int(before))
            } else {
                statementSearch = .done(added: 0)
            }
        }
    }

    private func stopStatementSearch() {
        statementSearchID = UUID()
        statementSearchTask?.cancel()
        statementSearchTask = nil
        statementSearch = .idle
    }

    private func runImport() {
        guard let url = fileURL, let preview, !loading else { return }
        error = nil
        // a reloaded preview (statements folder) can leave a target to choose (#1993)
        guard Choice.ready(choices.values) else { go(.accounts); return }
        // the import looks for the PDFs itself (with the files found so far)
        let extraFiles = Array(Set(statementFiles + foundStatementFiles)).sorted()
        stopStatementSearch()
        if model.demoDbPreview != nil {
            // demo: nothing to read – show what the summary looks like
            result = Self.demoResult(preview, statements: importStatements, psd2: plannedPsd2Links)
            password = ""
            step = .done
            return
        }
        if let refusal = AppModel.ownVaultRefusal { error = refusal; return }
        let options = MoneyMoneyDbImportOptions(
            accounts: preview.accounts.map { a in
                let c = choices[a.mmId] ?? Choice.suggested(a)
                return MoneyMoneyDbAccountChoice(mmId: a.mmId, import: c.selected, kind: c.kind, targetAccountId: c.target)
            },
            importCategories: importCategories,
            importNotes: importNotes,
            createConnections: createConnections,
            importGroups: importGroups,
            importStatements: importStatements,
            statementsDir: (statementsURL ?? MoneyMoneyLocations.autoStatementsDirectory(near: url))?.path,
            bankChoices: preview.banks.map { MoneyMoneyDbBankChoice(mmBankId: $0.mmId, connection: chosenOption($0)) },
            importTransferTemplates: importTemplates && preview.transferTemplateCount > 0,
            extraStatementFiles: extraFiles,
            categoryEdits: importCategories ? categoryTree?.categoryEdits ?? [] : [])
        let statements = statementsURL
        let pw = password
        progress.value = MoneyMoneyDbImportProgress(fraction: 0, accountIndex: 0, accountCount: 0, accountName: "", bookingsDone: 0, bookingsTotal: 0, documentsDone: 0, documentsTotal: 0)
        let observer = ImportProgressRelay(state: progress)
        relay = observer
        cancelling = false
        let from = step
        step = .importing
        Task {
            let result = await Result(catchingAsync: {
                try await model.requireVaultOffMain { vault in
                    try withSecurityScope(url, statements) {
                        try vault.importMoneymoneyDatabaseWithProgress(path: url.path, password: pw, options: options, observer: observer)
                    }
                }
            })
            relay = nil
            // after a cancel or an error the assistant goes back, ready for another try
            let wasCancelled = cancelling
            cancelling = false
            switch result {
            case .success(let r):
                password = ""
                self.result = r
                model.finishMoneyMoneyDbImport(r)
                step = .done
            case .failure where wasCancelled:
                step = from
                error = String(localized: "Import abgebrochen – es wurde nichts übernommen.")
            case .failure(let e):
                step = from
                if case CoreError.Authentication(let m) = e { error = m } else { error = describe(e) }
            }
        }
    }

    /// What the result looks like, for the demo (nothing is read or stored).
    private static func demoResult(_ p: MoneyMoneyDbPreview, statements: Bool, psd2: [MoneyMoneyDbPsd2Connection]) -> MoneyMoneyDbImportResult {
        MoneyMoneyDbImportResult(
            accountsCreated: UInt32(p.accounts.count), accountsMerged: 0, groupsCreated: 2, bookingsNew: p.totalBookings,
            bookingsDuplicates: 0, bookingsEnriched: 0, pendingSkipped: p.pendingBookings, notesImported: p.notesCount,
            categoriesCreated: UInt32(p.categoryPaths.count), connectionsCreated: 4, connectionsExisting: 0,
            banksSkippedUnsupported: 1, banksSkippedNames: ["Musterbank"], documentsImported: statements ? p.statementsFound : 0, documentsExisting: 0,
            documentsMissing: 0, documentsMismatched: 0, documentsTooLarge: 0, documentsUnlisted: 0, holdingsImported: 3,
            rulesCreated: 0, rulesDisabled: 0,
            transferTemplatesCreated: p.transferTemplateCount, transferTemplatesExisting: 0, transferTemplatesSkipped: 0,
            accountChecks: p.accounts.map { a in
                MoneyMoneyDbAccountCheck(mmId: a.mmId, accountId: 0, name: a.name, currency: a.currency, mmBookings: a.bookingCount,
                                         foundBookings: a.bookingCount, deletedBookings: 0, otherBookings: 0,
                                         mmBalanceCents: a.computedBalanceCents, mmBalanceShown: true,
                                         girocrabBalanceCents: a.computedBalanceCents, balanceFromBank: false, ok: true)
            },
            psd2Connections: psd2,
            bookingIssues: [MoneyMoneyDbBookingIssue(mmAccountKey: p.accounts.first.map { String($0.mmId) } ?? "",
                                                     account: p.accounts.first?.name ?? "", bookingDate: "2026-03-07",
                                                     amountCents: -15_000, currency: "EUR", name: "Kaufhaus Muster",
                                                     kind: .splitSumDiffers)])
    }
}

/// The running import's progress, for the view (main actor only).
@MainActor @Observable
final class ImportProgressState {
    var value = MoneyMoneyDbImportProgress(fraction: 0, accountIndex: 0, accountCount: 0, accountName: "", bookingsDone: 0, bookingsTotal: 0, documentsDone: 0, documentsTotal: 0)
}

/// Receives the core's progress on the importing thread, passes it on to the
/// view (at most ~20 times a second) and tells the core when to cancel.
final class ImportProgressRelay: MoneyMoneyImportObserver, @unchecked Sendable {
    private let lock = NSLock()
    private var cancelled = false
    private var lastSent = Date.distantPast
    private var lastAccount: UInt32 = .max
    private let state: ImportProgressState

    init(state: ImportProgressState) { self.state = state }

    func cancel() {
        lock.lock(); cancelled = true; lock.unlock()
    }

    func progress(progress: MoneyMoneyDbImportProgress) -> Bool {
        lock.lock()
        let now = Date()
        // the preview's checksum search has no account or fraction: its last count comes right
        // after the one before and would fall to the throttle (#3278)
        let searched = progress.accountCount == 0 && progress.documentsTotal > 0 && progress.documentsDone == progress.documentsTotal
        let send = searched || progress.accountIndex != lastAccount || progress.fraction >= 1 || now.timeIntervalSince(lastSent) > 0.05
        if send { lastSent = now; lastAccount = progress.accountIndex }
        let go = !cancelled
        lock.unlock()
        if send {
            let state = state
            Task { @MainActor in state.value = progress }
        }
        return go
    }
}

/// Opens the security scope of the picked database and statements folder around `body`.
private func withSecurityScope<T>(_ url: URL, _ statements: URL?, _ body: () throws -> T) rethrows -> T {
    let ok = url.startAccessingSecurityScopedResource()
    defer { if ok { url.stopAccessingSecurityScopedResource() } }
    let ok2 = statements?.startAccessingSecurityScopedResource() ?? false
    defer { if ok2 { statements?.stopAccessingSecurityScopedResource() } }
    return try body()
}

extension AppModel {
    func finishMoneyMoneyDbImport(_ r: MoneyMoneyDbImportResult) {
        reloadAll()
        if !r.psd2Connections.isEmpty { psd2LinkHints = r.psd2Connections }
        toast = String(localized: "Import: \(r.bookingsNew) Buchungen in \(r.accountsCreated + r.accountsMerged) Konten importiert")
            + (r.bookingsDuplicates > 0 ? String(localized: ", \(r.bookingsDuplicates) bereits vorhanden") : "")
    }
}

extension AppModel {
    /// Invented MoneyMoney database (public example IBANs, fictional names) for
    /// `--demo-sheet moneymoney-db` screenshots.
    static func demoMoneyMoneyDbPreview(existingGiro: Account?) -> MoneyMoneyDbPreview {
        func acc(_ id: Int64, _ name: String, _ bank: String, _ code: String, iban: String = "", number: String = "", currency: String = "EUR",
                 kind: AccountKind, portfolio: Bool = false, existing: Account? = nil, count: UInt32, pending: UInt32 = 0,
                 from: String?, to: String?, balance: Int64, group: String = "Privat", bankId: Int64? = nil) -> MoneyMoneyDbAccount {
            MoneyMoneyDbAccount(mmId: id, name: name, iban: iban, accountNumber: number, currency: currency, bankCode: code, bankName: bank,
                                owner: "Max Mustermann", groupName: group, mmBankId: bankId, isPortfolio: portfolio, suggestedKind: kind,
                                existingAccountId: existing?.id, existingAccountName: existing?.name, bookingCount: count, changedBookingCount: 0,
                                newBookingCount: count, pendingCount: pending, holdingCount: portfolio ? 3 : 0,
                                notesCount: 0, firstDate: from, lastDate: to, statementCount: kind == .checking ? 48 : 0, computedBalanceCents: balance,
                                balanceSource: "Anfangssaldo laut Saldenverlauf der Datenbank + Umsätze", closed: false,
                                reusedAccountId: nil)
        }
        let accounts = [
            acc(1, "Girokonto", "comdirect", "20041111", iban: "DE89370400440532013000", kind: .checking, existing: existingGiro,
                count: 4812, pending: 3, from: "2009-04-01", to: "2026-11-09", balance: 3_245_18, bankId: 1),
            acc(2, "Visa-Karte", "comdirect", "20041111", number: "4871 •••• 1234", kind: .creditCard, count: 1204, pending: 2,
                from: "2011-02-14", to: "2026-11-08", balance: -412_90, bankId: 1),
            acc(3, "Tagesgeld", "1822direkt", "50050201", iban: "DE02120300000000202051", kind: .savings, count: 96,
                from: "2014-06-30", to: "2026-10-31", balance: 12_500_00, group: "Sparen", bankId: 2),
            acc(4, "Depot", "comdirect", "20041111", number: "123456789", kind: .brokerage, portfolio: true, count: 0,
                from: nil, to: nil, balance: 0, group: "Sparen", bankId: 1),
            acc(5, "PayPal", "PayPal", "", number: "max@example.com", kind: .paymentService, count: 640,
                from: "2013-08-02", to: "2026-11-05", balance: 23_45, bankId: 3),
            acc(6, "Reisekasse USD", "Musterbank", "12345678", number: "1000200", currency: "USD", kind: .checking, count: 38,
                from: "2019-07-10", to: "2025-09-22", balance: 310_75, group: "", bankId: 4),
            acc(7, "C24 Smartkonto", "C24 Bank", "50024024", iban: "DE02500105170137075030", kind: .checking, count: 57,
                from: "2024-03-01", to: "2026-11-07", balance: 1_840_12, group: "Ferienwohnung", bankId: 5),
        ]
        func direct(_ via: MoneyMoneyDbConnectionVia, _ kind: ConnectorKind, _ key: String) -> MoneyMoneyDbConnectionOption {
            MoneyMoneyDbConnectionOption(via: via, connector: kind, key: key, psd2Bank: nil)
        }
        let banks = [
            MoneyMoneyDbBank(mmId: 1, bankCode: "20041111", name: "comdirect", loginName: "12345678", customerId: "12345678",
                             connector: .comdirect, existingConnectionId: nil, accountCount: 3,
                             connectionOptions: [direct(.ownApi, .comdirect, "comdirect")]),
            MoneyMoneyDbBank(mmId: 2, bankCode: "50050201", name: "1822direkt", loginName: "max.mustermann", customerId: "",
                             connector: .direkt1822, existingConnectionId: nil, accountCount: 1,
                             connectionOptions: [direct(.finTs, .direkt1822, "direkt1822")]),
            MoneyMoneyDbBank(mmId: 3, bankCode: "", name: "PayPal", loginName: "max@example.com", customerId: "",
                             connector: .payPal, existingConnectionId: nil, accountCount: 1,
                             connectionOptions: [direct(.ownApi, .payPal, "paypal")]),
            MoneyMoneyDbBank(mmId: 4, bankCode: "12345678", name: "Musterbank", loginName: "mustermann", customerId: "",
                             connector: nil, existingConnectionId: nil, accountCount: 1, connectionOptions: []),
            // no own connector, but reachable through Enable Banking (PSD2)
            MoneyMoneyDbBank(mmId: 5, bankCode: "50024024", name: "C24 Bank", loginName: "max.mustermann", customerId: "",
                             connector: nil, existingConnectionId: nil, accountCount: 1,
                             connectionOptions: psd2Catalog().filter { $0.aspsp == "C24" }.map {
                                 MoneyMoneyDbConnectionOption(via: .enableBanking, connector: .enableBanking,
                                                              key: "enablebanking:\($0.country):\($0.aspsp)", psd2Bank: $0)
                             }),
        ]
        let categories = ["Gehalt", "Haushalt › Lebensmittel", "Haushalt › Drogerie", "Wohnen › Miete", "Wohnen › Nebenkosten › Strom",
                          "Mobilität › Tanken", "Mobilität › ÖPNV", "Freizeit › Restaurants", "Freizeit › Sport", "Versicherungen",
                          "Steuern", "Reisen", "Abos", "Gesundheit", "Geschenke", "Sparen"]
        // the database has "Strom" twice (main home and holiday flat) and "Abos" / "ABOS" (#2260)
        let extra = ["Wohnen › Nebenkosten › Strom", "ABOS"]
        func cat(_ id: Int, _ path: String) -> MoneyMoneyDbCategory {
            let twin = id > categories.count
            let account: Int64 = twin && path.hasPrefix("Wohnen") ? 7 : (id % 3 == 0 ? 2 : 1)
            let count = UInt32(12 + (id * 37) % 180)
            let who: [String] = switch path {
            case "Wohnen › Nebenkosten › Strom": twin ? ["Ostsee Energie GmbH"] : ["Stadtwerke Musterstadt", "Strom Muster AG"]
            case "Abos": ["Streaming AG", "Zeitungsverlag Muster", "Cloud Speicher GmbH"]
            case "ABOS": ["Musik Abo GmbH"]
            case "Gehalt": ["Arbeitgeber GmbH"]
            default: ["Kaufhaus Muster", "REWE Markt", "Bäckerei Schmidt"]
            }
            return MoneyMoneyDbCategory(sourceId: Int64(id), path: path.components(separatedBy: " › "), bookingCount: count,
                                        firstDate: twin ? "2024-03-15" : "2011-01-03", lastDate: "2026-11-02", hasRule: id % 2 == 0,
                                        accounts: [MoneyMoneyDbCategoryAccount(mmId: account, bookingCount: count)],
                                        counterparties: who)
        }
        let items = (categories + extra).enumerated().map { cat($0.offset + 1, $0.element) }
        return MoneyMoneyDbPreview(accounts: accounts, banks: banks, categoryPaths: categories + extra,
                                   totalBookings: accounts.reduce(0) { $0 + $1.bookingCount },
                                   pendingBookings: 5, notesCount: 312, splitParts: 14,
                                   dateRangeStart: "2009-04-01", dateRangeEnd: "2026-11-09", replacesStarterCategories: true,
                                   ambiguousCategoryPaths: ["Wohnen › Nebenkosten › Strom", "Abos"], categories: items,
                                   categoryGroupPaths: [["Haushalt"], ["Wohnen"], ["Wohnen", "Nebenkosten"], ["Mobilität"], ["Freizeit"]],
                                   databasePath: "Import.sqlite",
                                   statementCount: accounts.reduce(0) { $0 + $1.statementCount }, statementsDir: "Statements",
                                   statementsFound: accounts.reduce(0) { $0 + $1.statementCount }, statementsBytes: 38_400_000, missingStatementFilenames: [],
                                   transferTemplateCount: 4, ownedAccountIds: [], connectedAccountIds: [])
    }
}

#endif
