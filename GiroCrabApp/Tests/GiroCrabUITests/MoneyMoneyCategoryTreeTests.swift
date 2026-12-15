import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The category tree of the MoneyMoney database import (#2260): grouping by target path,
/// the conflicts the import refuses (#1992) and the `category_edits` handed to the core.
final class MoneyMoneyCategoryTreeTests: XCTestCase {
    private typealias Tree = MoneyMoneyCategoryTree

    private func cat(_ id: Int64, _ path: String) -> MoneyMoneyDbCategory {
        MoneyMoneyDbCategory(sourceId: id, path: path.components(separatedBy: " › "), bookingCount: 1, firstDate: nil,
                             lastDate: nil, hasRule: false, accounts: [], counterparties: [])
    }

    /// Two "Strom" in one group and a top-level "Abos".
    private func twins(ambiguous: [String] = ["Wohnen › Strom"]) -> Tree {
        Tree(categories: [cat(1, "Gehalt"), cat(2, "Wohnen › Strom"), cat(3, "Wohnen › Miete"), cat(4, "Wohnen › Strom"), cat(5, "Abos")],
             groupPaths: [["Wohnen"], ["Freizeit"]], ambiguousPaths: ambiguous)
    }

    func testSectionsStartWithTheTopLevelAndKeepDatabaseOrder() {
        let sections = twins().sections()
        XCTAssertEqual(sections.map(\.group), [[], ["Wohnen"]])
        XCTAssertEqual(sections[0].entries.map(\.id), [1, 5])
        XCTAssertEqual(sections[1].entries.map(\.id), [2, 3, 4])
    }

    func testTwinsConflictUntilOneMovesAndOnlyTheMovedOneIsAnEdit() {
        var tree = twins()
        XCTAssertEqual(tree.conflicts, [2, 4])
        XCTAssertFalse(tree.isResolved)
        XCTAssertEqual(tree.sections(onlyConflicts: true).flatMap { $0.entries.map(\.id) }, [2, 4])

        tree.setGroup(["Ferienwohnung"], for: 4)
        XCTAssertEqual(tree.conflicts, [])
        XCTAssertTrue(tree.isResolved)
        XCTAssertEqual(tree.categoryEdits, [MoneyMoneyDbCategoryEdit(sourceId: 4, path: ["Ferienwohnung", "Strom"])])
        XCTAssertEqual(tree.sections().map(\.group), [[], ["Wohnen"], ["Ferienwohnung"]])
        XCTAssertTrue(tree.groupChoices.contains(["Ferienwohnung"]))
        XCTAssertTrue(tree.groupChoices.contains(["Freizeit"]), "empty groups of the database stay choices")
    }

    func testSuggestionsRenameTheLaterTwinAndKeepTheFirst() {
        var tree = twins()
        tree.applySuggestions()
        XCTAssertTrue(tree.isResolved)
        XCTAssertEqual(tree.categoryEdits, [MoneyMoneyDbCategoryEdit(sourceId: 4, path: ["Wohnen", "Strom (2)"])])
    }

    func testSuggestionsAvoidTakenNamesGroupsAndTheVaultsAmbiguousPaths() {
        var tree = Tree(categories: [cat(1, "Abos"), cat(2, "Abos › Netflix"), cat(3, "Strom"), cat(4, "Strom"), cat(5, "Strom (2)"), cat(6, "")],
                        groupPaths: [], ambiguousPaths: ["Abos › Netflix"])
        tree.applySuggestions()
        XCTAssertTrue(tree.isResolved)
        XCTAssertEqual(tree.entry(1)?.name, "Abos (2)", "a category on a group's path moves aside")
        XCTAssertEqual(tree.entry(2)?.name, "Netflix (2)", "a category on the vault's ambiguous path moves aside")
        XCTAssertEqual(tree.entry(3)?.name, "Strom")
        XCTAssertEqual(tree.entry(4)?.name, "Strom (3)", "(2) is taken")
        XCTAssertEqual(tree.entry(5)?.name, "Strom (2)")
    }

    func testNamesCompareIgnoringCaseAndTrimmed() {
        var tree = twins()
        tree.setName(" strom ", for: 3) // "Miete" → a third "Strom"
        XCTAssertEqual(tree.conflicts, [2, 3, 4])
        tree.setName("Strom Ferienwohnung", for: 4)
        tree.setName("Miete ", for: 3)
        XCTAssertTrue(tree.isResolved)
        XCTAssertEqual(tree.categoryEdits, [MoneyMoneyDbCategoryEdit(sourceId: 4, path: ["Wohnen", "Strom Ferienwohnung"])],
                       "a trimmed name equal to the old one is no edit")
    }

    func testACategoryOnAGroupPathOrWithAnEmptyNameConflicts() {
        var tree = twins()
        tree.setGroup(["Ferienwohnung"], for: 4)
        tree.setName("wohnen", for: 5) // top-level "Wohnen" next to the group
        XCTAssertEqual(tree.conflicts, [5])
        tree.setName("Abos", for: 5)
        tree.setName("  ", for: 1)
        XCTAssertEqual(tree.conflicts, [1])
        tree.setName("Freizeit", for: 1) // an empty group of the database
        XCTAssertEqual(tree.conflicts, [1])
    }

    /// A path ambiguous only through the vault (a category of that name exists there twice)
    /// stays a conflict until its category moves; one no category is on cannot be solved here.
    func testAmbiguousPathsOutsideTheDatabaseTree() {
        var tree = twins(ambiguous: ["Wohnen › Strom", "Gehalt", "Umbuchung"])
        XCTAssertEqual(tree.externalPaths, ["Gehalt", "Umbuchung"])
        XCTAssertEqual(tree.unsolvablePaths, ["Umbuchung"])
        XCTAssertEqual(tree.conflicts, [1, 2, 4])
        tree.setGroup(["Ferienwohnung"], for: 4)
        tree.setGroup(["Einnahmen"], for: 1)
        XCTAssertEqual(tree.conflicts, [])
        XCTAssertFalse(tree.isResolved, "the transfer category blocks the import on its own")
        XCTAssertTrue(tree.with(ambiguousPaths: ["Wohnen › Strom"]).isResolved, "another choice of accounts")
    }

    func testAReadAgainPreviewKeepsTheEdits() {
        var tree = twins()
        tree.setGroup(["Ferienwohnung"], for: 4)
        tree.setName("Abonnements", for: 5)
        let again = tree.refreshed(categories: [cat(4, "Wohnen › Strom"), cat(5, "Abos"), cat(6, "Neu")],
                                   groupPaths: [], ambiguousPaths: [])
        XCTAssertEqual(again.categoryEdits, [MoneyMoneyDbCategoryEdit(sourceId: 4, path: ["Ferienwohnung", "Strom"]),
                                             MoneyMoneyDbCategoryEdit(sourceId: 5, path: ["Abonnements"])])
    }

    func testTypedGroupPathsSplitAtTheSeparator() {
        XCTAssertEqual(Tree.split(" Haus › Garten "), ["Haus", "Garten"])
        XCTAssertEqual(Tree.split("Haus ›"), ["Haus", ""])
    }

    #if os(macOS)
    func testBookingContextSumsPerAccountGroup() {
        func account(_ id: Int64, _ name: String, group: String) -> MoneyMoneyDbAccount {
            MoneyMoneyDbAccount(mmId: id, name: name, iban: "", accountNumber: "", currency: "EUR", bankCode: "", bankName: "",
                                owner: "", groupName: group, mmBankId: nil, isPortfolio: false, suggestedKind: .checking,
                                existingAccountId: nil, existingAccountName: nil, targetNeedsChoice: false, bookingCount: 0,
                                pendingCount: 0, holdingCount: 0, notesCount: 0, firstDate: nil, lastDate: nil, statementCount: 0,
                                computedBalanceCents: 0, balanceSource: "", closed: false, reusedAccountId: nil)
        }
        var c = cat(1, "Strom")
        c.accounts = [MoneyMoneyDbCategoryAccount(mmId: 1, bookingCount: 5), MoneyMoneyDbCategoryAccount(mmId: 3, bookingCount: 4),
                      MoneyMoneyDbCategoryAccount(mmId: 2, bookingCount: 3)]
        let accounts = [account(1, "Giro", group: "Privat"), account(2, "Karte", group: "Privat"), account(3, "Kasse", group: "")]
        let counts = MoneyMoneyCategoryTreeEditor.accountGroupCounts(c, accounts: accounts)
        XCTAssertEqual(counts.map(\.name), ["Privat", "Kasse"])
        XCTAssertEqual(counts.map(\.count), [8, 4])
    }
    #endif
}
