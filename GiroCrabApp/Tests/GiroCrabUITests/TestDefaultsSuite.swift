import XCTest

extension XCTestCase {
    /// A unique `UserDefaults` suite name whose file lives in its own temp
    /// folder, removed after the test. A plain name leaves a `.plist` in
    /// `~/Library/Preferences` for good: `removePersistentDomain` only empties
    /// it, and a deleted file is written back by the system.
    func testDefaultsSuite(_ label: String) -> String {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("gc-defaults-\(UUID().uuidString)", isDirectory: true)
        XCTAssertNoThrow(try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true))
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        return dir.appendingPathComponent(label).path
    }
}
