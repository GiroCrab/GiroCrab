import Security
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class KeychainBypassTests: XCTestCase {
    private let names = ["GIROCRAB_NO_KEYCHAIN", "GIROCRAB_DEMO_SEED"]

    override func setUp() {
        super.setUp()
        for n in names { unsetenv(n) }
        _ = CloudSyncManager.shared // as in a normal start, for the tests after these
        AppDefaults.store.removeObject(forKey: VaultKeyManager.requireBiometricsDefaultsKey)
    }

    override func tearDown() {
        AppDefaults.store.removeObject(forKey: "girocrab.hasRealData")
        VaultKeyManager.launchOptions = .current
        VaultKeyManager.allowsDeveloperVault = true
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

    /// The launch arguments count like the environment: `--demo-seed` alone used to work on the
    /// user's own vault, and „App zurücksetzen“ deleted it.
    func testLaunchArgumentsAloneKeepAwayFromTheUsersData() {
        for argument in ["--demo-seed", "--fresh-vault", "--keep-fresh-vault", "--demo-sync"] {
            VaultKeyManager.launchOptions = LaunchOptions(arguments: [argument], environment: [:])
            XCTAssertTrue(VaultKeyManager.keychainBypassed, argument)
            XCTAssertFalse(VaultKeyManager.unlockAsksForBiometry, argument)
            let names = VaultResources.current().filePaths.map(\.lastPathComponent)
            XCTAssertTrue(names[0].hasPrefix(argument.hasSuffix("fresh-vault") ? "GiroCrab-Fresh" : "tresor-dev"), argument)
            XCTAssertFalse(names.contains("tresor.key"), argument)
        }
        VaultKeyManager.launchOptions = LaunchOptions(arguments: ["--view", "alle"], environment: [:])
        XCTAssertFalse(VaultKeyManager.keychainBypassed)
        XCTAssertTrue(Set(VaultResources.current().filePaths.map(\.lastPathComponent)).isSuperset(of: ["tresor.girocrab", "tresor.key"]))
    }

    /// The key is public, and the vault would be missing at the next normal start.
    func testAReleaseBuildRefusesOwnAccountsInADemoRun() {
        VaultKeyManager.allowsDeveloperVault = false
        XCTAssertNil(AppModel.ownVaultRefusal, "a normal start is never refused")
        for argument in ["--demo-seed", "--fresh-vault"] {
            let model = start(argument), refusal = AppModel.ownVaultRefusal, logins = model.connections.count
            XCTAssertNotNil(refusal)
            XCTAssertTrue(model.demoActive, "never on to the user's own vault")
            XCTAssertEqual(model.toast, argument == "--fresh-vault" ? refusal : nil)
            model.requestOwnVaultUnlock = { XCTFail("unlocks") }
            model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(), fetcher: nil, bundled: nil, distribution: .developerID, bundleVersion: "1")
            var keyfileAdded: Bool?
            let ways: [(String, () -> Void)] = [
                ("import", { model.openMoneyMoneyImport() }), ("own vault", { model.showOwnVault() }),
                ("bank", { model.addFinTsConnection(name: "Bank", blz: "10000000", url: "https://bank.invalid", login: "kunde") }),
                ("keyfile", { model.addRah10Connection(bytes: Data(), password: "", name: "", bankKeys: [], expected: []) { keyfileAdded = $0 } }),
            ]
            for (name, add) in ways {
                model.toast = nil
                let refusals = model.ownVaultRefusals
                add()
                add()
                XCTAssertEqual(model.ownVaultRefusals, refusals + 2, "\(name): the accounts sheet closes each time")
                XCTAssertEqual(model.toast, refusal, name)
                XCTAssertTrue(model.toastIsNotice, "no success checkmark")
            }
            XCTAssertEqual(keyfileAdded, false, "the form must not wait")
            XCTAssertFalse(model.showMoneyMoneyImport)
            model.adoptSyncKey(String(repeating: "ab", count: 32))
            XCTAssertEqual(model.keyAdoption, .failed(refusal ?? ""))
            model.unlock()
            XCTAssertEqual(model.vaultState, .open, "back in the demo")
            XCTAssertFalse(model.hasOwnVault)
            XCTAssertEqual(model.connections.count, logins)
        }
    }

    /// Development builds: locking and unlocking leads back to the same vault.
    func testAFreshVaultOpensAgainAfterLocking() async throws {
        AppDefaults.store.set(false, forKey: "girocrab.hasRealData") // the answer for the user's own vault
        let model = start("--keep-fresh-vault")
        let file = AppModel.tempVaultURL("GiroCrab-Fresh")
        defer { for suffix in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: file.path + suffix) } }
        guard AppModel.vaultURL == file else { return XCTFail("unlocks another file") }
        _ = try XCTUnwrap(model.vault).createOfflineAccount(name: "Test", kind: .cash, currency: "EUR", openingCents: 0)
        model.lock()
        model.toast = nil
        model.unlock()
        for _ in 0..<200 where model.toast == nil { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertTrue(model.toastIsNotice, "its key is public")
        // back from the demo to the vault that is still open
        for addsAccount in [false, true] {
            model.showDemo()
            model.toast = nil
            if addsAccount { model.runInOwnVault { model.toast = "hinzugefügt" } } else { model.showOwnVault() }
            XCTAssertFalse(model.demoActive)
            XCTAssertTrue(model.toast != nil && model.toastIsNotice, "said again")
        }
        XCTAssertEqual(model.allAccounts.map(\.name), ["Test"])
        XCTAssertEqual(AppDefaults.store.object(forKey: "girocrab.hasRealData") as? Bool, false)
        model.lock()
    }

    /// Passwords, browser data, the document folder and the stored sync switch belong to the installed app.
    func testADemoRunKeepsAwayFromPasswordsAndSyncSettings() async throws {
        let key = "girocrab.sync.enabled", saved = AppDefaults.store.object(forKey: key)
        defer { AppDefaults.store.set(saved, forKey: key) }
        AppDefaults.store.set(true, forKey: key)
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString), model = start("--demo-seed")
        model.setDocumentMirror(folder)
        XCTAssertNil(model.documentMirrorPath)
        XCTAssertNil(AppDefaults.store.object(forKey: "documents.mirrorDir"))
        // refused before the system sees the (incomplete) query
        XCTAssertEqual(AdvanziaKeychainClient.system.add([:]), errSecNotAvailable)
        XCTAssertFalse(AdvanziaAddState().storePassword)
        XCTAssertFalse(AdvanziaLocalSession.dataStore(profile: UUID().uuidString).isPersistent)
        let store = await model.portalDataStore(try XCTUnwrap(model.connections.first))
        XCTAssertFalse(store.isPersistent)
        let cloud = CloudSyncManager()
        XCTAssertFalse(cloud.isEnabled)
        try cloud.setFolder(FileManager.default.temporaryDirectory, chosen: true)
        cloud.isEnabled = false
        XCTAssertEqual(AppDefaults.store.object(forKey: key) as? Bool, true)
        XCTAssertNil(AppDefaults.store.object(forKey: "girocrab.sync.bookmark"))
    }

    private func start(_ argument: String) -> AppModel {
        VaultKeyManager.launchOptions = LaunchOptions(arguments: [argument], environment: [:])
        return AppModel(options: VaultKeyManager.launchOptions)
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
