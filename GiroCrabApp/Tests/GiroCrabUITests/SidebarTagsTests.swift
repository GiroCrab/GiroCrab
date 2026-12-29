import Observation
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Tags as entries of the sidebar (docs/SEITENLEISTE_TAGS_UI.md).
@MainActor
final class SidebarTagsTests: XCTestCase {
    override func setUp() async throws { AppDefaults.store.removeObject(forKey: SidebarPart.tagsCollapsedKey) }
    override func tearDown() async throws { AppDefaults.store.removeObject(forKey: SidebarPart.tagsCollapsedKey) }

    private func demo() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        return model
    }

    private func tag(_ name: String, _ model: AppModel) throws -> Int64 {
        try XCTUnwrap(model.tags.first { $0.name == name }?.id, "no tag \(name)")
    }

    /// Nobody pays for sums they do not see: folded or hidden, the section reads nothing.
    func testTheSectionStartsFoldedAndReadsNoSums() async throws {
        let model = demo()
        XCTAssertTrue(model.tagsCollapsed)
        XCTAssertNil(model.tagSumsRequest)
        model.tagsCollapsed = false
        XCTAssertNotNil(model.tagSumsRequest)
        XCTAssertFalse(demo().tagsCollapsed, "remembered")
        model.setShownInSidebar(.tags, false)
        defer { model.setShownInSidebar(.tags, true) }
        XCTAssertNil(model.tagSumsRequest)
    }

    func testATagListsItsBookingsAndTheHeaderShowsTheSumOfTheRow() async throws {
        let model = demo()
        model.tagsCollapsed = false
        await model.loadTagSums()
        for name in ["Auto", "Urlaub"] {
            let id = try tag(name, model), row = try XCTUnwrap(model.tagSums[id])
            model.sidebarSelection = .tag(id)
            await model.loadTagSums()
            XCTAssertEqual(model.title, name)
            XCTAssertFalse(model.bookings.isEmpty)
            XCTAssertTrue(model.bookings.allSatisfy { $0.tags.contains { $0.id == id } })
            XCTAssertEqual(model.bookingCountLabel, Int(row.bookingCount))
            XCTAssertEqual(model.headerBalance?.cents, row.sumCents)
        }
    }

    /// The header asks before the sum is there, and must hear of it.
    func testTheHeaderIsToldWhenTheSumArrives() async throws {
        let model = demo()
        model.sidebarSelection = .tag(try tag("Urlaub", model))
        let told = expectation(description: "the header draws again")
        withObservationTracking { XCTAssertNil(model.headerBalance) } onChange: { told.fulfill() }
        await model.loadTagSums()
        await fulfillment(of: [told], timeout: 1)
        XCTAssertNotNil(model.headerBalance)
    }

    func testTheTagFilterAboveTheListNarrowsFurther() throws {
        let model = demo()
        let auto = try tag("Auto", model), urlaub = try tag("Urlaub", model)
        model.sidebarSelection = .tag(urlaub)
        let onlyUrlaub = Set(model.bookings.map(\.id))
        model.sidebarSelection = .tag(auto)
        let both = onlyUrlaub.intersection(model.bookings.map(\.id))
        XCTAssertFalse(both.isEmpty, "the demo has a booking with both")
        model.toggleTagFilter(urlaub)
        XCTAssertEqual(Set(model.bookings.map(\.id)), both)
        XCTAssertNil(model.headerBalance, "the sum of the tag is not that of the list")
    }

    /// The filters are those all categories share; a tag has none of its own to pin.
    func testATagSharesTheFiltersOfTheCategories() async throws {
        let model = demo()
        model.tagsCollapsed = false
        let auto = try tag("Auto", model)
        model.sidebarSelection = .category(try XCTUnwrap(model.categories.first?.id))
        model.directionFilter = .expense
        model.sidebarSelection = .tag(auto)
        XCTAssertEqual(model.directionFilter, .expense)
        await model.loadTagSums()
        XCTAssertEqual(model.headerBalance?.cents, model.tagSums[auto]?.sumCents)
        XCTAssertFalse(model.showsCategorySumsPin)
        let pinned = model.pinnedCategoryKeys
        model.toggleCategoryPin()
        XCTAssertEqual(model.pinnedCategoryKeys, pinned)
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.directionFilter, .all)
    }

    /// The sum of the row stays the one of the list below when a booking filter is on.
    func testTheSumsFollowTheBookingFilter() async throws {
        let model = demo()
        model.tagsCollapsed = false
        model.scope = .everyday
        for tag in model.tags {
            model.sidebarSelection = .tag(tag.id)
            model.scope = .everyday
            await model.loadTagSums()
            XCTAssertEqual(model.headerBalance?.cents ?? 0, model.tagSums[tag.id]?.sumCents ?? 0, tag.name)
            XCTAssertEqual(model.bookingCountLabel, Int(model.tagSums[tag.id]?.bookingCount ?? 0), tag.name)
        }
    }

    func testABookingLeavesTheListWithItsTag() async throws {
        let model = demo()
        let auto = try tag("Auto", model)
        model.sidebarSelection = .tag(auto)
        let booking = try XCTUnwrap(model.bookings.first { $0.splitCount == 0 }), count = model.bookingCountLabel
        model.removeTag(auto, from: [booking.id])
        await model.scopeLoadTask?.value
        XCTAssertFalse(model.bookings.contains { $0.id == booking.id })
        XCTAssertEqual(model.bookingCountLabel, count - 1)
    }

    func testADeletedTagEndsTheSelection() throws {
        let model = demo()
        let auto = try tag("Auto", model)
        model.sidebarSelection = .tag(auto)
        try XCTUnwrap(model.vault).deleteTag(id: auto)
        model.reloadTags()
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertFalse(model.exists(ViewLocation(item: .tag(auto))))
    }

    /// A tag can name a person or a place: privacy mode and bug reports hide it in the header, too.
    func testTheTitleIsAsPrivateAsATagName() throws {
        let model = demo()
        model.sidebarSelection = .tag(try tag("Auto", model))
        XCTAssertEqual(model.titlePrivacy, .tagNames)
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.titlePrivacy, .labels)
    }

    func testClickingATagReplacesTheSelection() {
        let tag = SidebarItem.tag(1)
        XCTAssertEqual(SidebarItem.combining([.account(1), tag], previous: .account(1)), tag)
        XCTAssertEqual(SidebarItem.combining([.category(1), tag], previous: .category(1)), tag)
    }
}
