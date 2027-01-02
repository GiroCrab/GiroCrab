import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Account groups ("Kontogruppen") on the demo vault, driven through the same
/// AppModel calls the sidebar, menus, drag & drop and the editor sheet use.
/// Platform-independent: runs on macOS and the iOS Simulator.
@MainActor
final class AccountGroupsTests: XCTestCase {
    private static let defaultsKeys = ["sidebar.accountView", "sidebar.collapsedUserGroups", "sidebar.collapsedKindGroups", "sidebar.collapsedBankGroups"]
    private var model: AppModel!

    override func setUp() async throws {
        Self.clearDefaults()
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertTrue(model.isDemo)
        XCTAssertNil(model.errorMessage)
    }

    override func tearDown() async throws {
        model = nil
        Self.clearDefaults()
    }

    private static func clearDefaults() {
        for k in defaultsKeys { AppDefaults.store.removeObject(forKey: k) }
        AppDefaults.store.removeObject(forKey: "sidebar.categoriesCollapsed")
        AppDefaults.store.removeObject(forKey: AppModel.expandedCategoriesKey(demo: true))
    }

    // MARK: helpers

    private var groups: [UserGroup] { model.namedUserGroups }
    private var ungrouped: UserGroup? { model.userGroups.first { $0.isUngrouped } }

    private func group(_ uuid: String) throws -> UserGroup {
        try XCTUnwrap(model.userGroups.first { $0.uuid == uuid }, "group \(uuid)")
    }

    private func account(_ kind: AccountKind) throws -> Account {
        try XCTUnwrap(model.allAccounts.first { $0.kind == kind }, "demo account of kind \(kind)")
    }

    private func members(_ uuid: String) throws -> [Int64] {
        try group(uuid).accounts.map(\.id)
    }

    /// Every account is listed exactly once in the "Nach Gruppe" view, and
    /// sums match their accounts – whatever was done before.
    private func assertConsistent(file: StaticString = #filePath, line: UInt = #line) {
        let listed = model.userGroups.flatMap(\.accounts).map(\.id)
        XCTAssertEqual(listed.sorted(), model.allAccounts.map(\.id).sorted(), "each account exactly once", file: file, line: line)
        for g in model.userGroups {
            // like the core's sum (#337): effectively included accounts — but an
            // excluded group's header keeps its own sum (review point 1 on
            // #1100); order accounts are evidence and sum either way unless archived,
            // but only in a group of nothing but order accounts
            let evidence = !g.accounts.isEmpty && g.accounts.allSatisfy { $0.kind == .order }
            let summands = g.inTotal
                ? g.accounts.filter { $0.currency == "EUR" && ($0.inTotal || (evidence && $0.kind == .order && !$0.isArchived)) }
                : g.accounts.filter { $0.currency == "EUR" && ($0.includeInTotal || (evidence && $0.kind == .order)) && !$0.isArchived }
            let sum = summands.reduce(Int64(0)) { $0 + $1.balanceCents }
            XCTAssertEqual(g.balanceCents, sum, "sum of \(g.name)", file: file, line: line)
            for a in g.accounts {
                XCTAssertEqual(a.userGroupUuid ?? "", g.uuid, "\(a.name) belongs to \(g.name)", file: file, line: line)
            }
        }
        XCTAssertEqual(model.userGroups.filter(\.isUngrouped).count <= 1, true, file: file, line: line)
        XCTAssertNil(model.errorMessage, file: file, line: line)
    }

    // MARK: demo data

    func testDemoStartsGroupedByGroup() {
        XCTAssertEqual(model.accountView, .byGroup, "groups exist → 'Nach Gruppe' without an explicit choice")
        XCTAssertEqual(groups.count, 4)
        XCTAssertEqual(groups.map(\.sfSymbol), ["person", "chart.pie", "house", "shippingbox"])
        XCTAssertNil(ungrouped, "every demo account is in a group")
        XCTAssertEqual(model.allAccounts.count, 16)
        assertConsistent()
    }

    // MARK: create

    func testCreateGroupAndMoveAccountIntoIt() throws {
        let giro = try account(.checking)
        let before = try XCTUnwrap(model.userGroup(of: giro))
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Selbstständig", symbol: "briefcase", moving: giro.id))

        let created = try group(uuid)
        XCTAssertEqual(created.name, "Selbstständig")
        XCTAssertEqual(created.sfSymbol, "briefcase")
        XCTAssertEqual(created.accounts.map(\.id), [giro.id])
        XCTAssertFalse(try members(before.uuid).contains(giro.id), "moved out of its old group")
        XCTAssertEqual(groups.last?.uuid, uuid, "new groups go to the end")
        assertConsistent()
    }

    func testCreateEmptyGroupIsListed() throws {
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Kinder"))
        XCTAssertTrue(try group(uuid).accounts.isEmpty)
        XCTAssertEqual(groups.count, 5, "empty groups stay visible as drop targets")
        assertConsistent()
    }

    func testDuplicateOrEmptyNameIsRejected() throws {
        let existing = try XCTUnwrap(groups.first).name
        XCTAssertNil(model.createUserGroup(name: existing.uppercased()))
        XCTAssertNotNil(model.errorMessage, "duplicate names (ignoring case) show an error")
        model.errorMessage = nil
        XCTAssertNil(model.createUserGroup(name: "   "))
        XCTAssertNotNil(model.errorMessage)
        model.errorMessage = nil
        XCTAssertEqual(groups.count, 4)
    }

    /// #2627: a new subgroup may take the name of a group elsewhere, not of a sibling.
    func testSubgroupMayRepeatANameUsedElsewhere() throws {
        let existing = try XCTUnwrap(groups.first { $0.parentUuid == nil }).name
        let parent = try XCTUnwrap(model.createUserGroup(name: "Eltern (2627)"))
        let sub = try XCTUnwrap(model.createUserGroup(name: existing, parent: parent))
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(try group(sub).parentUuid, parent)
        XCTAssertNil(model.createUserGroup(name: existing.uppercased(), parent: parent))
        XCTAssertNotNil(model.errorMessage, "siblings keep distinct names")
        model.errorMessage = nil
        // renaming: a name used only in another parent just renames, a sibling's asks to merge
        let elsewhere = try XCTUnwrap(groups.first { $0.parentUuid == nil && $0.name != existing }).name
        let kid = try XCTUnwrap(model.createUserGroup(name: "Kind (2627)", parent: parent))
        XCTAssertNil(model.renameUserGroup(try group(kid), to: elsewhere))
        XCTAssertEqual(try group(kid).name, elsewhere)
        let ask = try XCTUnwrap(model.renameUserGroup(try group(kid), to: existing))
        guard case .merge(let f, let i) = ask else { return XCTFail("expected .merge, got \(ask)") }
        XCTAssertEqual([f.uuid, i.uuid], [kid, sub])
        assertConsistent()
    }

