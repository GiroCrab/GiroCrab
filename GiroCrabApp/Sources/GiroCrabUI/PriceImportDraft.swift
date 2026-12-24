import Foundation
import Observation
import GiroCrabCore

/// What the import may do with a previewed file. Pure, so it is tested without the sheet.
struct PriceImportChoice {
    let preview: PriceImportPreview
    /// The user wants the file to replace the imported series instead of adding to it.
    var wantsReplace = false

    private var states: Bool { preview.newPrices + preview.overwritten + preview.unchanged > 0 }
    /// There are imported prices the file can add to or replace.
    var hasStored: Bool { states && (preview.overwritten + preview.unchanged > 0 || !preview.notInFile.isEmpty) }
    /// Other units (a split): old and new prices do not go together.
    var mustReplace: Bool { preview.otherUnits }
    var replaces: Bool { mustReplace || (hasStored && wantsReplace) }
    /// The day of a faulty row would count as missing and be deleted.
    var blockedByFaultyRows: Bool { replaces && preview.faulty }
    /// How many days lose their imported price.
    var removed: Int { replaces ? preview.notInFile.count : 0 }
    var changesNothing: Bool { states && preview.newPrices + preview.overwritten == 0 && removed == 0 }
    var canImport: Bool { states && !changesNothing && !blockedByFaultyRows }
    /// No price at all in the file.
    var isEmpty: Bool { !states && !preview.needsCurrency }
}

/// The data „Kurse importieren“ has read and what the vault said about it. Every change drops the preview at once and
/// only the newest request may set one, so an import takes the data and currency of the preview shown.
@MainActor @Observable
final class PriceImportDraft {
    /// A chosen file or what was pasted; both are read the same way.
    struct Source {
        let name: String
        let data: Data
    }

    private(set) var source: Source?
    /// The file names no currency; the picker stays while the user changes their mind.
    private(set) var asksCurrency = false
    private(set) var currency = ""
    var choice: PriceImportChoice?
    private(set) var error: String?
    private(set) var loading = false
    private(set) var saving = false
    var busy: Bool { loading || saving }

    /// The vault the sheet was opened for: an import never reaches another one.
    @ObservationIgnored private(set) var pin: VaultPin?
    @ObservationIgnored private var isin = ""
    @ObservationIgnored private var request = 0

    func open(_ isin: String, in pin: VaultPin?) {
        self.isin = isin
        self.pin = pin
    }

    /// The typed code of a currency in use; nil for any other text, so a typing error is never stored as a currency.
    static func currencyCode(typed: String) -> String? {
        OfflineAccountOptions.currency(picked: OfflineAccountOptions.otherTag, typed: typed)
            .flatMap { Locale.commonISOCurrencyCodes.contains($0) ? $0 : nil }
    }

    /// Starts over with other data; nothing of the data before stays.
    @discardableResult
    func show(_ source: Source?, error: String? = nil) -> Task<Void, Never> {
        self.source = source
        asksCurrency = false
        currency = ""
        return preview(error: error)
    }

    @discardableResult
    func pick(currency: String) -> Task<Void, Never> {
        self.currency = currency
        return preview()
    }

    /// nil: not imported. Then `error` says why, and the preview is a new one of what is stored now.
    func save() async -> PriceImportResult? {
        guard let source, let pin, let choice, choice.canImport, !busy else { return nil }
        let isin = isin, data = source.data, picked = currency, confirmed = choice.replaces ? choice.preview.notInFile : nil
        error = nil
        saving = true
        defer { saving = false }
        do {
            return try await pin.run {
                try $0.importPriceData(isin: isin, data: data, currency: picked.isEmpty ? nil : picked, replacing: confirmed)
            }
        } catch {
            await preview(error: Self.text(error), wantsReplace: choice.wantsReplace).value
            return nil
        }
    }

    private func preview(error: String? = nil, wantsReplace: Bool = false) -> Task<Void, Never> {
        request += 1
        let mine = request
        choice = nil
        self.error = error
        guard let source, let pin else {
            loading = false
            return Task {}
        }
        loading = true
        let isin = isin, data = source.data, picked = currency
        return Task {
            do {
                let preview = try await pin.run { try $0.previewPriceImport(isin: isin, data: data, currency: picked.isEmpty ? nil : picked) }
                guard mine == request else { return }
                if preview.needsCurrency { asksCurrency = true }
                choice = PriceImportChoice(preview: preview, wantsReplace: wantsReplace)
            } catch {
                guard mine == request else { return }
                self.error = Self.text(error)
            }
            loading = false
        }
    }

    /// The core's reason as it is: „Ungültige Eingabe“ would blame the user for a file.
    private static func text(_ error: Error) -> String {
        if case CoreError.InvalidInput(let reason) = error { reason } else { describe(error) }
    }
}
