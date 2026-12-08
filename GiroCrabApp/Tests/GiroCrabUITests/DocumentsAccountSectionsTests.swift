import Foundation
import Testing
@testable import GiroCrabUI

// test: serial-defaults
@Suite @MainActor
struct DocumentsAccountSectionsTests {
    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    private func listedIDs(_ model: AppModel) -> Set<Int64> {
        Set(model.documentsAccountSections.flatMap(\.accounts).map(\.id))
    }

    @Test func archivedAccountIsNotOffered() throws {
        let model = demoModel()
        let account = try #require(model.accountMenuSections.first?.accounts.first)
        #expect(listedIDs(model).contains(account.id))

        model.setAccountArchived(account, true)

        #expect(!listedIDs(model).contains(account.id))
        // Regel-Picker und „Konto zuordnen“ nutzen weiter die ungefilterte Liste.
        #expect(model.accountMenuSections.flatMap(\.accounts).map(\.id).contains(account.id))
    }

    @Test func archivedAccountStaysVisibleWhileSelected() throws {
        let model = demoModel()
        let account = try #require(model.accountMenuSections.first?.accounts.first)
        model.setAccountArchived(account, true)
        model.documentsAccountFilter = account.id
        #expect(listedIDs(model).contains(account.id))
    }

    /// #2714: an archived account that holds documents (statements of a closed savings account)
    /// stays in the menu, or they could only be found under „Alle Konten“.
    @Test func archivedAccountWithDocumentsIsOffered() throws {
        let model = demoModel()
        let account = try #require(model.accountMenuSections.first?.accounts.first)
        model.setAccountArchived(account, true)
        model.documentAccountIDs = [account.id]
        #expect(listedIDs(model).contains(account.id))
        model.documentAccountIDs = []
        #expect(!listedIDs(model).contains(account.id))
    }

    /// The ids belong to one vault: a swap clears them before the new vault's accounts show.
    @Test func vaultSwapClearsDocumentAccounts() {
        let model = demoModel()
        model.documentAccountIDs = [1, 2, 3]
        model.releaseVaultState()
        #expect(model.documentAccountIDs.isEmpty)
    }
}