    /// #2627 review: a rename dialog opened before the group moved checks the
    /// siblings where the group is now, not where it was.
    func testRenameChecksTheSiblingsOfTheCurrentParent() throws {
        let parent = try XCTUnwrap(model.createUserGroup(name: "Eltern (2627b)"))
        XCTAssertNotNil(model.createUserGroup(name: "Geschwister (2627b)", parent: parent))
        let kid = try XCTUnwrap(model.createUserGroup(name: "Kind (2627b)", parent: parent))
        let opened = try group(kid)
        model.setUserGroupParent(opened, parent: nil)
        XCTAssertNil(model.renameUserGroup(opened, to: "Geschwister (2627b)"), "no sibling of that name at the top level")
        XCTAssertEqual(try group(kid).name, "Geschwister (2627b)")
        XCTAssertNil(try group(kid).parentUuid)
        assertConsistent()
    }

    /// #2627 review: a drop whose move is refused (a sibling there has the
    /// name) changes nothing, not even the order among the old siblings.
    func testRefusedDropKeepsTheGroupInPlace() throws {
        let p = try XCTUnwrap(model.createUserGroup(name: "P (2627c)"))
        let q = try XCTUnwrap(model.createUserGroup(name: "Q (2627c)"))
        let x = try XCTUnwrap(model.createUserGroup(name: "X (2627c)", parent: p))
        XCTAssertNotNil(model.createUserGroup(name: "Y (2627c)", parent: p))
        XCTAssertNotNil(model.createUserGroup(name: "X (2627c)", parent: q))
        let t = try XCTUnwrap(model.createUserGroup(name: "T (2627c)", parent: q))
        let before = groups.map(\.uuid)
        XCTAssertFalse(model.dropUserGroup(x, onto: try group(t), before: true))
        XCTAssertNotNil(model.errorMessage)
        model.errorMessage = nil
        XCTAssertEqual(groups.map(\.uuid), before)
        XCTAssertEqual(try group(x).parentUuid, p)
        assertConsistent()
    }

    func testRenameToExistingNameAsksToMerge() throws {
        let from = groups[2], into = groups[0], other = groups[1].uuid
        let untouched = groups.dropFirst(3).map(\.uuid)
        let moved = Set(from.accounts.map(\.id)), kept = into.accounts.map(\.id)
        model.sidebarSelection = .userGroup(from.uuid)
        // a clash changes nothing yet, it asks
        let ask = try XCTUnwrap(model.renameUserGroup(from, to: " \(into.name.uppercased()) "))
        guard case .merge(let f, let i) = ask else { return XCTFail("expected .merge, got \(ask)") }
        XCTAssertEqual([f.uuid, i.uuid], [from.uuid, into.uuid])
        XCTAssertEqual(groups.count, 4)
        XCTAssertNil(model.errorMessage)
        // confirming combines them: accounts appended, selection follows
        model.mergeUserGroups(f, into: i)
        XCTAssertEqual(groups.map(\.uuid), [into.uuid, other] + untouched)
        let now = try members(into.uuid)
        XCTAssertEqual(Array(now.prefix(kept.count)), kept)
        XCTAssertEqual(Set(now.dropFirst(kept.count)), moved)
        XCTAssertEqual(model.sidebarSelection, .userGroup(into.uuid))
        // a rename without a clash just renames; saving the same name works
        XCTAssertNil(model.renameUserGroup(try group(into.uuid), to: "Familie"))
        model.updateUserGroup(try group(into.uuid), symbol: "house")
        XCTAssertEqual(try group(into.uuid).name, "Familie")
        XCTAssertEqual(try group(into.uuid).sfSymbol, "house")
        assertConsistent()
    }

    func testSelectionOfAGroupGoneViaSyncFallsBack() throws {
        let g = groups[1]
        model.sidebarSelection = .userGroup(g.uuid)
        // removed behind the model's back, as a sync would
        try model.vault?.deleteUserGroup(uuid: g.uuid)
        model.reloadAccounts()
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    func testCreatingFirstGroupSwitchesToGroupView() throws {
        model.accountView = .byKind
        XCTAssertEqual(model.accountView, .byKind)
        model.createUserGroup(name: "Neu")
        XCTAssertEqual(model.accountView, .byGroup)
    }

    // MARK: move & reorder

    func testMoveBetweenGroupsAndToUngrouped() throws {
        let visa = try account(.creditCard)
        let target = try XCTUnwrap(groups.first { $0.uuid != visa.userGroupUuid })

        model.moveAccount(visa.id, to: target.uuid)
        XCTAssertEqual(try members(target.uuid).last, visa.id, "appended at the end")

        model.moveAccount(visa.id, to: nil)
        XCTAssertEqual(ungrouped?.accounts.map(\.id), [visa.id], "'Ohne Gruppe' appears")
        XCTAssertNil(model.allAccounts.first { $0.id == visa.id }?.userGroupUuid)

        model.moveAccount(visa.id, to: "")   // the "Ohne Gruppe" entry's uuid
        XCTAssertEqual(ungrouped?.accounts.map(\.id), [visa.id])

        model.moveAccount(visa.id, to: target.uuid)
        XCTAssertNil(ungrouped, "'Ohne Gruppe' disappears when empty")
        assertConsistent()
    }

    /// „Nach Bank“ and „Nach Kontoart“ show no groups: without a message the move looks as if nothing happened (#4278).
    func testMoveOutsideTheGroupViewNamesAccountAndGroup() throws {
        for view in [AccountSidebarMode.byBank, .byKind] {
            model.accountView = view
            let visa = try account(.creditCard)
            let target = try XCTUnwrap(groups.first { $0.uuid != visa.userGroupUuid })

            model.toast = nil
            model.moveAccount(visa.id, to: target.uuid)
            XCTAssertEqual(try members(target.uuid).last, visa.id)
            let moved = try XCTUnwrap(model.toast, "\(view): the sidebar stays the same and nothing is said")
            XCTAssertTrue(moved.contains(visa.name) && moved.contains(target.name), moved)
            for hidden in [ReportRedaction.personal, .labels] {
                let shown = ToastText.shown(moved, hiding: model.toastHiding, redaction: hidden)
                XCTAssertFalse(shown.contains(visa.name) || shown.contains(target.name), shown)
            }

            model.toast = nil
            model.moveAccount(visa.id, to: nil)
            XCTAssertEqual(ungrouped?.accounts.map(\.id), [visa.id])
            let removed = try XCTUnwrap(model.toast, "\(view): leaving a group is not visible either")
            XCTAssertTrue(removed.contains(visa.name), removed)
            XCTAssertFalse(ToastText.shown(removed, hiding: model.toastHiding, redaction: .personal).contains(visa.name))
            XCTAssertEqual(model.accountView, view, "the chosen view stays")
        }
    }

    func testMoveThatIsVisibleSaysNothing() throws {
        let visa = try account(.creditCard)
        let target = try XCTUnwrap(groups.first { $0.uuid != visa.userGroupUuid })
        model.accountView = .byGroup
        model.moveAccount(visa.id, to: target.uuid)
        XCTAssertNil(model.toast)

        // the group editor shows the move itself
        model.accountView = .byBank
        model.showGroupManager = true
        model.moveAccount(visa.id, to: nil)
        XCTAssertNil(model.toast)
        model.showGroupManager = false

        // „Neue Gruppe …“ switches to the group view
        let new = try XCTUnwrap(model.createUserGroup(name: "Neu", moving: visa.id))
        XCTAssertEqual(try members(new), [visa.id])
        XCTAssertEqual(model.accountView, .byGroup)
        XCTAssertNil(model.toast)
    }

    func testFailedMoveShowsOnlyItsError() throws {
        let visa = try account(.creditCard)
        model.accountView = .byBank
        model.moveAccount(visa.id, to: "gibt-es-nicht")
        XCTAssertNotNil(model.errorMessage)
        XCTAssertNil(model.toast)
        XCTAssertEqual(try account(.creditCard).userGroupUuid, visa.userGroupUuid)
    }

    /// The message names the account: nothing may be left for an open Settings window or the next unlock.
    func testLockingDropsTheMessage() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        let id = try XCTUnwrap(model.vault).createOfflineAccount(name: "Haushalt", kind: .cash, currency: "EUR", openingCents: 0)
        model.reloadAll()
        model.accountView = .byBank
        model.moveAccount(id, to: nil)
        XCTAssertEqual(model.toast?.contains("Haushalt"), true)

        model.lock()
        XCTAssertFalse(model.isUnlocked)
        XCTAssertNil(model.toast)
    }

