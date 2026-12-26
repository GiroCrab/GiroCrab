import SwiftUI
import GiroCrabCore

/// FinTS login form of the "Bank hinzufügen" assistant; for "Andere FinTS-Bank"
/// with preset picker and manual BLZ / FinTS URL.
/// Any FinTS 3.0 PIN/TAN bank works: pick a preset, search for it, or type an
/// 8-digit BLZ (or paste a German IBAN) – name and FinTS URL are then filled in
/// from the built-in bank directory. The URL stays editable for custom banks.
struct FinTsAddForm: View {
    @Environment(AppModel.self) private var model
    /// Bank chosen in the search picker (pre-fills BLZ, name and URL).
    var prefill: BankSearchResult? = nil
    var onAdded: () -> Void = {}
    /// Inside the "Bank hinzufügen" assistant: no own button (see `AddBankSubmit`).
    var submit: AddBankSubmit? = nil

    @State private var presets = fintsPresets()
    @State private var presetID = "custom"
    @State private var blz = ""
    @State private var url = ""
    @State private var bankName = ""
    @State private var login = ""
    @State private var tanMedium = ""
    @State private var customerID = ""
    /// Bank found in the directory for the current BLZ.
    @State private var found: FinTsBankInfo?
    /// The URL we filled in ourselves; typing anything else marks it as user-edited.
    @State private var autoURL = ""
    @State private var urlEdited = false

    private var preset: FinTsPreset? { presets.first { $0.id == presetID } }
    private var blzValid: Bool { blz.count == 8 && blz.allSatisfy(\.isASCII) && blz.allSatisfy(\.isNumber) }
    private var urlValid: Bool { url.hasPrefix("https://") && url.count > 9 && !url.contains(where: \.isWhitespace) }
    /// Banks that use BestSign / need a TAN medium name and (Postbank) the Postbank ID.
    private var bankName_lc: String { (found?.name ?? bankName).lowercased() }
    private var isPostbank: Bool { bankName_lc.contains("postbank") }
    /// Consorsbank (BLZ 76030080, former DAB 70120400): the FinTS login is the
    /// account number + "001", not the web login.
    private var isConsors: Bool { blz == "76030080" || blz == "70120400" || bankName_lc.contains("consors") }
    /// Miles & More credit card: Deutsche Bank's own bank code for the cards.
    private var isMilesAndMore: Bool { blz == "50070439" }
    /// Deutsche Bank accounts (not the Miles & More cards): login with the Deutsche Bank
    /// ID, and wherever the app asks for the "PIN" it means that ID's password.
    private var isDeutscheBank: Bool { !isMilesAndMore && bankName_lc.contains("deutsche bank") }
    private var needsMediumHint: Bool {
        isPostbank || bankName_lc.contains("deutsche bank") || bankName_lc.contains("norisbank")
    }
    /// What the later "PIN" prompt means (#1566): many banks want the web-login password,
    /// not the banking app's PIN. Deutsche Bank / Miles & More explain it in their own line.
    static func secretHint(blz: String, bankName: String) -> String {
        if blz == "50070439" || bankName.lowercased().contains("deutsche bank") { return "" }
        return String(localized: "Fragt GiroCrab beim Abruf nach der PIN, ist die PIN oder das Passwort Ihres Online-Bankings gemeint – bei vielen Banken das Passwort der Web-Anmeldung, nicht die PIN der Banking-App. Nach mehreren Fehlversuchen sperrt die Bank den Zugang; im Zweifel bei der Bank nachfragen.")
    }
    private var canAdd: Bool {
        blzValid && urlValid && !login.trimmingCharacters(in: .whitespaces).isEmpty
            // the bank rejects every login without the TAN medium name
            && (!isMilesAndMore || !tanMedium.trimmingCharacters(in: .whitespaces).isEmpty)
    }

    /// Opened by the user, or because the address was changed.
    @State private var showAdvanced = false

    /// The bank came from the search: BLZ and address are fixed by the directory.
    private var known: Bool { prefill != nil && found != nil }

