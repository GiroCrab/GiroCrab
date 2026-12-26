import XCTest
@testable import GiroCrabUI

@MainActor
final class VaultBackupFlowTests: XCTestCase {
    func testStartsWithoutOpenSheetOrDialog() {
        let flow = VaultBackupFlow()
        XCTAssertNil(flow.step)
        XCTAssertNil(flow.document)
        XCTAssertFalse(flow.exporting)
        XCTAssertFalse(flow.importing)
    }

    func testStepIdsDistinguishBackupAndRestoreFiles() {
        let a = URL(fileURLWithPath: "/tmp/a.girocrab-backup")
        let b = URL(fileURLWithPath: "/tmp/b.girocrab-backup")
        XCTAssertNotEqual(VaultBackupStep.backup.id, VaultBackupStep.restore(a).id)
        XCTAssertNotEqual(VaultBackupStep.restore(a).id, VaultBackupStep.restore(b).id)
    }

    /// The save panel adds the extension of a type the app does not declare a second time
    /// („….girocrab-backup.girocrab-backup“), so both app bundles declare the exported type.
    func testAppBundlesDeclareTheBackupType() throws {
        XCTAssertFalse(VaultBackup.contentType.isDynamic, VaultBackup.contentType.identifier)
        let repo = URL(fileURLWithPath: #filePath).appendingPathComponent("../../../..").standardizedFileURL
        let script = try String(contentsOf: repo.appendingPathComponent("package-macos-app.sh"), encoding: .utf8)
        let start = try XCTUnwrap(script.range(of: "<key>UTExportedTypeDeclarations</key>"))
        let end = try XCTUnwrap(script.range(of: "\n    </array>", range: start.upperBound..<script.endIndex))
        let packaged = "<plist><dict>\(script[start.lowerBound..<end.upperBound])</dict></plist>"
        for plist in [try Data(contentsOf: repo.appendingPathComponent("GiroCrabApp/Xcode/LaunchInfo.plist")), Data(packaged.utf8)] {
            let info = try XCTUnwrap(PropertyListSerialization.propertyList(from: plist, format: nil) as? [String: Any])
            let types = try XCTUnwrap(info["UTExportedTypeDeclarations"] as? [[String: Any]])
            let backup = try XCTUnwrap(types.first { $0["UTTypeIdentifier"] as? String == VaultBackup.contentType.identifier })
            let tags = try XCTUnwrap(backup["UTTypeTagSpecification"] as? [String: [String]])
            XCTAssertEqual(tags["public.filename-extension"], [URL(fileURLWithPath: VaultBackup.fileName()).pathExtension])
        }
    }
}