    func testDropOnAccountRowInsertsAtThatPosition() throws {
        // drag & drop: dropping on row i calls moveAccount(_, to: group, at: i)
        let g = try XCTUnwrap(groups.first { $0.accounts.count >= 2 })
        let outsider = try XCTUnwrap(model.allAccounts.first { $0.userGroupUuid != g.uuid })
        model.moveAccount(outsider.id, to: g.uuid, at: 0)
        XCTAssertEqual(try members(g.uuid).first, outsider.id)
        model.moveAccount(outsider.id, to: g.uuid, at: 1)
        XCTAssertEqual(try members(g.uuid)[1], outsider.id, "reorder inside the same group")
        model.moveAccount(outsider.id, to: g.uuid, at: 99)
        XCTAssertEqual(try members(g.uuid).last, outsider.id, "index past the end clamps")
        assertConsistent()
    }

    func testDropLinePositionBecomesMoveIndex() {
        // from another group: above row 2 → 2, below row 2 → 3
        XCTAssertEqual(GroupDrag.insertionIndex(row: 2, below: false, from: nil), 2)
        XCTAssertEqual(GroupDrag.insertionIndex(row: 2, below: true, from: nil), 3)
        // same group, dragged down: the moved account leaves a gap above
        XCTAssertEqual(GroupDrag.insertionIndex(row: 2, below: false, from: 0), 1)
        XCTAssertEqual(GroupDrag.insertionIndex(row: 2, below: true, from: 0), 2)
        // same group, dragged up: nothing shifts
        XCTAssertEqual(GroupDrag.insertionIndex(row: 0, below: false, from: 2), 0)
        XCTAssertEqual(GroupDrag.insertionIndex(row: 0, below: true, from: 2), 1)
    }

    func testDropBelowNextRowMovesAccountDownOne() throws {
        let g = try XCTUnwrap(groups.first { $0.accounts.count >= 2 })
        let ids = g.accounts.map(\.id)
        // drag the first account onto the lower half of the second
        model.moveAccount(ids[0], to: g.uuid, at: GroupDrag.insertionIndex(row: 1, below: true, from: 0))
        XCTAssertEqual(try Array(members(g.uuid).prefix(2)), [ids[1], ids[0]])
        assertConsistent()
    }

    func testDropGroupIntoItselfOrItsSubgroupIsRefused() throws {
        let a = try XCTUnwrap(model.createUserGroup(name: "A (drop)"))
        let sub = try XCTUnwrap(model.createUserGroup(name: "Sub (drop)", parent: a))
        XCTAssertFalse(model.canDropGroup(a, on: try group(a), into: true))
        XCTAssertFalse(model.canDropGroup(a, on: try group(sub), into: true))
        XCTAssertFalse(model.canDropGroup(a, on: try group(sub), into: false))
        XCTAssertTrue(model.canDropGroup(sub, on: try group(a), into: false))
    }

    func testAddableAccountsExcludeMembersUngroupedFirst() throws {
        let g = try XCTUnwrap(groups.first { !$0.accounts.isEmpty })
        let outsider = try XCTUnwrap(model.allAccounts.first { $0.userGroupUuid != g.uuid })
        model.moveAccount(outsider.id, to: nil)
        let sections = model.addableAccounts(for: g.uuid)
        XCTAssertEqual(sections.first?.id, "", "Ohne Gruppe first")
        XCTAssertTrue(sections.first?.accounts.contains { $0.id == outsider.id } ?? false)
        XCTAssertFalse(sections.flatMap(\.accounts).contains { $0.userGroupUuid == g.uuid })
        XCTAssertFalse(sections.contains { $0.id == g.uuid })
        XCTAssertFalse(sections.contains { $0.accounts.isEmpty })
    }

    func testAddableAccountsListsSubgroupMembersUnderTheirGroup() throws {
        let parent = try XCTUnwrap(model.createUserGroup(name: "Eltern (229)"))
        let sub = try XCTUnwrap(model.createUserGroup(name: "Kind (229)", parent: parent))
        let a = try XCTUnwrap(model.allAccounts.first)
        model.moveAccount(a.id, to: sub)
        let section = try XCTUnwrap(model.addableAccounts(for: parent).first { $0.id == sub })
        XCTAssertEqual(section.title, "Kind (229)")
        XCTAssertEqual(section.accounts.map(\.id), [a.id])
    }

    func testAddableAccountsEmptyWhenAllMembers() throws {
        let g = try XCTUnwrap(model.createUserGroup(name: "Alle (229)"))
        for a in model.allAccounts { model.moveAccount(a.id, to: g) }
        XCTAssertTrue(model.addableAccounts(for: g).isEmpty)
        assertConsistent()
    }

    func testMoveAccountsInGroupByOffsets() throws {
        let g = try XCTUnwrap(groups.first { $0.accounts.count >= 2 })
        let ids = g.accounts.map(\.id)
        model.moveAccounts(in: g.uuid, from: IndexSet(integer: 0), to: ids.count)
        XCTAssertEqual(try members(g.uuid), Array(ids.dropFirst()) + [ids[0]])
        assertConsistent()
    }

    func testAccountDetailTellsSameNamedAccountsApart() throws {
        var a = try XCTUnwrap(model.allAccounts.first)
        a.iban = "DE12500105170648489890"
        a.accountNumber = "648489890"
        XCTAssertEqual(accountDetail(a), "DE12 5001 0517 0648 4898 90", "IBAN first, grouped")
        a.iban = ""
        XCTAssertEqual(accountDetail(a), String(localized: "Konto \("648489890")"), "no IBAN: account number")
        a.accountNumber = ""
        XCTAssertEqual(accountDetail(a), a.bankName, "neither: the bank")
    }

