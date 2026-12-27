import SwiftUI
import UniformTypeIdentifiers
import GiroCrabCore

// Preparing and submitting a collection (GitHub #143).

/// A `pain.008` file handed to `.fileExporter`.
struct XMLFileDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.xml] }
    var data: Data
    init(data: Data) { self.data = data }
    init(configuration: ReadConfiguration) throws { data = configuration.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) -> FileWrapper { FileWrapper(regularFileWithContents: data) }
}

struct CollectionSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.textScale) private var textScale
    @Environment(\.reportRedaction) private var redaction
    #if os(iOS)
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.verticalSizeClass) private var heightClass
    /// The largest text sizes: everything below each other, title and buttons scroll with the list.
    private var largeText: Bool { typeSize.isAccessibilitySize }
    /// iPhone in portrait and the iPad's sheet: purpose and amount go below the debtor, beside the name they leave it no width.
    private var stacked: Bool { largeText || (sizeClass == .compact && heightClass == .regular) }
    #else
    private let largeText = false
    private let stacked = false
    #endif
    @State private var due = Calendar.current.date(byAdding: .day, value: 5, to: Date()) ?? Date()
    @State private var exporting: DebitFile?
    @State private var b2bConfirmed = false
    @State private var pin = ""

    private var included: [CollectionLine] { model.collectionLines.filter(\.included) }
    private var invalid: Int { included.filter { $0.cents == nil }.count }
    private var totalCents: Int64 { included.compactMap(\.cents).reduce(0, +) }

    var body: some View {
        ScrollViewReader { proxy in
            sheet.onChange(of: model.mandateError) {
                // the row above the buttons: the one at the top would push it out of view
                if largeText { proxy.scrollTo("error", anchor: .top) }
            }
        }
    }

    @ViewBuilder private var sheet: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            if !largeText {
                HStack { header }.padding(20)
                Divider()
            }
            if model.collectionFiles.isEmpty {
                List {
                    if largeText { header }
                    ForEach($model.collectionLines) { $line in
                        let row = largeText ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10))
                            : AnyLayout(HStackLayout(alignment: stacked ? .top : .center, spacing: 10))
                        row {
                            Toggle(redaction.masking(line.mandate.debtorName), isOn: $line.included).labelsHidden()
                            VStack(alignment: .leading, spacing: 2) {
                                Text(line.mandate.debtorName).fontWeight(ViewLayout.rowTitleWeight).sensitive()
                                Text("\(line.mandate.reference) · \(line.mandate.sequenceText)")
                                    .appFont(.caption).foregroundStyle(Theme.secondary).sensitive()
                                if let pending = line.mandate.pendingDueDate() {
                                    Text("bereits eingereicht, fällig am \(DateText.medium(pending))")
                                        .appFont(.caption).foregroundStyle(Theme.warning)
                                }
                                if stacked { fields($line).padding(.top, 6) }
                            }
                            if !stacked {
                                Spacer()
                                fields($line)
                            }
                        }
                        .fixedSize(horizontal: false, vertical: stacked)  // the list must not squeeze the hint
                    }
                    if largeText { footer.buttonStyle(.borderless) }
                }
                .listStyle(.inset)
            } else {
                filesList
            }
            if !largeText {
                errorLabel.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 20).padding(.top, 8)
            }
            if model.orderStartWaiting { OrderStartWaitingLine() }
            if !largeText {
                Divider()
                HStack { footer }.padding(14)
            }
        }
        #if os(macOS)
        .frame(minWidth: 720 * textScale, idealWidth: 820 * textScale, minHeight: 460 * textScale, idealHeight: 560 * textScale)
        #endif
        .fileExporter(isPresented: Binding(get: { exporting != nil }, set: { if !$0 { exporting = nil } }),
                      document: XMLFileDocument(data: Data((exporting?.xml ?? "").utf8)), contentType: .xml,
                      defaultFilename: exporting?.fileName ?? "lastschrift.xml") { _ in exporting = nil }
    }

    /// With the largest text a row at both ends of the list: seen when the form opens again and after a tap on a button.
    @ViewBuilder private var errorLabel: some View {
        if let error = model.mandateError {
            Label(error, systemImage: "exclamationmark.triangle.fill")
                .appFont(.callout).foregroundStyle(Theme.negative)
                .fixedSize(horizontal: false, vertical: largeText)
        }
    }

    @ViewBuilder private var header: some View {
        Text("Einzug vorbereiten").appFont(.title2, weight: .semibold)
        if largeText { errorLabel }
        if !largeText { Spacer() }
        DatePicker("Fälligkeit", selection: $due, in: Date()..., displayedComponents: .date)
            .onChange(of: due) { _, _ in model.collectionFiles = [] }
    }

    @ViewBuilder private func fields(_ line: Binding<CollectionLine>) -> some View {
        if line.wrappedValue.mandate.nextSequence == "RCUR" {
            Toggle("Letzter Einzug", isOn: line.lastCollection)
                #if os(macOS)
                .toggleStyle(.checkbox)
                #endif
                .help("Setzt den Folgetyp FNAL; danach wird das Mandat deaktiviert.")
        }
        let layout = largeText ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
        layout {
            TextField("Zweck", text: line.purpose)
                .textFieldStyle(.roundedBorder).frame(width: stacked ? nil : 180 * textScale)
            TextField("Betrag", text: line.amountText)
                .textFieldStyle(.roundedBorder).multilineTextAlignment(.trailing)
                .frame(width: largeText ? nil : 90 * textScale)
                .foregroundStyle(line.wrappedValue.included && line.wrappedValue.cents == nil ? Theme.negative : Theme.text)
        }
    }

    private var filesList: some View {
        List {
            if largeText { header }
            Section {
                ForEach(model.collectionFiles, id: \.fileName) { f in
                    let row = largeText ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
                    row {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(f.fileName).fontWeight(ViewLayout.rowTitleWeight)
                            Text("\(f.scheme.title) · \(f.sequence) · \(f.count) Lastschriften · \(Money.format(f.totalCents))")
                                .appFont(.caption).foregroundStyle(Theme.secondary).sensitive(.amounts)
                        }
                        if !largeText { Spacer() }
                        Button("Sichern …", systemImage: "square.and.arrow.down") { exporting = f }
                    }
                }
            } header: { Text("Dateien").appSectionHeader() }
            if model.canSubmitDebits {
                Section {
                    // not while a submit click waits for the policy check: it has the tick and the PIN of the click
                    if model.collectionFiles.contains(where: { $0.scheme == .b2b }) {
                        Toggle("Die B2B-Mandate sind bei den Banken der Zahlungspflichtigen hinterlegt", isOn: $b2bConfirmed)
                            #if os(macOS)
                            .toggleStyle(.checkbox)
                            #endif
                            .disabled(model.transferBusy)
                    }
                    if !model.debitPinStored {
                        SecureField("Banking-PIN", text: $pin, prompt: Text("wird nicht gespeichert"))
                            .disabled(model.transferBusy)
                    }
                    Text("GiroCrab reicht jede Datei bei der Bank ein; du bestätigst jede mit einer TAN. Danach stehen die Einzüge unter „Geplant“ und die Mandate laufen als Folgeeinzug weiter. Die Bank prüft Mandate und Gläubiger-ID selbst.")
                        .appFont(.callout).foregroundStyle(Theme.secondary)
                } header: { Text("Bei der Bank einreichen").appSectionHeader() }
            }
            Section {
                Text("Alternativ reichst du die Dateien selbst bei deiner Bank ein (Banking-Portal, Datei-Upload) und markierst die Mandate danach als eingezogen, damit der nächste Einzug als Folgeeinzug läuft.")
                    .appFont(.callout).foregroundStyle(Theme.secondary)
            }
            if largeText { footer.buttonStyle(.borderless) }
        }
        .listStyle(.inset)
    }

    /// Rows of the list with the largest text (`Group`: one row per button), else a bar.
    private var footer: some View {
        Group {
            if largeText { errorLabel.id("error") }
            if model.collectionFiles.isEmpty {
                Text("\(included.count) Lastschriften · \(Money.format(totalCents))").appFont(.callout).foregroundStyle(Theme.secondary).sensitive(.amounts)
            }
            if !largeText { Spacer() }
            Button("Schließen", role: .cancel) { model.showCollectionSheet = false; dismiss() }.keyboardShortcut(.cancelAction)
            if model.collectionFiles.isEmpty {
                Button("Dateien erzeugen") { model.buildCollection(dueDate: due) }
                    .keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
                    .disabled(included.isEmpty || invalid > 0)
            } else {
                Button("Als eingezogen markieren") { model.markCollected(model.collectionFiles, dueDate: due) }
                    .disabled(model.transferBusy)  // not while a submit click waits: both would mark the same mandates
                if model.canSubmitDebits {
                    Button("Bei der Bank einreichen") {
                        model.submitCollection(dueDate: due, b2bConfirmed: b2bConfirmed, pin: pin)
                        pin = ""
                    }
                    .keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
                    .disabled(model.transferBusy || (model.collectionFiles.contains(where: { $0.scheme == .b2b }) && !b2bConfirmed))
                }
            }
        }
    }
}
