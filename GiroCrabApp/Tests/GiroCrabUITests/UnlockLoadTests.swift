import XCTest
import WebKit
import GiroCrabCore
@testable import GiroCrabUI

/// Unlocking loads the own vault's first lists off the main thread and shows
/// the main view only with them (the lock screen's crab keeps moving meanwhile).
@MainActor
final class UnlockLoadTests: XCTestCase {
    private let realDataKey = "girocrab.hasRealData"
    private var hadRealData: Any?
    private var url: URL!

    override func setUp() async throws {
        hadRealData = AppDefaults.store.object(forKey: realDataKey)
        url = FileManager.default.temporaryDirectory.appendingPathComponent("unlock-load-\(UUID().uuidString).girocrab")
    }

    override func tearDown() async throws {
        AppDefaults.store.set(hadRealData, forKey: realDataKey)
        for suffix in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + suffix) }
    }

    private func makeVault() throws -> Vault {
        try AppModel.openSeededDemoVault(at: url, key: Data(repeating: 7, count: 32))
    }

    func testMainViewAppearsOnlyWithTheLoadedLists() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try makeVault()
        model.sidebarSelection = .newBookings
        model.vaultState = .unlocking

        let load = Task { await model.useOwnVaultAfterUnlock(v, hop: Task {}) }
        // the synchronous part ran no booking scan and left the lock screen up
        await Task.yield()
        XCTAssertEqual(model.vaultState, .unlocking)
        XCTAssertTrue(model.bookings.isEmpty)
        await load.value
        model.stopAutoSync()

        XCTAssertEqual(model.vaultState, .open)
        XCTAssertFalse(model.isDemo)
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertFalse(model.isLoadingSelection)
        let expected = try v.listTransactions(filter: model.currentFilter).transactions.map(\.id)
        XCTAssertFalse(expected.isEmpty)
        XCTAssertEqual(model.bookings.map(\.id), expected)
        XCTAssertEqual(model.selectedBookingID, expected.first)

        // same state as the synchronous switch to that vault
        let history = model.history.map(\.balanceCents), categories = model.categories.map(\.totalCents)
        let recurring = model.recurring.map(\.baseKey), groups = model.groups.map(\.id)
        XCTAssertFalse(history.isEmpty)
        model.useVault(v, demo: false)
        model.stopAutoSync()
        XCTAssertEqual(model.bookings.map(\.id), expected)
        XCTAssertEqual(model.history.map(\.balanceCents), history)
        XCTAssertEqual(model.categories.map(\.totalCents), categories)
        XCTAssertEqual(model.recurring.map(\.baseKey), recurring)
        XCTAssertEqual(model.groups.map(\.id), groups)
    }

    /// A login deleted while its portal session could not go (vault locked, store still in
    /// use): unlocking removes the session (#3001).
    func testUnlockRemovesThePortalSessionsOfDeletedLogins() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try makeVault()
        let id = UUID()
        do { try await PortalSessionStoreTests.signIn(WKWebsiteDataStore(forIdentifier: id)) }
        let before = await WKWebsiteDataStore.allDataStoreIdentifiers
        XCTAssertTrue(before.contains(id))
        try v.setSetting(key: AppModel.removedPortalStoresKey, value: id.uuidString)
        model.vaultState = .unlocking

        await model.useOwnVaultAfterUnlock(v, hop: Task {})
        model.stopAutoSync()

        let removed = try await PortalSessionStoreTests.storeRemoved(id, from: v)
        if !removed { await removePortalDataStore(id) }
        XCTAssertTrue(removed)
    }

    /// Locked again (or switched to the demo) while loading: the main view must not open.
    func testLockDuringLoadKeepsTheLockScreen() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try makeVault()
        model.vaultState = .unlocking
        let load = Task { await model.useOwnVaultAfterUnlock(v, hop: Task {}) }
        await Task.yield()
        model.vaultState = .locked
        await load.value
        model.stopAutoSync()
        XCTAssertEqual(model.vaultState, .locked)
    }

    /// Locked while the file is being opened: nothing is shown, the file is free again
    /// and the next unlock opens it.
    func testLockWhileOpeningKeepsTheLockScreen() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let key = Data(repeating: 7, count: 32)
        _ = try makeVault()
        AppDefaults.store.set(true, forKey: realDataKey)
        var ranAction = false
        model.pendingOwnVaultAction = { ranAction = true }

        model.vaultState = .unlocking
        model.onOpeningOwnVault = { [weak model] in
            XCTAssertNil(model?.ownVault)
            model?.lock()
        }
        let shown = try await model.openOwnVault(path: url.path, key: key) != nil
        model.stopAutoSync()
        XCTAssertFalse(shown)
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertNil(model.ownVault)
        XCTAssertNil(model.pendingOwnVaultAction)
        XCTAssertFalse(ranAction)
        XCTAssertTrue(model.demoDismissedLock, "no automatic prompt after locking")
        XCTAssertFalse(model.isUnlocked, "the demo it was opened from is gone too")
        XCTAssertFalse(model.isDemo)

        // would throw while the dropped vault still held the file
        model.onOpeningOwnVault = nil
        model.vaultState = .unlocking
        let v = try await model.openOwnVault(path: url.path, key: key)
        model.stopAutoSync()
        XCTAssertNotNil(v)
        XCTAssertTrue(model.vault === v)
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertFalse(ranAction)
    }

    /// The last start found the vault empty, a sync has filled it since: what counts is what it holds.
    func testLockWhileOpeningAFilledVaultLastSeenEmptyLocks() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        _ = try makeVault()
        AppDefaults.store.set(false, forKey: realDataKey)
        model.vaultState = .unlocking
        model.onOpeningOwnVault = { [weak model] in model?.lock() }
        let v = try await model.openOwnVault(path: url.path, key: Data(repeating: 7, count: 32))
        model.stopAutoSync()
        XCTAssertNil(v)
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertTrue(AppModel.vaultMayHoldRealData, "or a cancelled unlock and the next start would show the demo")
    }

    /// No accounts now, but there were some: a sync can bring them back right after opening.
    func testLockWhileOpeningAnEmptyVaultThatHeldDataLocks() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        AppDefaults.store.set(true, forKey: realDataKey)
        model.vaultState = .unlocking
        model.onOpeningOwnVault = { [weak model] in model?.lock() }
        let v = try await model.openOwnVault(path: url.path, key: Data(repeating: 7, count: 32))
        XCTAssertNil(v)
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertFalse(model.isDemo)
    }

    /// Locked while the demo is being loaded for a vault without accounts: the lock screen stays.
    func testLockWhileTheDemoLoadsForAnEmptyVaultKeepsTheLockScreen() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        _ = try makeVault()
        AppDefaults.store.set(true, forKey: realDataKey)
        model.vaultState = .unlocking
        model.onOpeningOwnVault = { [weak model] in model?.lock() }
        _ = try await model.openOwnVault(path: url.path, key: Data(repeating: 7, count: 32)) // on the lock screen now
        XCTAssertFalse(model.demoActive)

        let v = try Vault.open(path: url.path, key: Data(repeating: 7, count: 32))
        model.vaultState = .unlocking
        let opening = Task { await model.adoptOpenedOwnVault(v, isEmpty: true) }
        while model.ownVault == nil { await Task.yield() }
        model.lock()
        await opening.value
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertFalse(model.isDemo)
        XCTAssertNil(model.toast)
    }

    /// First start and empty vault: nothing to protect yet, the demo comes as before.
    func testLockWhileOpeningAnEmptyVaultStillShowsTheDemo() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        AppDefaults.store.set(false, forKey: realDataKey)
        model.vaultState = .unlocking
        var asked = false
        model.onOpeningOwnVault = { [weak model] in model?.lock(); asked = true }
        _ = try await model.openOwnVault(path: url.path, key: Data(repeating: 7, count: 32))
        XCTAssertTrue(asked)
        XCTAssertTrue(model.isDemo)
        XCTAssertTrue(model.hasOwnVault)
        XCTAssertEqual(model.vaultState, .open)
    }

    #if os(macOS)
    /// Stands in for the menu bar: reports tracking like AppKit, without showing anything.
    private final class FakeMainMenu: NSMenu {
        var closes = true
        private(set) var cancelCount = 0
        /// Runs while the unlock starts to wait for the menu, before anything else can go on.
        var onCancel: (() -> Void)?

        func open() { NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: self) }
        func close() { NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: self) }
        override func cancelTracking() {
            cancelCount += 1
            onCancel?()
            if closes { DispatchQueue.main.async { self.close() } }
        }
    }

    private func installFakeMenu() -> FakeMainMenu {
        let previous = NSApplication.shared.mainMenu
        let menu = FakeMainMenu(title: "main")
        NSApp.mainMenu = menu
        MenuBarTracking.install()
        addTeardownBlock { @MainActor in
            menu.close()
            NSApp.mainMenu = previous
        }
        return menu
    }

    /// Waits until the unlock asked the menu to close (a busy machine takes its time).
    private func waitForCancel(_ menu: FakeMainMenu) async throws {
        for _ in 0..<500 where menu.cancelCount == 0 { try await Task.sleep(for: .milliseconds(10)) }
    }

    /// #3055: an open menu is closed before the vault is swapped under the menu bar.
    func testUnlockClosesAnOpenMenuBeforeSwappingTheVault() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try makeVault()
        let menu = installFakeMenu()
        menu.closes = false
        menu.open()
        model.vaultState = .unlocking
        let load = Task { await model.useOwnVaultAfterUnlock(v, hop: Task {}) }
        try await waitForCancel(menu)
        XCTAssertEqual(menu.cancelCount, 1)
        XCTAssertFalse(model.vault === v, "the vault waits for the menu")
        menu.close()
        await load.value
        model.stopAutoSync()
        XCTAssertTrue(model.vault === v)
        XCTAssertEqual(model.vaultState, .open)
    }

    /// #3055: a menu opened while the lists load is closed before the main view appears.
    func testUnlockClosesAMenuOpenedWhileLoading() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try makeVault()
        let menu = installFakeMenu()
        model.vaultState = .unlocking
        await model.useOwnVaultAfterUnlock(v, hop: Task { menu.open() })
        model.stopAutoSync()
        XCTAssertEqual(menu.cancelCount, 1)
        XCTAssertFalse(MenuBarTracking.isMenuOpen)
        XCTAssertEqual(model.vaultState, .open)
    }

    /// The auto lock counts while the opened vault still loads; the open menu holds it there.
    func testAutoLockIsArmedWhileTheVaultLoads() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try makeVault()
        let menu = installFakeMenu()
        menu.closes = false
        menu.open()
        model.vaultState = .unlocking
        XCTAssertFalse(MacAutoLock.armed(model), "Touch ID is still asking")
        let load = Task { await model.adoptOpenedOwnVault(v, isEmpty: false) }
        try await waitForCancel(menu)
        // true from here on, however far the loading gets: the wait for the menu ends by itself after a second
        XCTAssertTrue(MacAutoLock.armed(model))
        model.lock()
        menu.close()
        await load.value
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertFalse(MacAutoLock.armed(model))
    }

    /// Locked and unlocked again while the menu closes: the first unlock must not show the vault
    /// before the second one was authenticated.
    func testLockingAndUnlockingWhileTheMenuClosesWaitsForTheSecondUnlock() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try makeVault()
        let menu = installFakeMenu()
        menu.closes = false
        menu.open()
        model.vaultState = .unlocking
        menu.onCancel = { [weak model] in
            model?.lock()
            XCTAssertEqual(model?.vaultState, .locked)
            model?.vaultState = .unlocking // Touch ID asks again
        }
        let load = Task { await model.adoptOpenedOwnVault(v, isEmpty: false) }
        try await waitForCancel(menu)
        menu.close()
        await load.value
        model.stopAutoSync()
        XCTAssertEqual(model.vaultState, .unlocking)
        XCTAssertNil(model.ownVault)
        XCTAssertFalse(model.vault === v)
    }

    /// Locked and unlocked again while the menu closes: the first unlock must not go on.
    func testANewUnlockWhileTheMenuClosesDoesNotOpenTheEarlierVault() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        model.lock()
        let v = try makeVault()
        let menu = installFakeMenu()
        menu.closes = false
        menu.open()
        model.vaultState = .unlocking
        let first = Task { await model.adoptOpenedOwnVault(v, isEmpty: false) }
        try await waitForCancel(menu)
        model.lock()
        XCTAssertEqual(model.vaultState, .locked)
        model.vaultState = .unlocking // like `unlock()`, which still waits for the key
        menu.close()
        await first.value
        model.stopAutoSync()
        XCTAssertEqual(model.vaultState, .unlocking)
        XCTAssertFalse(model.isUnlocked)
    }

    func testLockWhileTheMenuClosesKeepsTheLockScreen() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try makeVault()
        let menu = installFakeMenu()
        menu.closes = false
        menu.open()
        model.vaultState = .unlocking
        let load = Task { await model.useOwnVaultAfterUnlock(v, hop: Task {}) }
        try await waitForCancel(menu)
        model.vaultState = .locked
        menu.close()
        await load.value
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertFalse(model.vault === v)
    }

    /// A menu that never reports its end must not block the unlock for good.
    func testAMenuThatNeverEndsDoesNotBlockTheUnlock() async {
        let menu = installFakeMenu()
        menu.closes = false
        menu.open()
        await MenuBarTracking.closeOpenMenu()
        XCTAssertFalse(MenuBarTracking.isMenuOpen)
    }

    func testOnlyMenusOfTheMenuBarCount() {
        let menu = installFakeMenu()
        let item = NSMenuItem(title: "Konten", action: nil, keyEquivalent: "")
        let submenu = NSMenu(title: "Konten")
        item.submenu = submenu
        menu.addItem(item)
        let center = NotificationCenter.default
        center.post(name: NSMenu.didBeginTrackingNotification, object: NSMenu(title: "context"))
        XCTAssertFalse(MenuBarTracking.isMenuOpen)
        center.post(name: NSMenu.didBeginTrackingNotification, object: submenu)
        XCTAssertTrue(MenuBarTracking.isMenuOpen)
        center.post(name: NSMenu.didEndTrackingNotification, object: submenu)
        XCTAssertFalse(MenuBarTracking.isMenuOpen)
    }
    #endif
}