    func testAccountDetailMarksArchivedAccounts() throws {
        var a = try XCTUnwrap(model.allAccounts.first { !$0.isArchived })
        a.iban = "DE12500105170648489890"
        a.archivedUnix = 1_700_000_000
        XCTAssertEqual(accountDetail(a), String(localized: "Archiviert · \("DE12 5001 0517 0648 4898 90")"))
    }

    func testUngroupedForSettingsExistsEvenWhenEmpty() throws {
        let a = try XCTUnwrap(model.allAccounts.first)
        model.moveAccount(a.id, to: nil)
        XCTAssertTrue(model.ungroupedForSettings.isUngrouped)
        XCTAssertTrue(model.ungroupedForSettings.accounts.contains { $0.id == a.id })
        // every account in a group: "Ohne Gruppe" stays listable, just empty
        let g = try XCTUnwrap(model.createUserGroup(name: "Alle (229)"))
        for b in model.allAccounts { model.moveAccount(b.id, to: g) }
        XCTAssertNil(model.userGroups.first { $0.isUngrouped })
        XCTAssertTrue(model.ungroupedForSettings.isUngrouped)
        XCTAssertEqual(model.ungroupedForSettings.uuid, "")
        XCTAssertTrue(model.ungroupedForSettings.accounts.isEmpty)
        // adding to "Ohne Gruppe" from its settings = taking the account out of its group
        let section = try XCTUnwrap(model.addableAccounts(for: "").first)
        XCTAssertEqual(section.id, g)
    }

    func testAddableAccountsLeaveOutArchived() throws {
        let g = try XCTUnwrap(model.createUserGroup(name: "Ziel (229)"))
        let a = try XCTUnwrap(model.allAccounts.first { !$0.isArchived })
        model.setAccountArchived(a, true)
        XCTAssertTrue(try XCTUnwrap(model.allAccounts.first { $0.id == a.id }).isArchived)
        XCTAssertFalse(model.addableAccounts(for: g).flatMap(\.accounts).contains { $0.id == a.id })
    }

    func testReorderAccountsInGroup() throws {
        let g = try XCTUnwrap(groups.first { $0.accounts.count >= 2 })
        let reversed = Array(g.accounts.map(\.id).reversed())
        model.reorderAccounts(in: g.uuid, ids: reversed)
        XCTAssertEqual(try members(g.uuid), reversed)
        assertConsistent()
    }

    func testReorderGroupsLikeTheEditorAndDragAndDrop() throws {
        let order = groups.map(\.uuid)
        // editor sheet: List.onMove – last group to the top
        model.moveUserGroups(from: IndexSet(integer: order.count - 1), to: 0)
        XCTAssertEqual(groups.map(\.uuid), [order.last!] + Array(order.dropLast()))
        // explicit order (sidebar header drop)
        model.reorderUserGroups(order)
        XCTAssertEqual(groups.map(\.uuid), order)
        assertConsistent()
    }

    /// Sidebar drag & drop of a group: into another group, before one, and
    /// back to the top level – never into its own subtree.
    func testDropGroupIntoBeforeAndOut() throws {
        let (a, b, c) = (groups[0].uuid, groups[1].uuid, groups[2].uuid)
        let g = { (u: String) in self.model.userGroups.first { $0.uuid == u }! }

        // middle of a row: B becomes a subgroup of A
        XCTAssertTrue(model.dropUserGroup(b, onto: g(a), before: false))
        XCTAssertEqual(g(b).parentUuid, a)
        XCTAssertEqual(g(b).depth, 1)

        // A into its own subgroup B: refused, nothing changes
        XCTAssertFalse(model.dropUserGroup(a, onto: g(b), before: false))
        XCTAssertNil(g(a).parentUuid)

        // another main group: B moves from A into C
        XCTAssertTrue(model.dropUserGroup(b, onto: g(c), before: false))
        XCTAssertEqual(g(b).parentUuid, c)

        // top edge of A: B leaves C and sits right above A, at the top level
        XCTAssertTrue(model.dropUserGroup(b, onto: g(a), before: true))
        XCTAssertNil(g(b).parentUuid)
        XCTAssertEqual(groups.map(\.uuid).prefix(2), [b, a])

        // onto "Ohne Gruppe": top level, at the end
        XCTAssertTrue(model.dropUserGroup(c, onto: g(a), before: false))
        let ungrouped = UserGroup(uuid: "", name: "", sfSymbol: "", colorHex: "", sortOrder: 0, includeInTotal: true,
                                  inTotal: true, isUngrouped: true, parentUuid: nil, depth: 0,
                                  balanceCents: 0, balances: [], accounts: [])
        XCTAssertTrue(model.dropUserGroup(c, onto: ungrouped, before: false))
        XCTAssertNil(g(c).parentUuid)
        XCTAssertEqual(groups.last?.uuid, c)
        assertConsistent()
    }

    // MARK: edit

    func testRenameAndChangeSymbol() throws {
        let g = try XCTUnwrap(groups.first)
        model.updateUserGroup(g, name: "Familie Mustermann")
        model.updateUserGroup(try group(g.uuid), symbol: "figure.and.child.holdinghands")
        let now = try group(g.uuid)
        XCTAssertEqual(now.name, "Familie Mustermann")
        XCTAssertEqual(now.sfSymbol, "figure.and.child.holdinghands")
        XCTAssertEqual(now.accounts.map(\.id), g.accounts.map(\.id), "members unchanged")
        // renaming to another group's name is refused
        model.updateUserGroup(now, name: groups[1].name)
        XCTAssertNotNil(model.errorMessage)
        model.errorMessage = nil
        XCTAssertEqual(try group(g.uuid).name, "Familie Mustermann")
    }

    func testExcludedGroupLeavesAvailableTotal() throws {
        // the group holding the Tagesgeld (a liquid account) in the demo
        let tagesgeld = try account(.savings)
        let g = try XCTUnwrap(model.userGroup(of: tagesgeld))
        let liquidBefore = model.liquidBalance
        let excludedLiquid = g.accounts
            .filter { [.checking, .savings, .paymentService, .creditCard, .cash].contains($0.kind) }
            .reduce(Int64(0)) { $0 + $1.balanceCents }
        XCTAssertNotEqual(excludedLiquid, 0)
        let ownSumBefore = g.balanceCents

        model.updateUserGroup(g, includeInTotal: false)
        XCTAssertFalse(try group(g.uuid).includeInTotal)
        XCTAssertTrue(try group(g.uuid).accounts.allSatisfy { !$0.inTotal })
        XCTAssertEqual(model.liquidBalance, liquidBefore - excludedLiquid, "'Verfügbar' drops by the group's liquid accounts")
        XCTAssertEqual(try group(g.uuid).balanceCents, ownSumBefore, "an excluded group keeps showing its own sum (review point 1 on #1100)")

        model.updateUserGroup(try group(g.uuid), includeInTotal: true)
        XCTAssertEqual(model.liquidBalance, liquidBefore)
        XCTAssertEqual(try group(g.uuid).balanceCents, ownSumBefore)
    }

