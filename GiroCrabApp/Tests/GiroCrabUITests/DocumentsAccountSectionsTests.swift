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

    #if os(macOS)
    @Test func statementAccountsRespectScopeAndFilters() throws {
        let model = demoModel()
        let accounts = model.documentStatementAccounts
        let first = try #require(accounts.first)
        let login = try #require(first.connectionId)
        #expect(accounts.count > 1)
        #expect(accounts.allSatisfy { model.canFetchStatements($0) && !$0.isArchived })
        model.documentsScope = .receipts
        #expect(model.documentStatementAccounts.isEmpty)
        model.documentsScope = .postbox
        model.documentsAccountFilter = first.id
        #expect(model.documentStatementAccounts.map(\.id) == [first.id])
        model.documentsAccountFilter = AppModel.documentsWithoutAccount
        #expect(model.documentStatementAccounts.isEmpty)
        model.documentsAccountFilter = nil
        model.documentsConnectionFilter = AppModel.documentsWithoutAccount
        #expect(model.documentStatementAccounts.isEmpty)
        model.documentsConnectionFilter = login
        #expect(model.documentStatementAccounts.map(\.id) == accounts.filter { $0.connectionId == login }.map(\.id))
        model.documentsOffConnectionIDs.insert(login)
        #expect(model.documentStatementAccounts.isEmpty)
    }

    @Test func archivedOrUnsupportedSelectionNeverFallsBackToAnotherAccount() throws {
        let model = demoModel()
        let unsupported = try #require(model.allAccounts.first { !model.canFetchStatements($0) })
        let account = try #require(model.documentStatementAccounts.first)
        model.documentsAccountFilter = unsupported.id
        #expect(model.documentStatementAccounts.isEmpty)
        model.setAccountArchived(account, true)
        model.documentsAccountFilter = account.id
        model.documentAccountIDs = [account.id]
        #expect(listedIDs(model).contains(account.id))
        #expect(model.documentStatementAccounts.isEmpty)
    }

    @Test func webPostboxTakesPrecedenceAndMissingLoginIsSkipped() async throws {
        let model = demoModel()
        let pin = try #require(model.pinVault())
        let web = try await pin.run {
            try $0.addFintsConnection(blz: "10077777", url: "https://fints.norisbank.de/",
                                      displayName: "Test", loginName: "demo", tanMedium: "")
        }
        let other = try #require(model.documentStatementAccounts.first?.connectionId)
        let routes = await model.statementRoutes(for: [web, other, -1])
        let url = try #require(URL(string: "https://meine.norisbank.de/"))
        #expect(routes[web] == .postbox(url))
        #expect(routes[other] == .sync)
        #expect(routes[-1] == nil)
    }
    #endif
}
