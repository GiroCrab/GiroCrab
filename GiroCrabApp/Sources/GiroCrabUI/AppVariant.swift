import Foundation

/// A second, separately installed copy of the app for trying a newer build next to the
/// normal one (bundle id ending in `.test`, e.g. „GiroCrab Test“). It keeps its own
/// vault folder and its own keychain items, so it can never open, change or re-key the
/// normal app's vault. Data comes over via „Tresor sichern …“ / „Tresor wiederherstellen …“.
/// Release bundle ids, paths and keychain items stay exactly as they were.
enum AppVariant {
    static let isTest: Bool = isTest(bundleID: Bundle.main.bundleIdentifier)

    /// The folder under Application Support.
    static var folderName: String { folderName(isTest: isTest) }

    /// A keychain service name, separate for the test copy.
    static func keychainService(_ name: String) -> String { keychainService(name, isTest: isTest) }

    static func isTest(bundleID: String?) -> Bool { bundleID?.hasSuffix(".test") == true }

    static func folderName(isTest: Bool) -> String { isTest ? "GiroCrab Test" : "GiroCrab" }

    static func keychainService(_ name: String, isTest: Bool) -> String { isTest ? name + ".test" : name }
}
