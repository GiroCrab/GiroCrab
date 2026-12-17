// test: serial-defaults
import XCTest
@testable import GiroCrabUI
import GiroCrabCore

/// The switch under Einstellungen › Allgemein › Logos for the accounts in the sidebar (`docs/LOGOS_UI.md`):
/// it needs a provider and defaults to on.
@MainActor
final class LogoSwitchTests: XCTestCase {
    private func entry(_ key: String, _ value: String) -> SettingEntry {
        SettingEntry(key: key, label: key, help: "", group: "Händler-Logos", groupTitle: "", value: value,
                     isSecret: false, hasValue: true)
    }

    private func model(provider: String = "google") -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.logoProvider = provider
        return model
    }

    func testSidebarBankLogosDefaultToOnOnceAProviderIsSet() {
        let model = model()
        XCTAssertTrue(model.accountLogos)
        model.settings = [entry("logos.accounts", "0")]
        XCTAssertFalse(model.accountLogos, "switched off by the user")
        model.settings = [entry("logos.accounts", "1")]
        XCTAssertTrue(model.accountLogos)
    }

    func testAnAccountRowShowsNoLogoWhereTheBankHeaderHasIt() throws {
        let model = model()
        model.accountView = .byBank
        let account = try XCTUnwrap(model.allAccounts.first { $0.logoDomain != nil }, "a demo bank with a known website")
        let domain = try XCTUnwrap(account.logoDomain)
        XCTAssertNil(model.sidebarLogoDomain(account), "the group header carries the logo")
        model.accountView = .byGroup
        XCTAssertEqual(model.sidebarLogoDomain(account), domain)
        model.settings = [entry("logos.accounts", "0")]
        model.accountView = .byGroup
        XCTAssertNil(model.sidebarLogoDomain(account), "switch off: the symbol")
    }

    func testASymbolTheUserPickedStaysInPlaceOfTheLogo() throws {
        let model = model()
        model.accountView = .byGroup
        let account = try XCTUnwrap(model.allAccounts.first { $0.logoDomain != nil }, "a demo bank with a known website")
        model.setAccountSymbol(account.id, symbol: "car")
        XCTAssertNil(model.sidebarLogoDomain(try XCTUnwrap(model.account(for: account.id))), "the user's symbol")
        model.resetAccountSymbol(account.id)
        XCTAssertEqual(model.sidebarLogoDomain(try XCTUnwrap(model.account(for: account.id))), account.logoDomain,
                       "back to the standard symbol, so back to the logo")
    }

    func testWithoutAProviderTheSwitchShowsNoLogo() {
        let model = model(provider: "off")
        model.settings = [entry("logos.accounts", "1")]
        XCTAssertFalse(model.accountLogos)
    }

    func testTheSidebarSwitchIsIndependentOfTheDepotSwitch() {
        let model = model()
        model.settings = [entry("logos.positions", "0")]
        XCTAssertFalse(model.positionLogos)
        XCTAssertTrue(model.accountLogos)
    }
}
