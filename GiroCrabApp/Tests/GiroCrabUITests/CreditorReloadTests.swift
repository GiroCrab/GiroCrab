import XCTest
@testable import GiroCrabUI

/// #2630: the creditor ID field after a reload of the direct debits page.
@MainActor
final class CreditorReloadTests: XCTestCase {
    func testUntouchedFieldTakesSavedID() {
        XCTAssertEqual(
            DirectDebitsView.creditorTextAfterReload(current: "DE11ZZZ0", atStart: "DE11ZZZ0", saved: "DE22ZZZ0"),
            "DE22ZZZ0")
    }

    func testTextTypedDuringLoadStaysAndCanBeSaved() {
        let text = DirectDebitsView.creditorTextAfterReload(current: "DE98ZZZ09999999999", atStart: "", saved: "")
        XCTAssertEqual(text, "DE98ZZZ09999999999")
        XCTAssertTrue(DirectDebitsView.canSaveCreditor(text: text, saved: "", loaded: true))
    }

    func testSuccessfulReloadReportsLoaded() async {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let ok = await model.reloadMandates()
        XCTAssertTrue(ok)
    }

    func testStaleReloadReportsNotLoaded() async {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        guard model.effectiveMandateAccount != nil else { return XCTFail("demo vault has no creditor account") }
        let reload = Task { await model.reloadMandates() }
        await Task.yield() // let the reload start and capture the version
        // a version jump while the read runs makes its result stale
        model.mandatesVersion += 1
        let ok = await reload.value
        XCTAssertFalse(ok)
    }

    func testAnOlderReloadThatEndsLaterKeepsTheNewerList() async {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        guard model.effectiveMandateAccount != nil else { return XCTFail("demo vault has no creditor account") }
        var older: Task<Bool, Never>
        repeat {
            let before = model.mandatesLoad
            older = Task { await model.reloadMandates() }
            while model.mandatesLoad == before { await Task.yield() }
            // it has its number; again if it is already through. From here to the `await`
            // below nothing else runs on the main actor, so it cannot end in between.
        } while model.mandatesShown == model.mandatesLoad
        // what a newer reload leaves behind when it ends first
        model.mandatesLoad += 1
        model.mandatesShown = model.mandatesLoad
        model.mandates = []
        let ok = await older.value
        XCTAssertTrue(ok, "the page counts as loaded: a newer state is shown")
        XCTAssertTrue(model.mandates.isEmpty, "the older list must not come back")
        await model.reloadMandates()
        XCTAssertFalse(model.mandates.isEmpty, "the next reload shows its list")
    }
}
