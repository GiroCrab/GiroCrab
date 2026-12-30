import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class KeychainBypassTests: XCTestCase {
    private let names = ["GIROCRAB_NO_KEYCHAIN", "GIROCRAB_DEMO_SEED"]

    override func setUp() {
        super.setUp()
        for n in names { unsetenv(n) }
        AppDefaults.store.removeObject(forKey: VaultKeyManager.requireBiometricsDefaultsKey)
    }

    override func tearDown() {
        for n in names { unsetenv(n) }
        AppDefaults.store.removeObject(forKey: VaultKeyManager.requireBiometricsDefaultsKey)
        super.tearDown()
    }

    func testBypassOffByDefault() {
        XCTAssertFalse(VaultKeyManager.keychainBypassed)
        XCTAssertEqual(AppModel.vaultURL.lastPathComponent, "tresor.girocrab")
    }

    func testBypassViaEnvironmentUsesSeparateVaultFile() {
        setenv("GIROCRAB_NO_KEYCHAIN", "1", 1)
        XCTAssertTrue(VaultKeyManager.keychainBypassed)
        XCTAssertEqual(AppModel.vaultURL.lastPathComponent, "tresor-dev.girocrab")
        unsetenv("GIROCRAB_NO_KEYCHAIN")
        setenv("GIROCRAB_DEMO_SEED", "true", 1)
        XCTAssertTrue(VaultKeyManager.keychainBypassed)
        setenv("GIROCRAB_DEMO_SEED", "0", 1)
        XCTAssertFalse(VaultKeyManager.keychainBypassed)
    }

    func testBypassStillPromptsBiometricsExceptDemoSeedOrOptOut() {
        setenv("GIROCRAB_NO_KEYCHAIN", "1", 1)
        #if os(macOS)
        XCTAssertTrue(VaultKeyManager.biometricsPromptInBypass)
        AppDefaults.store.set(false, forKey: VaultKeyManager.requireBiometricsDefaultsKey)
        XCTAssertFalse(VaultKeyManager.biometricsPromptInBypass)
        AppDefaults.store.set(true, forKey: VaultKeyManager.requireBiometricsDefaultsKey)
        #endif
        setenv("GIROCRAB_DEMO_SEED", "1", 1)
        XCTAssertFalse(VaultKeyManager.biometricsPromptInBypass)
    }

    // Release builds ignore `GIROCRAB_NO_KEYCHAIN`: `sync` would reach the real iCloud
    // folder and remove the old `tresor.key` there, `setRequireBiometrics` would
    // switch off the Touch ID prompt in the real keychain.
    #if DEBUG
    /// The automatic unlock waits for Touch ID only where `unlock()` asks for it (#3729).
    func testUnlockAsksForBiometryUnlessTheBypassSkipsIt() {
        XCTAssertTrue(VaultKeyManager.unlockAsksForBiometry)
        #if os(macOS)
        // without the bypass this preference has no effect
        AppDefaults.store.set(false, forKey: VaultKeyManager.requireBiometricsDefaultsKey)
        XCTAssertTrue(VaultKeyManager.unlockAsksForBiometry)
        setenv("GIROCRAB_NO_KEYCHAIN", "1", 1)
        XCTAssertFalse(VaultKeyManager.unlockAsksForBiometry)
        AppDefaults.store.set(true, forKey: VaultKeyManager.requireBiometricsDefaultsKey)
        XCTAssertTrue(VaultKeyManager.unlockAsksForBiometry)
        #endif
        setenv("GIROCRAB_DEMO_SEED", "1", 1)
        XCTAssertFalse(VaultKeyManager.unlockAsksForBiometry)
    }

    func testBypassNeverSyncsToICloud() async throws {
        setenv("GIROCRAB_NO_KEYCHAIN", "1", 1)
        let path = NSTemporaryDirectory() + "bypass-\(UUID().uuidString).girocrab"
        defer { try? FileManager.default.removeItem(atPath: path) }
        let vault = try Vault.open(path: path, key: Data(repeating: 0x42, count: 32))
        let cloud = CloudSyncManager.shared
        let before = cloud.lastSync
        await cloud.sync(vault: vault)
        XCTAssertEqual(cloud.lastSync, before)
        XCTAssertNil(cloud.lastError)
    }

    func testBypassSetRequireBiometricsOnlyChangesPreference() async throws {
        setenv("GIROCRAB_NO_KEYCHAIN", "1", 1)
        try await VaultKeyManager.shared.setRequireBiometrics(false)
        XCTAssertEqual(AppDefaults.store.object(forKey: VaultKeyManager.requireBiometricsDefaultsKey) as? Bool, false)
    }
    #endif

    func testBypassUnlockReturnsThrowAwayKeyWithoutKeychain() async throws {
        // Demo seed: no Touch ID prompt, so this is testable headless.
        setenv("GIROCRAB_DEMO_SEED", "1", 1)
        let key = try await VaultKeyManager.shared.unlock()
        XCTAssertEqual(key, Data(repeating: 0x42, count: 32))
        XCTAssertFalse(VaultKeyManager.shared.lastUnlockCreatedKey)
    }

    #if os(macOS)
    func testRequireBiometricsFollowsThePreferenceOnlyInBypass() {
        // with a stored key the choice comes from the keychain, read on unlock
        XCTAssertTrue(VaultKeyManager.shared.requireBiometrics)
        AppDefaults.store.set(false, forKey: VaultKeyManager.requireBiometricsDefaultsKey)
        XCTAssertTrue(VaultKeyManager.shared.requireBiometrics)
        setenv("GIROCRAB_NO_KEYCHAIN", "1", 1)
        XCTAssertFalse(VaultKeyManager.shared.requireBiometrics)
        AppDefaults.store.set(true, forKey: VaultKeyManager.requireBiometricsDefaultsKey)
        XCTAssertTrue(VaultKeyManager.shared.requireBiometrics)
    }

    func testBiometricsChoiceBelongsToTheKey() {
        let key = Data(repeating: 7, count: 32)
        let stored = VaultKeyManager.biometricsOffValue(for: key)
        XCTAssertTrue(VaultKeyManager.isBiometricsOff(stored: stored, key: key))
        XCTAssertFalse(VaultKeyManager.isBiometricsOff(stored: stored, key: Data(repeating: 8, count: 32)))
        XCTAssertFalse(VaultKeyManager.isBiometricsOff(stored: Data([0]), key: key))
        XCTAssertFalse(VaultKeyManager.isBiometricsOff(stored: Data(), key: key))
        XCTAssertFalse(VaultKeyManager.isBiometricsOff(stored: nil, key: key))
    }
    #else
    func testRequireBiometricsIsAlwaysTrueOnIOS() {
        AppDefaults.store.set(false, forKey: VaultKeyManager.requireBiometricsDefaultsKey)
        XCTAssertTrue(VaultKeyManager.shared.requireBiometrics)
    }
    #endif
}
