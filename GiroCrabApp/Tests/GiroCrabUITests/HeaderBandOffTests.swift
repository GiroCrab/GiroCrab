import SwiftUI
import XCTest
@testable import GiroCrabUI

#if os(macOS)
/// A minimised header lies on the neutral page, not on the coloured header band.
@MainActor
final class HeaderBandOffTests: XCTestCase {
    private final class Box {
        var tone: HeaderBandTone?
    }

    private struct Probe: View {
        @Environment(\.headerBandTone) private var tone
        let box: Box

        var body: some View {
            box.tone = tone
            return Color.clear.frame(width: 10, height: 10)
        }
    }

    private func tone(compact: Bool) throws -> HeaderBandTone? {
        let suite = testDefaultsSuite("HeaderBandOff")
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(compact, forKey: ViewLayout.compactHeaderKey)
        let box = Box()
        _ = ImageRenderer(content: Probe(box: box).headerBand().defaultAppStorage(defaults)).nsImage
        return box.tone
    }

    func testTheBandShowsOnlyWithTheFullHeader() throws {
        XCTAssertNotNil(try tone(compact: false))
        XCTAssertNil(try tone(compact: true))
    }
}
#endif