    /// Sections of their own (the assistant does not wrap this form):
    /// known bank – "Bank" (read-only), "Anmeldung", collapsible "Erweitert";
    /// "Andere FinTS-Bank" – "Bank" with BLZ and address to fill in, "Anmeldung".
    var body: some View {
        Section {
            if known {
                LabeledContent("Bankleitzahl", value: blz)
                LabeledContent("Verfahren", value: String(localized: "FinTS 3.0 mit PIN und TAN"))
            } else {
                if presets.count > 1 {
                    Picker("Vorlage", selection: $presetID) {
                        ForEach(presets, id: \.id) { Text($0.name).tag($0.id) }
                    }
                    .onChange(of: presetID) { _, _ in
                        guard let p = preset else { return }
                        bankName = p.id == "custom" ? "" : p.name
                        // the directory hit belongs to the previous BLZ: the preset's name is not its name
                        found = nil
                        urlEdited = false
                        autoURL = p.url
                        url = p.url
                        blz = p.blz
                        lookup()
                    }
                }
                TextField("Bankleitzahl", text: $blz, prompt: Text("8 Ziffern oder IBAN"))
                    .autocorrectionDisabled()
                    .onChange(of: blz) { _, _ in
                        // a pasted German IBAN becomes its BLZ (characters 5–12)
                        if let b = blzFromBankInput(input: blz), b != blz { blz = b; return }
                        lookup()
                    }
                if let f = found { LabeledContent("Bank", value: f.name) }
                urlField
            }
        } header: {
            Text("Bank").appSectionHeader()
        } footer: {
            if !known { bankFooter }
        }
        .onAppear { apply(prefill) }
        .onChange(of: prefill?.id) { _, _ in apply(prefill) }
        .onChange(of: canAdd, initial: true) { _, ok in submit?.update(ok, commit) }

        Section {
            TextField("Anmeldename", text: $login, prompt: Text(isPostbank ? "Postbank ID" : isMilesAndMore || isDeutscheBank ? "Deutsche Bank ID" : isConsors ? "Kontonummer (10-stellig) + 001" : "z. B. VR-NetKey oder Kontonummer"))
                .autocorrectionDisabled()
                .sensitive() // VR-NetKey, account numbers, bank IDs
            TextField("TAN-Medium", text: $tanMedium, prompt: Text(isMilesAndMore ? "Gerätename aus BestSign" : "Optional"))
                .autocorrectionDisabled()
            TextField("Kunden-ID", text: $customerID, prompt: Text("Optional"))
                .autocorrectionDisabled()
                .sensitive()
            if submit == nil {
                Button("Bank hinzufügen") { commit() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!canAdd)
            }
        } header: {
            Text("Anmeldung").appSectionHeader()
        } footer: {
            VStack(alignment: .leading, spacing: 8) {
                // in the footer, not as a row: no box in a box (HIG)
                if model.demoActive || blz == "99999999" { DemoHintBanner(style: .credentials) { login = "demo" } }
                AddFormFooter(lines: [
                    isConsors ? String(localized: "Consorsbank: Als Anmeldename die 10-stellige Kontonummer des Verrechnungskontos (mit führenden Nullen) gefolgt von 001 verwenden, z. B. 0001234567001 – nicht den Anmeldenamen der Website. Ein falscher Anmeldename wird als „PIN ungültig“ gemeldet.") : "",
                    isMilesAndMore ? String(localized: "Miles & More: Mit der Deutsche Bank ID und dem Passwort der Kreditkarte anmelden. Als TAN-Medium den Gerätenamen aus der BestSign-Verwaltung eintragen – ohne ihn lehnt die Bank die Anmeldung ab.") : "",
                    isPostbank ? String(localized: "Postbank: Als Anmeldename die Postbank ID verwenden, nicht die Kontonummer.") : "",
                    isDeutscheBank ? String(localized: "Deutsche Bank: Als Anmeldename die Deutsche Bank ID verwenden. Wo GiroCrab nach der PIN fragt, das Kennwort der Deutsche Bank ID eingeben, nicht die Online Banking PIN.") : "",
                    Self.secretHint(blz: blz, bankName: found?.name ?? bankName),
                    isMilesAndMore ? "" : needsMediumHint
                        ? String(localized: "Fordert die Bank ein TAN-Medium (Fehler 9210), tragen Sie den Gerätenamen aus der BestSign- oder App-Verwaltung ein.")
                        : String(localized: "Das TAN-Medium brauchen Sie nur, wenn die Bank danach fragt."),
                ])
            }
        }

        if known {
            Section(isExpanded: $showAdvanced) {
                LabeledContent {
                    urlField.labelsHidden()
                } label: {
                    Text("FinTS-Adresse")
                    Text("Aus dem Bankverzeichnis der Deutschen Kreditwirtschaft. Nur ändern, wenn Ihre Bank eine andere angibt.")
                }
            } header: {
                Text("Erweitert").appSectionHeader()
            }
        }
    }

