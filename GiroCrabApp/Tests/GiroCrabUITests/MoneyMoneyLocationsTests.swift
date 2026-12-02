import XCTest
@testable import GiroCrabUI

#if os(macOS)
/// The MoneyMoney import panel opens in MoneyMoney's data folder, else in the home folder (#779).
final class MoneyMoneyLocationsTests: XCTestCase {
    private func makeHome(_ folders: [String]) throws -> URL {
        let home = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        for f in folders {
            try FileManager.default.createDirectory(at: home.appendingPathComponent(f), withIntermediateDirectories: true)
        }
        addTeardownBlock { try? FileManager.default.removeItem(at: home) }
        return home
    }

    func testUsesMoneyMoneyFolderWhenPresent() throws {
        let home = try makeHome([MoneyMoneyLocations.relativeDataFolder])
        XCTAssertTrue(MoneyMoneyLocations.importDirectory(home: home).path
            .hasSuffix("com.moneymoney-app.retail/Data/Library/Application Support/MoneyMoney"))
    }

    func testFallsBackToHomeWhenMissing() throws {
        let home = try makeHome(["Library/Application Support"])
        XCTAssertEqual(MoneyMoneyLocations.importDirectory(home: home), home)
    }

    func testIgnoresFileAtThatPath() throws {
        let home = try makeHome([(MoneyMoneyLocations.relativeDataFolder as NSString).deletingLastPathComponent])
        FileManager.default.createFile(
            atPath: home.appendingPathComponent(MoneyMoneyLocations.relativeDataFolder).path, contents: Data())
        XCTAssertEqual(MoneyMoneyLocations.importDirectory(home: home), home)
    }

    func testAutoStatementsDirectoryFindsSiblingStatementsFolder() throws {
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("mm-loc-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tmp) }
        let dbDir = tmp.appendingPathComponent("Database", isDirectory: true)
        let stDir = tmp.appendingPathComponent("Statements", isDirectory: true)
        try FileManager.default.createDirectory(at: dbDir, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: stDir, withIntermediateDirectories: true)
        let dbFile = dbDir.appendingPathComponent("MoneyMoney.sqlite")
        FileManager.default.createFile(atPath: dbFile.path, contents: Data())

        let found = MoneyMoneyLocations.autoStatementsDirectory(near: dbFile, home: tmp)
        XCTAssertEqual(found?.standardizedFileURL, stDir.standardizedFileURL)
    }
}

/// The search for missing statement PDFs matches Spotlight's paths by file name (#2260).
final class MoneyMoneyStatementSearchTests: XCTestCase {
    func testMatchesIgnoringCaseAndUnicodeFormButNotTheTrash() {
        let wanted = Set(["Vertragsübersicht.pdf", "Dokument.pdf"].map(MoneyMoneyStatementSearch.key))
        let paths = [
            "/Users/x/Downloads/Vertragsu\u{308}bersicht.pdf", // decomposed ü
            "/Users/x/Library/CloudStorage/Box/Bank/DOKUMENT.pdf",
            "/Users/x/Documents/Bank/Dokument.pdf",
            "/Users/x/.Trash/Dokument.pdf",
            "/Users/x/Documents/Anderes.pdf",
        ]
        XCTAssertEqual(MoneyMoneyStatementSearch.matches(paths, wanted: wanted), Array(paths.prefix(3)))
    }

    @MainActor
    func testNothingMissingStartsNoQuery() async {
        var reports = 0
        let found = await MoneyMoneyStatementSearch.run(missing: []) { _ in reports += 1 }
        XCTAssertEqual(found, [])
        XCTAssertEqual(reports, 0)
    }
}
#endif
