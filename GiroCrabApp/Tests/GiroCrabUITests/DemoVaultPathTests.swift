import XCTest
@testable import GiroCrabUI

/// GIROCRAB_DEMO_VAULT (#2148): a prepared demo vault only when set and present, never a new empty file.
final class DemoVaultPathTests: XCTestCase {
    @MainActor
    func testPreparedDemoVaultOnlyWhenSetAndPresent() throws {
        let file = FileManager.default.temporaryDirectory
            .appendingPathComponent("girocrab-demo-vorbereitet-\(UUID().uuidString).girocrab")
        try Data("x".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }

        XCTAssertNil(try AppModel.preparedDemoVaultPath([:]))
        XCTAssertNil(try AppModel.preparedDemoVaultPath(["GIROCRAB_DEMO_VAULT": ""]))
        XCTAssertEqual(try AppModel.preparedDemoVaultPath(["GIROCRAB_DEMO_VAULT": file.path]), file.path)

        let typo = file.path + "x"
        XCTAssertThrowsError(try AppModel.preparedDemoVaultPath(["GIROCRAB_DEMO_VAULT": typo]))
        XCTAssertFalse(FileManager.default.fileExists(atPath: typo), "a typo never leaves a new vault file behind")

        let folder = FileManager.default.temporaryDirectory.path
        XCTAssertThrowsError(try AppModel.preparedDemoVaultPath(["GIROCRAB_DEMO_VAULT": folder]), "a folder is no vault")
    }
}
