import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The TAN method chosen for a FinTS login in its edit sheet (#2047).
@MainActor
final class FinTsTanChoiceTests: XCTestCase {
    private var model: AppModel!
    private var login: Int64 = 0
    private let offered = [
        FinTsTanFunction(code: "913", name: "chipTAN-QR"),
        FinTsTanFunction(code: "910", name: "chipTAN manuell"),
    ]

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        await model.merchantStatsTask?.value
        login = try XCTUnwrap(model.connections.first { $0.connector == .volksbankKasselGoettingen }?.id)
    }

    override func tearDown() async throws { model = nil }

    func testChoiceIsStoredAndShownWhileTheBankOffersIt() {
        XCTAssertEqual(
            model.finTsTanFunctions(login),
            [FinTsTanFunction(code: "946", name: "SecureGo plus")],
            "the demo login carries the seeded demo FinTS TAN method"
        )
        XCTAssertEqual(model.finTsTanChoice(login, offered: offered), "")
        XCTAssertTrue(model.setFinTsTanChoice(login, "910"))
        XCTAssertEqual(model.finTsTanChoice(login, offered: offered), "910")
        // no longer offered: shown as "Automatisch", as the core then picks automatically
        XCTAssertEqual(model.finTsTanChoice(login, offered: [offered[0]]), "")
        XCTAssertTrue(model.setFinTsTanChoice(login, ""))
        XCTAssertEqual(model.revealSetting(AppModel.finTsTanChoiceKey(login)), "")
    }

    /// The sheet's draft: a change is seen, a failed write keeps it for the next try, nothing
    /// unchanged is written.
    func testDraftStaysChangedUntilItIsStored() {
        var draft = TanChoiceDraft("913")
        XCTAssertFalse(draft.changed)
        XCTAssertTrue(draft.save { _ in XCTFail("nothing changed"); return false })

        draft.value = "910"
        XCTAssertTrue(draft.changed)
        XCTAssertFalse(draft.save { _ in false })
        XCTAssertEqual(draft.value, "910")
        XCTAssertTrue(draft.changed, "a failed write is not stored")

        var written: [String] = []
        XCTAssertTrue(draft.save { written.append($0); return true })
        XCTAssertEqual(written, ["910"])
        XCTAssertFalse(draft.changed)
        XCTAssertEqual(draft.stored, "910")
    }

    func testAWriteThatFailsReportsIt() {
        model.releaseVaultState()   // what `lock()` does; the demo itself never locks
        XCTAssertFalse(model.setFinTsTanChoice(login, "910"))
    }
}
