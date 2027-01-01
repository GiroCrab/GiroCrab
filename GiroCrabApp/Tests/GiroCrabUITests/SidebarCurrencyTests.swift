#if os(macOS) // iPhone and iPad keep a second line
import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Other currencies beside the sums of categories and tags in the sidebar (#569).
@MainActor
final class SidebarCurrencyTests: XCTestCase {
    private static let usd = CurrencyAmount(currency: "USD", cents: -48_15)
    private static let gbp = CurrencyAmount(currency: "GBP", cents: -7_20)
    private static let chf = CurrencyAmount(currency: "CHF", cents: 9_00)
    private static let several = [usd, gbp, chf]
    private static let longName = "Versicherungen und Vorsorge für die ganze Familie"

    override func setUp() async throws { reset() }
    override func tearDown() async throws { reset() }
    private func reset() {
        for key in [SidebarDensity.defaultsKey, SidebarPart.tagsCollapsedKey] { AppDefaults.store.removeObject(forKey: key) }
    }

    private func demo() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        return model
    }

    // MARK: The real list

    /// The list must not move when other currencies arrive after the sums, or leave with another period.
    func testNoRowOfTheSidebarGrowsWithOtherCurrencies() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault), cash = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        for (name, cents) in [(Self.longName, Int64(-1_234_56)), ("Ohne Summe", 0)] {
            let id = try vault.createCategory(name: name, parentId: nil, sfSymbol: "shield", colorHex: "#336699")
            guard cents != 0 else { continue }
            _ = try vault.saveManualBooking(accountId: cash.id, bookingId: nil, setup: ManualBookingSetup(
                bookingDate: DateText.iso(Date()), amountCents: cents, counterparty: "Laden", purpose: "", categoryId: id, note: ""))
        }
        _ = try vault.createTag(name: Self.longName, colorHex: "")
        model.reloadTags()
        model.reloadAll()
        model.tagsCollapsed = false
        await model.loadTagSums()
        await model.otherCurrenciesTask?.value
        func all(_ nodes: [CategoryNode]) -> [CategoryNode] { nodes.flatMap { [$0] + all($0.children ?? []) } }
        let categories = all(model.categoryTree), plain = model.tagSums
        XCTAssertTrue(categories.contains { $0.category.name == Self.longName && $0.category.totalCents != 0 })
        XCTAssertTrue(categories.contains { $0.category.totalCents == 0 })
        model.expandedCategories = Set(categories.map(\.id))

        for density in SidebarDensity.allCases {
            AppDefaults.store.set(density.rawValue, forKey: SidebarDensity.defaultsKey)
            for size in AppTextSize.allCases {
                for width in [240, 280, 480].map({ $0 * size.scale }) { // narrowest, default, widest
                    let host = NSHostingView(rootView: SidebarView().environment(model).appTextSize(size)
                        .defaultAppStorage(AppDefaults.store))
                    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 3400),
                                          styleMask: [.titled], backing: .buffered, defer: false)
                    window.isReleasedWhenClosed = false
                    window.contentView = host
                    defer { window.close() }
                    func heights(_ others: [CurrencyAmount]) throws -> [CGFloat] {
                        model.categoryOtherTotals = others.isEmpty ? [:] : Dictionary(uniqueKeysWithValues: categories.map { ($0.id, others) })
                        model.tagSums = Dictionary(uniqueKeysWithValues: model.tags.map { tag in
                            var total = plain[tag.id] ?? TagTotal(tagId: tag.id, bookingCount: 0, sumCents: 0, otherCurrencies: [])
                            total.netOtherCurrencies = others
                            return (tag.id, total)
                        })
                        host.layoutSubtreeIfNeeded()
                        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
                        let table = try XCTUnwrap(Self.table(in: host))
                        return (0..<table.numberOfRows).map { table.rect(ofRow: $0).height }
                    }
                    let without = try heights([])
                    XCTAssertGreaterThan(without.count, categories.count + model.tags.count)
                    for others in [[Self.usd], Self.several] {
                        let with = try heights(others)
                        let grown = zip(without, with).filter { $0 != $1 }
                        XCTAssertTrue(without.count == with.count && grown.isEmpty,
                                      "\(density) \(size) \(Int(width)) pt, \(others.count): \(grown.count) rows, e.g. \(grown.first.map { "\($0.0) → \($0.1)" } ?? "")")
                    }
                }
            }
        }
    }

    private static func table(in view: NSView) -> NSTableView? {
        (view as? NSTableView) ?? view.subviews.lazy.compactMap { table(in: $0) }.first
    }

    // MARK: One row

    private func row(_ others: [CurrencyAmount], name: String = "Reisen", cents: Int64 = -1_234_56, width: CGFloat?,
                     density: SidebarDensity = .compact, scale: CGFloat = 1, stacked: Bool = false) throws -> some View {
        AppDefaults.store.set(density.rawValue, forKey: SidebarDensity.defaultsKey)
        let model = demo()
        var category = try XCTUnwrap(model.categoryTree.first).category
        (category.name, category.totalCents) = (name, cents)
        model.otherCurrenciesTask?.cancel() // it would replace the line below
        model.categoryOtherTotals = [category.id: others]
        let columns = SidebarValueColumns(sidebarWidth: stacked ? 1 : 2_000, valueWidth: 100, textScale: scale)
        return CategoryRow(category: category).environment(model).defaultAppStorage(AppDefaults.store)
            .environment(\.textScale, scale).environment(\.sidebarValueColumns, columns).frame(width: width)
    }

    /// Which form is drawn: the number of the step, longest first.
    private func form(_ drawn: DrawnContent, _ steps: [String], _ sum: String) throws -> Int {
        // the PDF puts small and large text on lines of their own, so places are compared, not the text of the row
        let form = try XCTUnwrap(steps.firstIndex { drawn.contains($0) }, "\(drawn.size.width) pt: \(drawn.text)")
        XCTAssertLessThan(try drawn.frame(of: steps[form]).maxX, try drawn.frame(of: sum).minX)
        XCTAssertEqual(try drawn.frame(of: steps[form]).midY, try drawn.frame(of: sum).midY, accuracy: 1)
        return form
    }

    /// The amounts in other currencies give way first, then the name; the sum never moves.
    func testTheAmountsGiveWayBeforeTheName() throws {
        let sum = Money.format(-1_234_56)
        let forms: [(others: [CurrencyAmount], steps: [String])] = [
            ([Self.usd], [Money.format(-48_15, currency: "USD"), Money.symbol("USD")]),
            (Self.several, ["\(Money.symbol("USD")) \(Money.symbol("GBP")) \(Money.symbol("CHF"))", "+3"]),
        ]
        for (others, steps) in forms {
            var last = 0
            for width in stride(from: CGFloat(300), through: 130, by: -5) {
                let drawn = try DrawnContent(row(others, width: width)), plain = try DrawnContent(row([], width: width))
                let step = try form(drawn, steps, sum)
                XCTAssertGreaterThanOrEqual(step, last, "\(width)")
                last = step
                XCTAssertEqual(try drawn.frame(of: sum).maxX, try plain.frame(of: sum).maxX, accuracy: 0.5)
                XCTAssertEqual(drawn.size.height, plain.size.height, accuracy: 0.01)
                if step < steps.count - 1 { XCTAssertTrue(drawn.contains("Reisen"), "\(width): name cut off although a shorter form was left") }
            }
            XCTAssertEqual(last, steps.count - 1)
            XCTAssertEqual(try form(DrawnContent(row(others, width: 300)), steps, sum), 0)
        }
    }

    /// Spacious rows may use two lines for the name. Only a name that needs them without other currencies gets them.
    func testAnotherCurrencyDoesNotWrapTheName() throws {
        for scale in AppTextSize.allCases.map(\.scale) {
            for name in ["Lebensmittel", Self.longName] {
                for width in stride(from: 150 * scale, through: 330 * scale, by: 10 * scale) {
                    for others in [[Self.usd], Self.several] {
                        func drawn(_ others: [CurrencyAmount]) throws -> DrawnContent {
                            try DrawnContent(row(others, name: name, width: width, density: .spacious, scale: scale))
                        }
                        let with = try drawn(others), plain = try drawn([])
                        XCTAssertEqual(with.size.height, plain.size.height, accuracy: 0.01, "\(name) \(width) ×\(scale)")
                        XCTAssertTrue(with.contains("·") && with.contains(Money.format(-1_234_56)), "\(width) ×\(scale): \(with.text)")
                    }
                }
            }
        }
    }

    /// Below the name there is room, and a category without a sum in euros names the others in the line of its name.
    func testStackedRowsAndRowsWithoutASum() throws {
        let dollars = Money.format(-48_15, currency: "USD"), sum = Money.format(-1_234_56)
        let stacked = try DrawnContent(row([Self.usd], name: Self.longName, width: 200, density: .spacious, stacked: true))
        let plain = try DrawnContent(row([], name: Self.longName, width: 200, density: .spacious, stacked: true))
        XCTAssertEqual(try form(stacked, [dollars], sum), 0)
        XCTAssertEqual(stacked.size.height, plain.size.height, accuracy: 0.01)
        for isStacked in [false, true] {
            let only = try DrawnContent(row([Self.usd], cents: 0, width: 200, density: .spacious, stacked: isStacked))
            let none = try DrawnContent(row([], cents: 0, width: 200, density: .spacious, stacked: isStacked))
            XCTAssertTrue(only.contains(dollars), only.text)
            XCTAssertFalse(only.contains("·"), only.text)
            XCTAssertEqual(only.size.height, none.size.height, accuracy: 0.01)
            XCTAssertEqual(try only.frame(of: dollars).maxX, try stacked.frame(of: sum).maxX, accuracy: 1)
        }
    }

    // MARK: Tooltip, VoiceOver, privacy

    /// Both parts carry the tooltip and VoiceOver reads whole amounts, also where only symbols are drawn.
    func testTooltipAndVoiceOverNameEveryAmount() throws {
        let amounts = Self.several.map { Money.format($0.cents, currency: $0.currency) }.joined(separator: " · ")
        let sum = Money.format(-1_234_56)
        for width: CGFloat in [300, 150] {
            let read = try spoken(row(Self.several, width: width))
            XCTAssertEqual(read.compactMap(\.label).filter { $0.contains("€") || $0.contains("Zusätzlich") }, ["\(sum), Zusätzlich: \(amounts)"], "\(width)")
            let help = read.compactMap(\.help)
            XCTAssertEqual(Set(help), ["Zusätzlich: \(amounts)\nWeitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen."])
        }
        XCTAssertTrue(try spoken(row([], width: 300)).compactMap(\.help).isEmpty)
        let only = try spoken(row([Self.usd], cents: 0, width: 300)).compactMap(\.label)
        XCTAssertTrue(only.contains("Zusätzlich: \(Money.format(-48_15, currency: "USD"))"), "\(only)")
    }

    func testPrivacyModeHidesTheAmountsAndTheTooltip() throws {
        let hidden = try row(Self.several, width: 300).environment(\.reportRedaction, [.amounts, .labels])
        XCTAssertTrue(try DrawnContent(row(Self.several, width: 300)).contains(Money.symbol("GBP")), "control")
        XCTAssertEqual(try DrawnContent(hidden).text, "")
        let read = spoken(hidden)
        XCTAssertFalse(read.compactMap(\.label).contains { $0.contains("Zusätzlich") }, "\(read)")
        XCTAssertFalse(read.compactMap(\.help).contains { $0.contains(where: \.isNumber) }, "\(read)")
    }

    private func spoken(_ view: some View) -> [(label: String?, help: String?)] {
        // what assistive programs set in the running app; without it SwiftUI builds no tree
        func assistive(_ on: NSNumber) {
            NSApplication.shared.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: on, with: "AXEnhancedUserInterface")
        }
        assistive(true)
        defer { assistive(false) }
        let host = NSHostingView(rootView: view)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 60), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        func read(_ element: NSObject) -> [(label: String?, help: String?)] {
            func text(_ key: String) -> String? { (element.value(forKey: key) as? String).flatMap { $0.isEmpty ? nil : $0 } }
            return [(text("accessibilityLabel") ?? text("accessibilityValue"), text("accessibilityHelp"))]
                + (element.value(forKey: "accessibilityChildren") as? [NSObject] ?? []).flatMap(read)
        }
        return read(host)
    }
}
#endif
