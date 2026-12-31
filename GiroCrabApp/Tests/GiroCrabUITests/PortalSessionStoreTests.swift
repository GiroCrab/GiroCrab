import XCTest
import WebKit
import GiroCrabCore
@testable import GiroCrabUI

/// Each portal login keeps its session in a browser data store of its own (#3001):
/// two Amex logins must not share the cookies of whichever signed in last.
@MainActor
final class PortalSessionStoreTests: XCTestCase {
    private var model: AppModel!
    /// Stores a test made: the stores live on disk, none is left behind.
    private var made: [UUID] = []

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        for id in made { await removePortalDataStore(id) }
        model = nil
    }

    private func store(_ c: BankConnection) async throws -> WKWebsiteDataStore {
        let store = await model.portalDataStore(c)
        made.append(try XCTUnwrap(store.identifier))
        return store
    }

    private func storedID(_ c: BankConnection) -> String {
        model.revealSetting(AppModel.portalStoreKey(c.id))
    }

    private func signIn(_ store: WKWebsiteDataStore) async throws {
        try await Self.signIn(store)
    }

    /// A portal session cookie in `store` (also makes the store exist on disk).
    static func signIn(_ store: WKWebsiteDataStore) async throws {
        let cookie = try XCTUnwrap(HTTPCookie(properties: [
            .domain: "global.americanexpress.com", .path: "/", .name: "session", .value: "x",
            .secure: "TRUE", .expires: Date().addingTimeInterval(3600),
        ]))
        await store.httpCookieStore.setCookie(cookie)
    }

    /// Waits for the store cleanup a deletion, an unlock or a merge starts in the background:
    /// true once `id` is off the vault's list and gone from WebKit.
    /// Gives up after 30 s: on a busy machine WebKit takes far longer than the usual few ms.
    static func storeRemoved(_ id: UUID, from v: Vault) async throws -> Bool {
        let deadline = ContinuousClock.now + .seconds(30)
        while ContinuousClock.now < deadline {
            let listed = try v.getSetting(key: AppModel.removedPortalStoresKey) ?? ""
            let stores = await WKWebsiteDataStore.allDataStoreIdentifiers
            if !listed.contains(id.uuidString), !stores.contains(id) { return true }
            try await Task.sleep(for: .milliseconds(10))
        }
        return false
    }

    func testEveryLoginGetsItsOwnStoreAndKeepsIt() async throws {
        let logins = model.connections
        XCTAssertGreaterThanOrEqual(logins.count, 2)
        let a = logins[0], b = logins[1]

        let first = try await store(a)
        let other = try await store(b)
        let again = await model.portalDataStore(a)

        XCTAssertTrue(first.isPersistent, "a login's session survives restarts")
        XCTAssertNotEqual(first.identifier, other.identifier, "two logins, two sessions")
        XCTAssertEqual(first.identifier, again.identifier, "the next sync reuses the session")
        XCTAssertEqual(first.identifier?.uuidString, storedID(a))
    }

    func testSignedInLoginDoesNotSignInTheOther() async throws {
        let a = model.connections[0], b = model.connections[1]
        try await signIn(try await store(a))
        let cookies = await (try await store(b)).httpCookieStore.allCookies()
        XCTAssertTrue(cookies.isEmpty, "the second login opens signed out")
    }

    func testClearingASessionClearsOnlyThatLogin() async throws {
        let a = model.connections[0], b = model.connections[1]
        let storeA = try await store(a), storeB = try await store(b)
        try await signIn(storeA)
        try await signIn(storeB)

        await model.forgetPortalSession(a)

        let leftA = await storeA.httpCookieStore.allCookies()
        let leftB = await storeB.httpCookieStore.allCookies()
        XCTAssertTrue(leftA.isEmpty)
        XCTAssertEqual(leftB.map(\.name), ["session"], "the other login stays signed in")
    }

    func testRemovingALoginRemovesItsStore() async throws {
        let a = model.connections[0], b = model.connections[1]
        let id: UUID
        do {
            // signed in, then closed: WebKit removes no store that is still in use
            let storeA = try await store(a)
            try await signIn(storeA)
            id = try XCTUnwrap(storeA.identifier)
        }
        _ = try await store(b)
        let before = await WKWebsiteDataStore.allDataStoreIdentifiers
        XCTAssertTrue(before.contains(id))

        model.removeConnection(a.id)
        XCTAssertEqual(storedID(a), "", "a later login never reuses the removed one's session")
        await model.removeDeletedPortalStores()

        let after = await WKWebsiteDataStore.allDataStoreIdentifiers
        XCTAssertFalse(after.contains(id))
        XCTAssertEqual(model.revealSetting(AppModel.removedPortalStoresKey), "", "nothing left to remove")
        XCTAssertFalse(storedID(b).isEmpty)
    }

    /// The shared browser store is the user's own: removing a demo login signs nobody out.
    /// With real data the session goes with the last login of its portal.
    func testTheSharedSessionGoesWithTheLastRealLoginOnly() throws {
        clearBankingBlock()  // the policy check cannot reach the network in a test run
        defer { clearBankingBlock() }
        let vault = try XCTUnwrap(model.vault)
        let first = try vault.addBankConnection(connector: .schwaebischHall, displayName: "", loginName: "eins")
        let second = try vault.addBankConnection(connector: .schwaebischHall, displayName: "", loginName: "zwei")
        model.connections = try vault.listBankConnections()
        let wasDemo = model.demoActive
        defer { model.demoActive = wasDemo }

        model.demoActive = false
        XCTAssertNil(model.portalSignedOut(byRemoving: first), "the other login still uses it")
        model.connections.removeAll { $0.id == first }
        XCTAssertEqual(model.portalSignedOut(byRemoving: second), .schwaebischHall)
        model.demoActive = true
        XCTAssertNil(model.portalSignedOut(byRemoving: second))
    }

    /// A login `demo` next to a real one never signs in to the portal: it neither keeps the
    /// real login's session nor takes it along.
    func testASimulatedLoginDoesNotCountForTheSharedSession() throws {
        clearBankingBlock()  // the policy check cannot reach the network in a test run
        defer { clearBankingBlock() }
        let vault = try XCTUnwrap(model.vault)
        let real = try vault.addBankConnection(connector: .schwaebischHall, displayName: "", loginName: "eins")
        let simulated = try vault.addBankConnection(connector: .schwaebischHall, displayName: "", loginName: "Demo")
        model.connections = try vault.listBankConnections()
        let wasDemo = model.demoActive
        defer { model.demoActive = wasDemo }

        model.demoActive = false
        XCTAssertEqual(model.portalSignedOut(byRemoving: real), .schwaebischHall)
        XCTAssertNil(model.portalSignedOut(byRemoving: simulated))
        model.connections.removeAll { $0.id == real }
        XCTAssertNil(model.portalSignedOut(byRemoving: simulated))
    }

    /// A sign-in still open would write the session back after it was removed.
    func testRemovingALoginClosesItsSignIn() throws {
        let a = model.connections[0], b = model.connections[1]
        model.webLoginConnection = b
        model.removeConnection(a.id)
        XCTAssertEqual(model.webLoginConnection?.id, b.id)
        model.removeConnection(b.id)
        XCTAssertNil(model.webLoginConnection)
    }

    func testAStoreStillInUseStaysListedForLater() async throws {
        let a = model.connections[0]
        let storeA = try await store(a)
        try await signIn(storeA)

        model.removeConnection(a.id)
        await model.removeDeletedPortalStores()

        XCTAssertEqual(model.revealSetting(AppModel.removedPortalStoresKey), storeA.identifier?.uuidString,
                       "removed on a later try, not forgotten")
        withExtendedLifetime(storeA) {}
    }

    func testLockedVaultGetsAStoreThatKeepsNothing() async {
        let a = model.connections[0]
        model.releaseVaultState()
        let store = await model.portalDataStore(a)
        XCTAssertFalse(store.isPersistent, "never the shared store")
        XCTAssertNil(store.identifier)
    }

    /// A store identifier captured while the vault is open clears the store even if
    /// the vault locks before the asynchronous cleanup runs.
    func testForgettingWithCapturedStoreIDSurvivesVaultLock() async throws {
        let a = model.connections[0]
        let store = try await store(a)
        let storeID = try XCTUnwrap(model.portalStoreID(a.id))
        try await signIn(store)

        model.releaseVaultState()
        await model.forgetPortalSession(a, storeID: storeID)

        let left = await store.httpCookieStore.allCookies()
        XCTAssertTrue(left.isEmpty)
    }

    /// A connection deleted before its first store was allocated never gets a persistent
    /// store or a leftover identifier.
    func testDeletedPortalLoginGetsNoPersistentStore() async throws {
        clearBankingBlock() // the policy check cannot reach the network in a test run
        defer { clearBankingBlock() }
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.addBankConnection(connector: .americanExpress, displayName: "Amex", loginName: "test@example.com")
        let connection = try XCTUnwrap(vault.listBankConnections().first { $0.id == id })
        try vault.deleteBankConnection(connectionId: id)

        let store = await model.portalDataStore(connection)

        XCTAssertFalse(store.isPersistent)
        XCTAssertTrue(model.revealSetting(AppModel.portalStoreKey(id)).isEmpty)
    }
}