    /// GiroCrab/GiroCrab#208: an "everything" group with an "old" subgroup. Archived
    /// accounts and subgroups taken out of the total don't count in the group sum,
    /// and the balance chart of the group follows the same accounts.
    func testGroupSumSkipsArchivedAccountsAndExcludedSubgroups() throws {
        let eur = model.allAccounts.filter { $0.currency == "EUR" && $0.balanceCents != 0 }
        XCTAssertGreaterThanOrEqual(eur.count, 3)
        let (kept, archived, old) = (eur[0], eur[1], eur[2])
        let alle = try XCTUnwrap(model.createUserGroup(name: "Alle (208)"))
        let alt = try XCTUnwrap(model.createUserGroup(name: "Alt (208)", parent: alle))
        model.moveAccount(kept.id, to: alle)
        model.moveAccount(archived.id, to: alle)
        model.moveAccount(old.id, to: alt)
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(try group(alle).balanceCents, kept.balanceCents + archived.balanceCents + old.balanceCents)

        model.setAccountArchived(archived, true)
        model.updateUserGroup(try group(alt), includeInTotal: false)
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(try group(alle).balanceCents, kept.balanceCents, "archived account and excluded subgroup don't count")
        XCTAssertEqual(try group(alt).balanceCents, old.balanceCents, "an excluded subgroup keeps showing its own sum (review point 1 on #1100)")
        XCTAssertEqual(Set(try group(alle).accounts.map(\.id)), [kept.id, archived.id], "archived account stays listed")
        XCTAssertEqual(model.userGroupBalanceAccountIDs(alle), [kept.id], "chart follows the sum")
        XCTAssertEqual(model.userGroupBalanceAccountIDs(alt), [old.id], "the excluded group's chart follows its own sum (review point 1 on #1100)")
        XCTAssertEqual(Set(model.userGroupAccountIDs(alle)), [kept.id, archived.id, old.id], "bookings still cover everything")

        model.updateUserGroup(try group(alt), includeInTotal: true)
        XCTAssertEqual(try group(alle).balanceCents, kept.balanceCents + old.balanceCents)
        XCTAssertEqual(Set(model.userGroupBalanceAccountIDs(alle)), [kept.id, old.id])
    }

    func testGroupSumWithAnUnknownBalanceIsMarkedAlsoOutsideTheTotal() throws {
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Unbekannt (3873)"))
        let eur = Array(model.allAccounts.filter { $0.currency == "EUR" && $0.kind == .checking && !$0.isArchived }.prefix(2))
        for a in eur { model.moveAccount(a.id, to: uuid) }
        for included in [true, false] {
            model.updateUserGroup(try group(uuid), includeInTotal: included)
            XCTAssertNil(model.errorMessage)
            XCTAssertEqual(try group(uuid).accounts.allSatisfy(\.inTotal), included)
            XCTAssertEqual(model.userGroupUnknownCurrencies(uuid), [])

            let g = try XCTUnwrap(model.userGroups.firstIndex { $0.uuid == uuid })
            model.userGroups[g].accounts[0].balanceUnknown = true
            XCTAssertEqual(model.userGroupUnknownCurrencies(uuid), ["EUR"], "included: \(included)")
            // an account the sum leaves out does not mark it
            model.userGroups[g].accounts[0].includeInTotal = false
            model.userGroups[g].accounts[0].inTotal = false
            XCTAssertEqual(model.userGroupUnknownCurrencies(uuid), [], "included: \(included)")
        }
    }

    // MARK: delete

    func testDeleteGroupKeepsAccounts() throws {
        let g = try XCTUnwrap(groups.first)
        let ids = g.accounts.map(\.id)
        model.sidebarSelection = .userGroup(g.uuid)

        model.deleteUserGroup(g)
        XCTAssertNil(model.userGroups.first { $0.uuid == g.uuid })
        XCTAssertEqual(Set(ungrouped?.accounts.map(\.id) ?? []), Set(ids), "accounts go to 'Ohne Gruppe'")
        XCTAssertEqual(model.allAccounts.count, 16, "no account deleted")
        XCTAssertEqual(model.sidebarSelection, .allAccounts, "selection leaves the deleted group")
        XCTAssertNotNil(model.toast)
        assertConsistent()
    }

    func testDeleteAllGroupsThenGroupAgain() throws {
        for g in groups { model.deleteUserGroup(g) }
        XCTAssertTrue(groups.isEmpty)
        XCTAssertEqual(ungrouped?.accounts.count, 16)
        XCTAssertFalse(model.hasUserGroups)
        XCTAssertEqual(model.accountView, .byKind, "no groups left → 'Nach Kontoart' by default")
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Alles", moving: try account(.checking).id))
        XCTAssertEqual(try members(uuid).count, 1)
        assertConsistent()
    }

    // MARK: selection, header, bookings

    func testSelectingGroupShowsItsAccounts() throws {
        let g = try XCTUnwrap(groups.first { $0.accounts.count >= 2 })
        model.sidebarSelection = .userGroup(g.uuid)
        XCTAssertEqual(model.title, g.name)
        XCTAssertEqual(model.headerBalance?.cents, g.balanceCents)
        XCTAssertEqual(Set(model.currentFilter.accountIds), Set(g.accounts.map(\.id)))
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertTrue(model.bookings.allSatisfy { b in g.accounts.contains { $0.id == b.accountId } }, "only the group's bookings")

        // "Ohne Gruppe" (empty uuid) is selectable as well
        let visa = try account(.creditCard)
        model.moveAccount(visa.id, to: nil)
        model.sidebarSelection = .userGroup("")
        XCTAssertEqual(model.currentFilter.accountIds, [visa.id])
        XCTAssertTrue(model.bookings.allSatisfy { $0.accountId == visa.id })
    }

