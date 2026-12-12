import XCTest
import WebKit
import GiroCrabCore
@testable import GiroCrabUI

/// Each portal login keeps its session in a browser data store of its own (#3001):
/// two Amex logins must not share the cookies of whichever signed in last.
@MainActor
final class PortalSessionStoreTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        // the stores live on disk: leave none behind
        for c in model.connections { if let id = UUID(uuidString: storedID(c)) { await removePortalDataStore(id) } }
        for id in removed { await removePortalDataStore(id) }
        model = nil
    }

    /// Stores of logins a test removed (`removeConnection` drops them in the background).
    private var removed: [UUID] = []

    private func storedID(_ c: BankConnection) -> String {
        model.revealSetting(AppModel.portalStoreKey(c.id))
    }

    func testEveryLoginGetsItsOwnStoreAndKeepsIt() async throws {
        let logins = model.connections
        XCTAssertGreaterThanOrEqual(logins.count, 2)
        let a = logins[0], b = logins[1]

        let first = await model.portalDataStore(a)
        let other = await model.portalDataStore(b)
        let again = await model.portalDataStore(a)

        XCTAssertTrue(first.isPersistent, "a login's session survives restarts")
        XCTAssertNotNil(first.identifier)
        XCTAssertNotEqual(first.identifier, other.identifier, "two logins, two sessions")
        XCTAssertEqual(first.identifier, again.identifier, "the next sync reuses the session")
        XCTAssertEqual(first.identifier?.uuidString, storedID(a))
        XCTAssertNotEqual(WKWebsiteDataStore.default().identifier, first.identifier)
    }

    func testRemovingALoginDropsItsStore() async throws {
        let a = model.connections[0], b = model.connections[1]
        if let id = await model.portalDataStore(a).identifier { removed.append(id) }
        _ = await model.portalDataStore(b)

        model.removeConnection(a.id)

        XCTAssertEqual(storedID(a), "", "a later login never reuses the removed one's session")
        XCTAssertFalse(storedID(b).isEmpty)
    }
}
