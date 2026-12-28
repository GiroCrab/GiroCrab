import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// `swift test --parallel` runs the suites in several processes at once:
/// each needs its own demo and fresh vault file, or they lock each other
/// ("database is locked"). The app keeps one fixed file (`--keep-fresh-vault`).
final class TempVaultTests: XCTestCase {
    func testTestRunsGetOneFilePerProcess() {
        XCTAssertEqual(AppModel.tempVaultURL("GiroCrab-Demo", unitTests: true, pid: 4242).lastPathComponent,
                       "GiroCrab-Demo-4242.girocrab")
    }

    func testTheAppKeepsTheFixedName() {
        XCTAssertEqual(AppModel.tempVaultURL("GiroCrab-Fresh", unitTests: false, pid: 4242).lastPathComponent,
                       "GiroCrab-Fresh.girocrab")
    }

    func testThisTestRunUsesItsOwnFile() {
        let pid = ProcessInfo.processInfo.processIdentifier
        XCTAssertEqual(AppModel.tempVaultURL("GiroCrab-Demo").lastPathComponent, "GiroCrab-Demo-\(pid).girocrab")
    }

    /// The demo vaults of a run are copies of one seeded file: a test must not see another's changes.
    @MainActor
    func testDemoVaultsDoNotSeeEachOthersChanges() throws {
        func demoVault() throws -> Vault {
            try XCTUnwrap(AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:])).vault)
        }
        let first = try demoVault(), second = try demoVault()
        XCTAssertNotEqual(first.filePath(), second.filePath())
        let account = try XCTUnwrap(first.listAccounts().first)
        try first.renameAccount(accountId: account.id, name: "Nur im ersten Tresor")
        for other in [second, try demoVault()] {
            XCTAssertEqual(try other.listAccounts().first { $0.id == account.id }?.name, account.name)
        }
    }

    /// A model of an earlier test can outlive it while its tasks are pending (#3872).
    @MainActor
    func testFreshVaultOpensWhileAnotherModelStillHoldsOne() {
        let options = LaunchOptions(arguments: ["--fresh-vault"], environment: [:])
        let first = AppModel(options: options), second = AppModel(options: options)
        XCTAssertEqual(first.vaultState, .open)
        XCTAssertEqual(second.vaultState, .open)
        XCTAssertNotEqual(first.vaultFilePath, second.vaultFilePath)
    }
}
