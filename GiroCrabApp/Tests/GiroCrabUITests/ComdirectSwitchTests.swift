import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// „Abrufweg umstellen“ waits for a running fetch (#3252): a fetch of the old way
/// stores its result after the switch and could clear the full fetch it asks for.
@MainActor
final class ComdirectSwitchTests: XCTestCase {
    func testSwitchWaitsForARunningFetch() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        clearBankingBlock()  // the policy check cannot reach the network in a test run
        defer { clearBankingBlock() }
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.addFintsConnection(
            blz: "20041155", url: "https://fints.comdirect.de/fints",
            displayName: "comdirect", loginName: "switch-test", tanMedium: "")
        let connector = { try vault.listBankConnections().first { $0.id == id }?.connector }

        model.syncingConnectionID = id
        XCTAssertFalse(model.switchComdirectAccess(id), "the settings sheet would close")
        XCTAssertNotNil(model.errorMessage, "the switch ran while a fetch was running")
        XCTAssertNotEqual(try connector(), .comdirect)

        model.errorMessage = nil
        model.syncingConnectionID = nil
        XCTAssertTrue(model.switchComdirectAccess(id))
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(try connector(), .comdirect)
    }
}
