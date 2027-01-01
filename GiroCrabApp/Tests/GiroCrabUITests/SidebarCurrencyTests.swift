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
    private static let sek = CurrencyAmount(currency: "SEK", cents: -120_00)
    private static let several = [usd, gbp, chf]
    /// One to four other currencies.
    private static let counts = [[usd], [usd, gbp], several, several + [sek]]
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
    /// A row with other currencies only is as high as one with a sum.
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
        func withSums(_ nodes: [CategoryNode]) -> [CategoryNode] {
            nodes.map { node in
                var category = node.category
                if category.totalCents == 0 { category.totalCents = -1_00 }
                return CategoryNode(category: category, children: node.children.map(withSums))
            }
        }
        let tree = model.categoryTree, treeWithSums = withSums(tree)
        let categories = all(tree), plain = model.tagSums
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
                    func heights(_ others: [CurrencyAmount], everySum: Bool = false) throws -> [CGFloat] {
                        model.categoryTree = everySum ? treeWithSums : tree
                        model.categoryOtherTotals = others.isEmpty ? [:] : Dictionary(uniqueKeysWithValues: categories.map { ($0.id, others) })
                        model.tagSums = Dictionary(uniqueKeysWithValues: model.tags.map { tag in
                            var total = plain[tag.id] ?? TagTotal(tagId: tag.id, bookingCount: 0, sumCents: 0, otherCurrencies: [])
                            total.netOtherCurrencies = others
                            if everySum, total.netCents == 0 { total.netCents = -1_00 }
                            return (tag.id, total)
                        })
                        host.layoutSubtreeIfNeeded()
                        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
                        let table = try XCTUnwrap(Self.table(in: host))
                        return (0..<table.numberOfRows).map { table.rect(ofRow: $0).height }
                    }
                    let sums = try heights([], everySum: true)
                    XCTAssertGreaterThan(sums.count, categories.count + model.tags.count)
                    for others in [Self.counts[0], Self.counts[3]] {
                        let with = try heights(others)
                        let moved = zip(sums, with).filter { $0 != $1 }
                        XCTAssertTrue(sums.count == with.count && moved.isEmpty,
                                      "\(density) \(size) \(Int(width)) pt, \(others.count): \(moved.count) rows, e.g. \(moved.first.map { "\($0.0) → \($0.1)" } ?? "")")
                    }
                }
            }
        }
    }

    private static func table(in view: NSView) -> NSTableView? {
        (view as? NSTableView) ?? view.subviews.lazy.compactMap { table(in: $0) }.first
    }

    // MARK: One row

    private lazy var model = demo()

    private func row(_ others: [CurrencyAmount], name: String = "Reisen", cents: Int64 = -1_234_56, width: CGFloat?,
                     density: SidebarDensity = .compact, scale: CGFloat = 1, stacked: Bool = false) throws -> some View {
        AppDefaults.store.set(density.rawValue, forKey: SidebarDensity.defaultsKey)
        var category = try XCTUnwrap(model.categoryTree.first).category
        (category.name, category.totalCents) = (name, cents)
        model.otherCurrenciesTask?.cancel() // it would replace the line below
        model.categoryOtherTotals = [category.id: others]
        let columns = SidebarValueColumns(sidebarWidth: stacked ? 1 : 2_000, valueWidth: 100, textScale: scale)
        return CategoryRow(category: category).environment(model).defaultAppStorage(AppDefaults.store)
            .environment(\.textScale, scale).environment(\.sidebarValueColumns, columns).frame(width: width)
    }

    /// Which form is drawn: the number of the step, longest first. Beside the name it ends at the sum, below the
    /// name it starts where the name starts.
    private func form(_ drawn: DrawnContent, _ steps: [String], _ sum: String, below name: String? = nil) throws -> Int {
        // the PDF puts small and large text on lines of their own, so places are compared, not the text of the row
        let form = try XCTUnwrap(steps.firstIndex { drawn.contains($0) }, "\(drawn.size.width) pt: \(drawn.text)")
        let others = try drawn.frame(of: steps[form]), total = try drawn.frame(of: sum)
        XCTAssertEqual(others.midY, total.midY, accuracy: 1)
        if let name {
            XCTAssertEqual(others.minX, try drawn.frame(of: name).minX, accuracy: 1)
            XCTAssertGreaterThanOrEqual(total.minX - others.maxX, 11.5)
        } else {
            XCTAssertLessThan(others.maxX, total.minX)
            XCTAssertLessThan(total.minX - others.maxX, 15, "only the dot is between them")
        }
        return form
    }

    private func amounts(_ others: [CurrencyAmount]) -> String {
        others.map { Money.format($0.cents, currency: $0.currency) }.joined(separator: " · ")
    }
    private func symbols(_ others: [CurrencyAmount]) -> String { others.map { Money.symbol($0.currency) }.joined(separator: " ") }
    private static let firstTwo = "\(Money.symbol("USD")) \(Money.symbol("GBP")) …"

    /// Beside the name: the other currencies give way first, then the name; the sum never moves.
    func testTheAmountsGiveWayBeforeTheName() throws {
        let sum = Money.format(-1_234_56)
        for others in Self.counts {
            let steps = others.count == 1 ? [amounts(others), symbols(others)] : others.count == 2 ? [symbols(others)] : [Self.firstTwo]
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
            let wide = try DrawnContent(row(others, width: 300))
            XCTAssertEqual(try form(wide, steps, sum), 0)
            XCTAssertTrue(wide.contains("Reisen") && wide.contains("·"), wide.text)
        }
    }

    /// Below the name: at the left, every amount while there is room, and the longest form that fits.
    func testBelowTheNameTheAmountsStandAtTheLeft() throws {
        let sum = Money.format(-1_234_56)
        for others in Self.counts {
            let steps = [amounts(others), symbols(others)] + (others.count < 3 ? [] : [Self.firstTwo])
            func drawn(_ others: [CurrencyAmount], _ width: CGFloat, cents: Int64 = -1_234_56) throws -> DrawnContent {
                try DrawnContent(row(others, cents: cents, width: width, density: .spacious, stacked: true))
            }
            var widths: [Int: CGFloat] = [:], seen: [Int] = []
            for width in stride(from: CGFloat(480), through: 150, by: -5) { // the narrowest sidebar leaves about 180
                let with = try drawn(others, width), plain = try drawn([], width)
                let step = try form(with, steps, sum, below: "Reisen")
                seen.append(step)
                widths[step] = try with.frame(of: steps[step]).width
                if step > 0, let longer = widths[step - 1] { // it was left out because it does not fit
                    XCTAssertGreaterThan(longer + 12, try with.frame(of: sum).minX - with.frame(of: "Reisen").minX - 1, "\(width)")
                }
                XCTAssertEqual(try with.frame(of: sum).maxX, try plain.frame(of: sum).maxX, accuracy: 0.5)
                XCTAssertEqual(with.size.height, plain.size.height, accuracy: 0.01)
                XCTAssertTrue(with.contains("Reisen"), with.text)
                // no sum: the same line at the same place, without the sum
                let only = try drawn(others, width, cents: 0)
                XCTAssertEqual(only.size.height, plain.size.height, accuracy: 0.01)
                let alone = try XCTUnwrap(steps.first { only.contains($0) }, only.text)
                XCTAssertEqual(try only.frame(of: alone).minX, try only.frame(of: "Reisen").minX, accuracy: 1)
                XCTAssertFalse(only.contains("€"), only.text)
            }
            XCTAssertEqual(seen.first, 0)
            XCTAssertEqual(seen, seen.sorted())
            if others.count == 3 { XCTAssertEqual(Set(seen).count, 3, "every form is used") }
        }
    }

    func testTheHeightIsTheSameWithEveryNumberOfCurrencies() throws {
        for density in SidebarDensity.allCases {
            for scale in AppTextSize.allCases.map(\.scale) {
                for width in [150, 190, 380].map({ $0 * scale }) {
                    for stacked in density == .compact ? [false] : [false, true] { // compact never stacks
                        for name in ["Reisen", Self.longName] {
                            func height(_ others: [CurrencyAmount], _ cents: Int64) throws -> CGFloat {
                                try DrawnContent(row(others, name: name, cents: cents, width: width, density: density, scale: scale, stacked: stacked)).size.height
                            }
                            let plain = try height([], -1_234_56)
                            for others in Self.counts {
                                XCTAssertEqual(try height(others, -1_234_56), plain, accuracy: 0.01, "\(density) ×\(scale) \(width) \(stacked) \(name) \(others.count)")
                                // beside the name a missing sum leaves the name more room, so it may need one line less
                                guard stacked || name != Self.longName else { continue }
                                XCTAssertEqual(try height(others, 0), plain, accuracy: 0.01, "no sum: \(density) ×\(scale) \(width) \(stacked) \(name) \(others.count)")
                            }
                        }
                    }
                }
            }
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

    /// Beside the name, without a sum in euros: the others end where the sum would.
    func testWithoutASumTheOtherCurrenciesStandAtTheRightEdge() throws {
        let sum = Money.format(-1_234_56)
        for (others, text) in [([Self.usd], amounts([Self.usd])), ([Self.usd, Self.gbp], symbols([Self.usd, Self.gbp])), (Self.several, Self.firstTwo)] {
            let only = try DrawnContent(row(others, cents: 0, width: 200)), none = try DrawnContent(row([], cents: 0, width: 200))
            let plain = try DrawnContent(row([], width: 200))
            XCTAssertTrue(only.contains(text), only.text)
            XCTAssertFalse(only.contains("·"), only.text)
            XCTAssertEqual(only.size.height, none.size.height, accuracy: 0.01)
            XCTAssertEqual(try only.frame(of: text).maxX, try plain.frame(of: sum).maxX, accuracy: 1)
        }
    }

    // MARK: Tooltip, VoiceOver, privacy

    /// Both parts carry the tooltip and VoiceOver reads whole amounts, also where only symbols are drawn.
    func testTooltipAndVoiceOverNameEveryAmount() throws {
        let amounts = amounts(Self.several)
        let sum = Money.format(-1_234_56)
        for (width, stacked) in [(CGFloat(300), false), (150, false), (300, true), (150, true)] {
            let (read, tooltips) = try described(row(Self.several, width: width, stacked: stacked))
            XCTAssertEqual(read.compactMap(\.label).filter { $0.contains("€") || $0.contains("Zusätzlich") }, ["\(sum), Zusätzlich: \(amounts)"], "\(width)")
            let help = "Zusätzlich: \(amounts)\nWeitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen."
            XCTAssertEqual(read.compactMap(\.help), [help])
            // regions of AppKit: `.help` is dead below the drop zones of a category row
            XCTAssertEqual(tooltips, [help, help], "on the sum and on the others")
        }
        let plain = try described(row([], width: 300))
        XCTAssertTrue(plain.read.compactMap(\.help).isEmpty && plain.tooltips.isEmpty)
        let only = try described(row([Self.usd], cents: 0, width: 300)).read.compactMap(\.label)
        XCTAssertTrue(only.contains("Zusätzlich: \(Money.format(-48_15, currency: "USD"))"), "\(only)")
    }

    func testPrivacyModeHidesTheAmountsAndTheTooltip() throws {
        let hidden = try row(Self.several, width: 300).environment(\.reportRedaction, [.amounts, .labels])
        XCTAssertTrue(try DrawnContent(row(Self.several, width: 300)).contains(Money.symbol("GBP")), "control")
        XCTAssertEqual(try DrawnContent(hidden).text, "")
        let (read, tooltips) = described(hidden)
        XCTAssertFalse(read.compactMap(\.label).contains { $0.contains("Zusätzlich") }, "\(read)")
        let help = read.compactMap(\.help) + tooltips
        XCTAssertEqual(tooltips.count, 2)
        XCTAssertFalse(help.contains { $0.contains(where: \.isNumber) }, "\(help)")
    }

    /// What VoiceOver reads and the tooltips of AppKit.
    private func described(_ view: some View) -> (read: [(label: String?, help: String?)], tooltips: [String]) {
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
        func tooltips(_ view: NSView) -> [String] { [view.toolTip].compactMap { $0 } + view.subviews.flatMap(tooltips) }
        return (read(host), tooltips(host))
    }
}
#endif
