import Foundation
import GiroCrabCore

extension AppModel {
    /// One small read; run on every vault swap and reload (an iCloud merge can change symbols).
    func reloadSecuritySymbols() {
        guard let vault else { securitySymbols = [:]; return }
        runCore { securitySymbols = try vault.securitySymbols() }
    }

    /// The ticker symbol stored for a holding's ISIN, however the bank wrote the ISIN.
    func ticker(for isin: String) -> String? {
        securitySymbols[isin.trimmingCharacters(in: .whitespaces).uppercased()]
    }
}
