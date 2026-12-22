import Foundation
import GiroCrabCore

extension AppModel {
    /// One small read; run on every vault swap and reload (an iCloud merge can change symbols).
    func reloadSecuritySymbols() {
        securitySymbolsGeneration += 1
        securitySymbols = [:] // also when the read fails: never another vault's symbols
        guard let vault else { return }
        runCore { securitySymbols = try vault.securitySymbols() }
    }

    /// The read after a save from the sheet, off the main thread.
    func refreshSecuritySymbols(_ pin: VaultPin) async {
        let generation = securitySymbolsGeneration
        let stored = try? await pin.run { try $0.securitySymbols() }
        // a reload that published meanwhile (iCloud merge) is newer than this read
        guard isCurrent(pin), generation == securitySymbolsGeneration else { return }
        securitySymbols = stored ?? [:]
    }

    /// The ticker symbol stored for a holding's ISIN, however the bank wrote the ISIN.
    func ticker(for isin: String) -> String? {
        securitySymbols[isin.trimmingCharacters(in: .whitespaces).uppercased()]
    }
}
