import Foundation
import GiroCrabCore

extension AppModel {
    /// One small read; run on every vault swap and reload (an iCloud merge can change symbols).
    func reloadSecuritySymbols() {
        securitySymbols = [:] // also when the read fails: never another vault's symbols
        guard let vault else { return }
        runCore { securitySymbols = try vault.securitySymbols() }
    }

    /// The ticker symbol stored for a holding's ISIN, however the bank wrote the ISIN.
    func ticker(for isin: String) -> String? {
        securitySymbols[isin.trimmingCharacters(in: .whitespaces).uppercased()]
    }
}