    /// "Andere FinTS-Bank": what is wrong, or where the address comes from.
    @ViewBuilder private var bankFooter: some View {
        Group {
            if (!blz.isEmpty && !blzValid) || (!url.isEmpty && !urlValid) {
                Label("Bankleitzahl: genau 8 Ziffern · FinTS-Adresse: beginnt mit https://", systemImage: "exclamationmark.triangle")
                    .foregroundStyle(Theme.warning)
            } else if blzValid, found == nil {
                Text("Diese Bankleitzahl steht nicht im Verzeichnis. Tragen Sie die FinTS-Adresse Ihrer Bank selbst ein.")
                    .foregroundStyle(.secondary)
            } else if let n = preset?.note, !n.isEmpty {
                Text(n).foregroundStyle(.secondary)
            }
        }
        .appFont(.caption)
        .leadingFooter()
    }

    private var urlField: some View {
        TextField("FinTS-Adresse", text: $url, prompt: Text("https://…"))
            .autocorrectionDisabled()
            .onChange(of: url) { _, new in
                if new != autoURL { urlEdited = true; showAdvanced = true }
            }
    }

    private func commit() {
        let name = bankName.trimmingCharacters(in: .whitespaces)
        model.addFinTsConnection(name: name.isEmpty ? "FinTS-Bank \(blz)" : name, blz: blz, url: url, login: login, tanMedium: tanMedium, customerID: customerID)
        login = ""
        tanMedium = ""
        customerID = ""
        onAdded()
    }

    private func apply(_ r: BankSearchResult?) {
        guard let r, r.mode == .finTs else { return }
        // Found by name without a bank code (comdirect): its preset says what to enter.
        presetID = r.blz.isEmpty && !r.url.isEmpty
            ? (presets.first { $0.blz.isEmpty && $0.url == r.url }?.id ?? "custom")
            : "custom"
        bankName = r.name
        autoURL = r.url
        urlEdited = false
        url = r.url
        blz = r.blz
        lookup()
    }

    /// The bank name after a BLZ change. A name the directory filled in (`filled`) follows the
    /// directory: the new hit's name, or empty once the BLZ is unknown, so no hint or connection
    /// name of the previous bank stays. A preset's or search hit's own name stays.
    static func bankName(_ name: String, filled: String?, found: String?, presetName: String?, custom: Bool) -> String {
        guard let found else { return name == filled ? "" : name }
        return name.isEmpty || name == filled || name == presetName || custom ? found : name
    }

    /// Fills in name and URL from the directory once a full BLZ is typed.
    private func lookup() {
        guard blzValid, let info = lookupFintsBankByBlz(blz: blz) else {
            // BLZ no longer matches: drop what we filled in ourselves
            if found != nil {
                bankName = Self.bankName(bankName, filled: found?.name, found: nil, presetName: preset?.name, custom: presetID == "custom")
                found = nil
                if !urlEdited, url == autoURL { url = ""; autoURL = "" }
            }
            return
        }
        bankName = Self.bankName(bankName, filled: found?.name, found: info.name, presetName: preset?.name, custom: presetID == "custom")
        found = info
        if !urlEdited || url.isEmpty {
            autoURL = info.url
            url = info.url
            urlEdited = false
        }
    }
}