    /// #2781: a group whose only active account is in dollars plots that account, also next to an
    /// archived euro account, and labels the chart in dollars; the list's sums stay in EUR.
    func testGroupChartOfOneActiveDollarAccountIsLabelledInDollars() throws {
        let vault = try XCTUnwrap(model.vault)
        let usd = try vault.createOfflineAccount(name: "Dollar (2781)", kind: .cash, currency: "USD", openingCents: 0)
        model.offlineStore.accountIDs.insert(usd)
        model.reloadAccounts()
        let eur = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.currency == "EUR" && $0.inTotal })
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Reise (2781)", moving: usd))
        model.moveAccount(eur.id, to: uuid)
        model.setAccountArchived(eur, true)
        XCTAssertNil(model.errorMessage)

        model.sidebarSelection = .userGroup(uuid)
        XCTAssertEqual(model.historyRequest.ids, [usd])
        XCTAssertEqual(model.historyCurrency, "USD", "the chart shows the dollar account's own series")
        XCTAssertEqual(model.balanceCurrency, "EUR", "list and KPIs cover both accounts: the EUR sum")

        model.sidebarSelection = .allAccounts
        XCTAssertFalse(model.historyRequest.ids.contains(usd), "the EUR overview never plots dollars")
        XCTAssertEqual(model.historyCurrency, "EUR")
    }

    /// The header of a group with several currencies shows the core's EUR sum, also with an order
    /// account that is out of the total (next to money accounts its evidence value stays out, #337).
    func testMixedCurrencyGroupHeaderShowsTheCoresSums() throws {
        let vault = try XCTUnwrap(model.vault)
        let usd = try vault.createOfflineAccount(name: "Dollar (569)", kind: .cash, currency: "USD", openingCents: 0)
        model.offlineStore.accountIDs.insert(usd)
        model.reloadAccounts()
        let eur = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.currency == "EUR" && $0.inTotal && $0.balanceCents != 0 })
        let order = try account(.order)
        XCTAssertFalse(order.inTotal)
        XCTAssertNotEqual(order.balanceCents, 0)
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Gemischt (569)", moving: eur.id))
        model.moveAccount(usd, to: uuid)
        model.moveAccount(order.id, to: uuid)
        XCTAssertNil(model.errorMessage)

        model.sidebarSelection = .userGroup(uuid)
        let g = try group(uuid)
        XCTAssertEqual(g.balanceCents, eur.balanceCents, "the order account's evidence value stays out")
        XCTAssertEqual(model.headerTotalSplit?.others.map(\.currency), ["USD"])
        XCTAssertEqual(model.headerBalance?.cents, g.balanceCents)
    }

    /// The rows by kind and bank name every currency, like the groups; the euros stay what they were.
    func testSectionsByKindAndBankShowEveryCurrency() throws {
        for (cents, accounts) in model.groups.map({ ($0.balanceCents, $0.accounts) }) + model.bankGroups.map({ ($0.balanceCents, $0.accounts) }) {
            let sums = AppModel.displaySectionBalances(accounts, enabled: [])
            XCTAssertEqual(sums.last { $0.currency == "EUR" }?.cents ?? 0, cents, "\(accounts.map(\.name))")
        }
        let vault = try XCTUnwrap(model.vault)
        let usd = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 700_00)
        model.reloadAccounts()
        let header = { [model] () throws -> DrawnContent in
            let model = try XCTUnwrap(model)
            let group = try XCTUnwrap(model.groups.first { $0.accounts.contains { $0.id == usd } })
            return try DrawnContent(SectionHeader(name: group.name, sfSymbol: group.sfSymbol,
                                                  balances: AppModel.displaySectionBalances(group.accounts, enabled: []),
                                                  item: .group(group.id)).environment(model).frame(width: 300))
        }
        XCTAssertTrue(try header().contains(Money.format(700_00, currency: "USD")))
        _ = try vault.createOfflineAccount(name: "Euro", kind: .cash, currency: "EUR", openingCents: 5_00)
        model.reloadAccounts()
        let cash = try XCTUnwrap(model.groups.first { $0.accounts.contains { $0.id == usd } })
        XCTAssertEqual(AppModel.displaySectionBalances(cash.accounts, enabled: []).map(\.currency), ["USD", "EUR"])
        let both = try header()
        for text in [Money.format(700_00, currency: "USD"), Money.format(cash.balanceCents)] { XCTAssertTrue(both.contains(text), both.text) }
        try vault.setAccountIncludeInTotal(accountId: usd, includeInTotal: false)
        model.reloadAccounts()
        XCTAssertFalse(try header().contains(Money.format(700_00, currency: "USD")), "left out of the total")
    }

    /// A group whose accounts all have the same foreign currency shows their sum in it, not zero.
    func testAGroupOfOneForeignCurrencyShowsItsSum() throws {
        let vault = try XCTUnwrap(model.vault)
        let ids = try [700_00, 50_00].map { try vault.createOfflineAccount(name: "Dollar \($0)", kind: .cash, currency: "USD", openingCents: $0) }
        model.reloadAccounts()
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Reise (569)", moving: ids[0]))
        model.sidebarSelection = .userGroup(uuid)
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(700_00, currency: "USD"))
        let second = try XCTUnwrap(model.allAccounts.first { $0.id == ids[1] })
        model.moveAccount(second.id, to: uuid)
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(750_00, currency: "USD"))
        #if os(macOS)
        let part = StreamHeaderCard.Part.notes
        #else
        let part = StreamHeaderCard.Part.diagram // holds the notes, too
        #endif
        let header = try DrawnContent(StreamHeaderCard(part: part).environment(try XCTUnwrap(model)).frame(width: 900))
        XCTAssertFalse(header.contains("Zusätzlich"), header.text)

        // a euro account beside them: the euros, and the dollars next to them
        let eur = try vault.createOfflineAccount(name: "Euro (569)", kind: .cash, currency: "EUR", openingCents: 5_00)
        model.reloadAccounts()
        model.moveAccount(eur, to: uuid)
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(5_00, currency: "EUR"))
        XCTAssertEqual(model.headerTotalSplit?.others.map(\.cents), [750_00])
        let mixed = try DrawnContent(StreamHeaderCard(part: part).environment(try XCTUnwrap(model)).frame(width: 900))
        XCTAssertTrue(mixed.contains(Money.format(750_00, currency: "USD")), mixed.text)

        // filtered to some of its accounts: only those count, in the band and next to it
        model.categoryAccountFilter = Set(ids)
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(750_00, currency: "USD"))
        XCTAssertNil(model.headerTotalSplit?.others.first)
        model.categoryAccountFilter = [eur]
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(5_00, currency: "EUR"))
        XCTAssertNil(model.headerTotalSplit, "the group's dollars are filtered out")
        model.categoryAccountFilter = [eur, ids[1]]
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(5_00, currency: "EUR"))
        XCTAssertEqual(model.headerTotalSplit?.others.map(\.cents), [50_00])
    }

    /// „Alle Konten“ with accounts in dollars only does not call them euros.
    func testAllAccountsInOneForeignCurrencyKeepIt() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        _ = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 700_00)
        _ = try vault.createOfflineAccount(name: "Festgeld", kind: .timeDeposit, currency: "USD", openingCents: 100_00)
        model.reloadAll()
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(700_00, currency: "USD"))
        XCTAssertEqual(model.headerOverallTotal, 800_00, "the line below, in the same currency")
        model.sidebarSelection = .group(try XCTUnwrap(model.groups.first { $0.accounts.contains { $0.kind == .cash } }).id)
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(700_00, currency: "USD"), "by kind")

        // euros only in a deposit: the line below names them in euros
        _ = try vault.createOfflineAccount(name: "Sparbrief", kind: .timeDeposit, currency: "EUR", openingCents: 1_000_00)
        model.reloadAll()
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(700_00, currency: "USD"))
        XCTAssertEqual(model.headerOverallTotal, 1_000_00)
        let band = try DrawnContent(StreamHeaderCard(part: .band).environment(model).frame(width: 900))
        XCTAssertTrue(band.contains(Money.format(1_000_00, currency: "EUR")), band.text)
    }

    // MARK: view switch & per-device state

    func testViewChoiceAndCollapseStatePersist() throws {
        let g = try XCTUnwrap(groups.first)
        model.toggleCollapsed(g)
        XCTAssertTrue(model.collapsedUserGroups.contains(g.uuid))
        model.accountView = .byKind

        // a new model (next app launch) restores both
        let next = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(next.accountView, .byKind)
        XCTAssertEqual(next.accountViewChoice, .byKind)
        // the demo vaults of a run are copies with the same uuids: the group is there, still collapsed
        XCTAssertTrue(next.userGroups.contains { $0.uuid == g.uuid })
        XCTAssertEqual(next.collapsedUserGroups, [g.uuid])

        model.toggleCollapsed(g)
        XCTAssertFalse(model.collapsedUserGroups.contains(g.uuid))
    }

    func testKindViewIsUnaffectedByUserGroups() throws {
        let kindBefore = model.groups.map { ($0.name, $0.accounts.map(\.id)) }
        let visa = try account(.creditCard)
        model.createUserGroup(name: "Karten", moving: visa.id)
        model.deleteUserGroup(try XCTUnwrap(groups.first))
        XCTAssertEqual(model.groups.map(\.name), kindBefore.map(\.0))
        XCTAssertEqual(model.groups.map { $0.accounts.map(\.id) }, kindBefore.map(\.1), "'Nach Kontoart' never changes")
    }

    // MARK: Gruppen bearbeiten (Sheet)

    func testEditGroupsOpensGroupManagerSheet() {
        XCTAssertFalse(model.showGroupManager)
        model.openGroupManager()
        XCTAssertTrue(model.showGroupManager)
        XCTAssertEqual(model.settingsTab, .general, "no Settings tab involved any more")
        #if os(macOS)
        XCTAssertFalse(model.settingsRequested)
        #else
        XCTAssertFalse(model.showSettings)
        #endif
    }

    /// GitHub #33: the merchant-logo tip's "Einstellungen …" opens "Händler" (section Händler-Logos, #1373).
    func testOpenSettingsOnLogoPane() {
        model.openSettings(.merchants)
        XCTAssertEqual(model.settingsTab, .merchants)
        #if os(macOS)
        XCTAssertTrue(model.settingsRequested)
        #else
        XCTAssertTrue(model.showSettings)
        #endif
    }

    func testAccountCountAndDeleteTexts() throws {
        XCTAssertEqual(accountCountText(0), String(localized: "Keine Konten"))
        XCTAssertEqual(accountCountText(1), String(localized: "1 Konto"))
        XCTAssertEqual(accountCountText(3), String(localized: "3 Konten"))
        let single = try XCTUnwrap(groups.first { $0.accounts.count == 1 })
        XCTAssertFalse(deleteMessage(single).contains("1 Konten"))
    }

    // MARK: drag payloads

    func testDragPayloadsRoundTrip() {
        XCTAssertEqual(GroupDrag.accountID(GroupDrag.account(42)), 42)
        XCTAssertEqual(GroupDrag.groupUUID(GroupDrag.group("abc-123")), "abc-123")
        XCTAssertNil(GroupDrag.accountID(GroupDrag.group("1")))
        XCTAssertNil(GroupDrag.groupUUID(GroupDrag.account(1)))
        XCTAssertNil(GroupDrag.accountID("hello"))
    }

    // MARK: a longer session

    func testRandomisedSessionStaysConsistent() throws {
        var rng = SeededRandom(seed: 2026)
        var created = 0
        for step in 0..<60 {
            let accounts = model.allAccounts
            switch rng.next() % 6 {
            case 0 where groups.count < 6:
                created += 1
                let symbols = SymbolCatalog.sections.flatMap { $0.items.map(\.symbol) }
                model.createUserGroup(name: "G\(created)", symbol: symbols[Int(rng.next() % 12)])
            case 1 where !groups.isEmpty:
                let a = accounts[Int(rng.next() % UInt64(accounts.count))]
                let g = groups[Int(rng.next() % UInt64(groups.count))]
                model.moveAccount(a.id, to: g.uuid, at: Int(rng.next() % 4))
            case 2:
                model.moveAccount(accounts[Int(rng.next() % UInt64(accounts.count))].id, to: nil)
            case 3 where groups.count > 1:
                model.moveUserGroups(from: IndexSet(integer: Int(rng.next() % UInt64(groups.count))), to: 0)
            case 4 where groups.count > 2:
                model.deleteUserGroup(groups[Int(rng.next() % UInt64(groups.count))])
            case 5 where !groups.isEmpty:
                let g = groups[Int(rng.next() % UInt64(groups.count))]
                model.updateUserGroup(g, includeInTotal: !g.includeInTotal)
            default:
                break
            }
            assertConsistent()
            if model.errorMessage != nil { XCTFail("step \(step): \(model.errorMessage!)"); return }
        }
        XCTAssertEqual(model.allAccounts.count, 16)
        let excluded = model.allAccounts.filter { !$0.inTotal }.map(\.id)
        XCTAssertTrue(model.liquidAccounts.allSatisfy { !excluded.contains($0.id) })
    }

    // MARK: sidebar search

    func testSidebarSearchFindsOwnerAndSpacedIban() throws {
        let giro = try account(.checking)
        XCTAssertEqual(giro.owner, "Erika Mustermann")
        XCTAssertFalse(giro.iban.isEmpty)

        model.sidebarAccountSearch = "erika"
        XCTAssertTrue(model.isSidebarAccountSearching)
        let byOwner = model.allAccounts.filter(model.isSidebarAccountListed)
        XCTAssertTrue(byOwner.contains(where: { $0.id == giro.id }))
        XCTAssertGreaterThanOrEqual(byOwner.count, 5, "bank accounts share the demo owner")
        XCTAssertFalse(
            byOwner.contains(where: { $0.name == "Autokredit" }),
            "manual loan has no Kontoinhaber"
        )

        model.sidebarAccountSearch = "DE89 3704 0044 0532 0130 00"
        let byIban = model.allAccounts.filter(model.isSidebarAccountListed)
        XCTAssertEqual(byIban.map(\.id), [giro.id], "spaced IBAN finds the stored value")

        model.sidebarAccountSearch = "0532 013000"
        XCTAssertEqual(
            model.allAccounts.filter(model.isSidebarAccountListed).map(\.id),
            [giro.id],
            "account number with spaces"
        )

        model.sidebarAccountSearch = "Girokonto"
        XCTAssertEqual(model.allAccounts.filter(model.isSidebarAccountListed).map(\.id), [giro.id])

        model.sidebarAccountSearch = "xyz-gibt-es-nicht"
        XCTAssertTrue(model.allAccounts.filter(model.isSidebarAccountListed).isEmpty)
        XCTAssertTrue(model.userGroups.filter(model.isUserGroupListed).isEmpty)

        model.sidebarAccountSearch = ""
        XCTAssertFalse(model.isSidebarAccountSearching)
        XCTAssertEqual(model.allAccounts.filter(model.isSidebarAccountListed).count, model.allAccounts.count)
    }

    func testSidebarSearchOpensCollapsedGroupsWithHits() throws {
        let giro = try account(.checking)
        let parent = try XCTUnwrap(model.userGroup(of: giro))
        model.collapsedUserGroups.insert(parent.uuid)
        XCTAssertFalse(model.isUserGroupOpen(parent))

        model.sidebarAccountSearch = giro.iban
        XCTAssertTrue(model.isUserGroupListed(parent))
        XCTAssertTrue(model.isUserGroupOpen(parent), "search expands groups with hits")
    }

    // MARK: by bank

    func testBankViewGroupsDemoAccounts() throws {
        model.accountView = .byBank
        XCTAssertEqual(model.accountView, .byBank)
        let banks = model.bankGroups
        XCTAssertEqual(banks.map(\.name), ["Amazon", "Musterbank", "PayPal", "Ohne Bank"])
        let muster = try XCTUnwrap(banks.first { $0.id == "Musterbank" })
        let orphan = try XCTUnwrap(banks.first { $0.id.isEmpty })
        XCTAssertEqual(banks.reduce(0) { $0 + $1.accounts.count }, model.allAccounts.count)
        XCTAssertTrue(orphan.accounts.contains(where: { $0.name == "Autokredit" }), "manual loan has no bank name")

        let giro = try account(.checking)
        model.sidebarSelection = .bank(muster.id) // synchronous: the title follows the loaded data (#1396)
        XCTAssertEqual(model.sidebarSelection, .bank("Musterbank"))
        XCTAssertEqual(Set(model.selectionAccountIDs), Set(muster.accounts.map(\.id)))
        XCTAssertEqual(model.title, "Musterbank")
        XCTAssertEqual(model.bankGroupKey(for: giro), "Musterbank")

        model.toggleCollapsedBank("Musterbank")
        XCTAssertFalse(model.isBankGroupOpen("Musterbank"))
        model.sidebarAccountSearch = "Girokonto"
        XCTAssertTrue(model.isBankGroupOpen("Musterbank"), "search expands bank sections")
    }

    func testRecursiveCollapseAndExpandForNestedUserGroups() throws {
        let parentUUID = try XCTUnwrap(model.createUserGroup(name: "Girokonto (Rec)"))
        let childUUID = try XCTUnwrap(model.createUserGroup(name: "Bank (Rec)", parent: parentUUID))
        let grandUUID = try XCTUnwrap(model.createUserGroup(name: "Unterordner (Rec)", parent: childUUID))
        let siblingUUID = try XCTUnwrap(model.createUserGroup(name: "Depot (Rec)"))

        let parent = try XCTUnwrap(model.userGroups.first { $0.uuid == parentUUID })
        let child = try XCTUnwrap(model.userGroups.first { $0.uuid == childUUID })
        let grand = try XCTUnwrap(model.userGroups.first { $0.uuid == grandUUID })
        let sibling = try XCTUnwrap(model.userGroups.first { $0.uuid == siblingUUID })

        XCTAssertTrue(model.isUserGroupOpen(parent))
        XCTAssertTrue(model.isUserGroupOpen(child))
        XCTAssertTrue(model.isUserGroupOpen(grand))

        // Option-click on open parent collapses parent AND every descendant, leaving siblings untouched.
        model.toggleCollapsed(parent, recursive: true)
        XCTAssertFalse(model.isUserGroupOpen(parent))
        XCTAssertFalse(model.isUserGroupOpen(child))
        XCTAssertFalse(model.isUserGroupOpen(grand))
        XCTAssertTrue(model.isUserGroupOpen(sibling))

        // Normal reopen of parent keeps descendants collapsed.
        model.toggleCollapsed(parent, recursive: false)
        XCTAssertTrue(model.isUserGroupOpen(parent))
        XCTAssertFalse(model.isUserGroupOpen(child))
        XCTAssertFalse(model.isUserGroupOpen(grand))

        // Collapse parent normally, then Option-click to expand entire subtree at once.
        model.toggleCollapsed(parent, recursive: false)
        model.toggleCollapsed(parent, recursive: true)
        XCTAssertTrue(model.isUserGroupOpen(parent))
        XCTAssertTrue(model.isUserGroupOpen(child))
        XCTAssertTrue(model.isUserGroupOpen(grand))
    }

    func testRecursiveAllAccountsAndCategoriesCollapseAndExpand() throws {
        // All accounts recursive toggle collapses every group in active mode, then expands them.
        model.accountView = .byBank
        model.allAccountsCollapsed = false
        model.collapsedBankGroups = []

        model.toggleAllAccountsCollapsed(recursive: true)
        XCTAssertTrue(model.allAccountsCollapsed)
        for bg in model.bankGroups {
            XCTAssertTrue(model.collapsedBankGroups.contains(bg.id))
        }
        model.toggleAllAccountsCollapsed(recursive: true)
        XCTAssertFalse(model.allAccountsCollapsed)
        for bg in model.bankGroups {
            XCTAssertFalse(model.collapsedBankGroups.contains(bg.id))
        }

        // Categories recursive toggle covers parent + descendant branches (not leaves).
        let rootBranch = try XCTUnwrap(model.categoryTree.first { !($0.children ?? []).isEmpty })
        model.expandedCategories = []
        model.toggleExpandedCategory(rootBranch.id, recursive: true)
        for id in rootBranch.branchIDs {
            XCTAssertTrue(model.expandedCategories.contains(id))
        }
        model.toggleExpandedCategory(rootBranch.id, recursive: true)
        for id in rootBranch.branchIDs {
            XCTAssertFalse(model.expandedCategories.contains(id))
        }

        // Categories section recursive toggle expands all branches / clears all branches.
        model.categoriesCollapsed = true
        model.expandedCategories = []
        model.toggleCategoriesCollapsed(recursive: true)
        XCTAssertFalse(model.categoriesCollapsed)
        XCTAssertEqual(model.expandedCategories, Set(model.categoryTree.allBranchIDs))
        model.toggleCategoriesCollapsed(recursive: true)
        XCTAssertTrue(model.categoriesCollapsed)
        XCTAssertTrue(model.expandedCategories.isEmpty)

        // Double-click helper toggles the selected collapsible row and ignores non-collapsible rows.
        model.sidebarSelection = .category(rootBranch.id)
        XCTAssertEqual(model.selectedSidebarChevronIndent(), 0)
        model.toggleSelectedSidebarNode(recursive: false)
        XCTAssertTrue(model.expandedCategories.contains(rootBranch.id))
        model.toggleSelectedSidebarNode(recursive: false)
        XCTAssertFalse(model.expandedCategories.contains(rootBranch.id))

        model.sidebarSelection = .wealth
        XCTAssertNil(model.selectedSidebarChevronIndent())
    }
}

/// Deterministic random numbers (SplitMix64), so a failure is reproducible.
struct SeededRandom {
    private var state: UInt64
    init(seed: UInt64) { state = seed }
    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}
