#if os(macOS)
import GiroCrabCore
import XCTest

@testable import GiroCrabUI

final class MoneyMoneyImportProgressTests: XCTestCase {
    /// The checksum search reports the last PDF right after the one before: the view still gets it (#3278).
    @MainActor
    func testLastCountOfChecksumSearchPassesThrottle() async {
        let state = ImportProgressState()
        let relay = ImportProgressRelay(state: state)
        for done in 0...3 {
            _ = relay.progress(progress: MoneyMoneyDbImportProgress(
                fraction: 0, accountIndex: 0, accountCount: 0, accountName: "",
                bookingsDone: 0, bookingsTotal: 0, documentsDone: UInt32(done), documentsTotal: 3))
        }
        for _ in 0..<1000 where state.value.documentsDone != 3 { await Task.yield() }
        XCTAssertEqual(state.value.documentsDone, 3)
    }
}
#endif
