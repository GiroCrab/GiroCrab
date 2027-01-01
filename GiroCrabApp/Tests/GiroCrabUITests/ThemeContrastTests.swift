import SwiftUI
import XCTest
@testable import GiroCrabUI

/// WCAG AA audit (≥ 4.5:1) of the text colours in light, dark and both
/// "Kontrast erhöhen" variants (GitHub #571, #218).
final class ThemeContrastTests: XCTestCase {
    private let minimum = 4.5

    private func surface(_ s: (name: String, light: String, dark: String), variant: String) -> String {
        variant.hasPrefix("light") ? s.light : s.dark
    }

    private func assertText(_ name: String, _ spec: ThemeShade, file: StaticString = #filePath, line: UInt = #line) {
        for s in Theme.surfaceHex {
            for v in spec.variants {
                let ratio = ReadableColor.contrast(v.hex, surface(s, variant: v.name))
                XCTAssertGreaterThanOrEqual(ratio, minimum, "\(name) \(v.name) \(v.hex) on \(s.name): \(ratio)", file: file, line: line)
            }
        }
    }

    func testTextTokensReachAA() {
        for t in Theme.textSpecs { assertText(t.name, t.spec) }
    }

    /// Both colour styles (Einstellungen › Allgemein › Farbstil): every text token on the rows,
    /// day band, sidebar and inspector, in light, dark and both high-contrast variants.
    func testTextTokensReachAAOnEverySurfaceStyle() {
        for style in AppSurfaceStyle.allCases {
            for s in Theme.surfaces(style).textSurfaces {
                for t in Theme.textSpecs {
                    for v in t.spec.variants {
                        let ratio = ReadableColor.contrast(v.hex, v.name.hasPrefix("light") ? s.shade.light : s.shade.dark)
                        XCTAssertGreaterThanOrEqual(ratio, minimum, "\(style) \(t.name) \(v.name) \(v.hex) on \(s.name): \(ratio)")
                    }
                }
            }
        }
    }

    private func migrated(_ values: [String: String]) throws -> (surface: String?, style: String?, scheme: String?) {
        let suite = testDefaultsSuite("BandMigration")
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        for (key, value) in values { defaults.set(value, forKey: key) }
        HeaderBandOptions.migrate(defaults)
        HeaderBandOptions.migrate(defaults) // idempotent
        return (defaults.string(forKey: AppSurfaceStyle.defaultsKey), defaults.string(forKey: HeaderBandEmphasis.defaultsKey),
                defaults.string(forKey: HeaderBandScheme.legacyDefaultsKey))
    }

    /// `Color.readable` lightens category colours for `darkSurface`: a lighter row tint would undercut 4.5:1.
    func testDarkRowTintKeepsCategoryNamesReadable() {
        for style in AppSurfaceStyle.allCases {
            XCTAssertLessThanOrEqual(ReadableColor.luminance(hex: Theme.surfaces(style).rowAlternate.dark),
                                     ReadableColor.luminance(hex: ReadableColor.darkSurface), "\(style)")
        }
    }

    /// A switched-on year chip has only its fill: it has to differ from the card below it.
    func testPlatesStandOutFromTheCard() {
        for style in AppSurfaceStyle.allCases {
            let plate = Theme.surfaces(style).cardPlate
            for (plate, card) in [(plate.light, Theme.cardSpec.light), (plate.dark, Theme.cardSpec.dark)] {
                let (a, b) = (ReadableColor.luminance(hex: plate), ReadableColor.luminance(hex: card))
                XCTAssertGreaterThan((max(a, b) + 0.05) / (min(a, b) + 0.05), 1.03, "\(style) \(plate)")
            }
        }
    }

    /// One colour choice: Graphit = Neutral surfaces, Schiefer = tinted; the default is Schiefer + Akzent.
    func testColourLookCoversEveryCombinationAndDefaultsToSlateAccent() {
        XCTAssertEqual(AppColorLook.defaultValue, AppColorLook(surface: .tinted, emphasis: .accent))
        XCTAssertEqual(Set(AppColorLook.allCases.map(\.title)).count, 4)
        for look in AppColorLook.allCases {
            XCTAssertEqual(AppColorLook(surface: look.surface, emphasis: look.emphasis), look)
            XCTAssertEqual(HeaderBandScheme(surfaceStyle: look.surface), look.surface == .neutral ? .graphite : .slate)
        }
    }

    func testNeutralInstallsWithoutBandStyleBecomeGraphiteSubdued() throws {
        let result = try migrated([AppSurfaceStyle.defaultsKey: "neutral"])
        XCTAssertEqual(result.surface, "neutral")
        XCTAssertEqual(result.style, "subdued")
        XCTAssertEqual(try migrated([:]).style, nil, "no stored choice keeps the default")
        XCTAssertEqual(try migrated([AppSurfaceStyle.defaultsKey: "tinted"]).style, nil)
    }

    func testSavedBandChoicesMoveIntoTheColourLookOnce() throws {
        let graphite = try migrated([AppSurfaceStyle.defaultsKey: "tinted", HeaderBandScheme.legacyDefaultsKey: "graphite",
                                     HeaderBandEmphasis.defaultsKey: "accent"])
        XCTAssertEqual(graphite.surface, "neutral")
        XCTAssertEqual(graphite.style, "accent", "a stored band style stays")
        XCTAssertNil(graphite.scheme)
        let slate = try migrated([AppSurfaceStyle.defaultsKey: "neutral", HeaderBandScheme.legacyDefaultsKey: "slate"])
        XCTAssertEqual(slate.surface, "tinted")
        XCTAssertEqual(slate.style, "subdued", "the old Neutral default for the band style is kept")
        // Tinted + legacy graphite without a stored band style: the second launch must not turn it into Dezent.
        let suite = testDefaultsSuite("BandMigrationTwice")
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set("tinted", forKey: AppSurfaceStyle.defaultsKey)
        defaults.set("graphite", forKey: HeaderBandScheme.legacyDefaultsKey)
        HeaderBandOptions.migrate(defaults)
        let first = (defaults.string(forKey: AppSurfaceStyle.defaultsKey), defaults.string(forKey: HeaderBandEmphasis.defaultsKey))
        HeaderBandOptions.migrate(defaults)
        let second = (defaults.string(forKey: AppSurfaceStyle.defaultsKey), defaults.string(forKey: HeaderBandEmphasis.defaultsKey))
        XCTAssertEqual(first.0, "neutral")
        XCTAssertEqual(first.1, "accent")
        XCTAssertTrue(first == second, "the migration gives the same result when it runs again")
    }

    /// The tiles show every colour look once, each with its own name for VoiceOver.
    func testEveryColourLookIsOneTileWithAName() {
        XCTAssertEqual(AppColorLook.allCases.count, 4)
        XCTAssertEqual(Set(AppColorLook.allCases.map(\.id)).count, 4)
        XCTAssertFalse(AppColorLook.allCases.contains { $0.title.isEmpty })
    }

    /// More looks wrap into further rows of the grid instead of scrolling; too narrow a row falls back to the list.
    func testColourLookGridWrapsAndFallsBackToTheList() {
        XCTAssertEqual(ColorLookChooser.columns(width: 200), 1, "too narrow for tiles")
        XCTAssertEqual(ColorLookChooser.columns(width: 560), 2)
        XCTAssertEqual(ColorLookChooser.columns(width: 800), 3)
        XCTAssertEqual(ColorLookChooser.columns(width: 560, scale: 1.3), 1, "bigger text needs wider tiles")
        XCTAssertEqual(ColorLookChooser.rows(count: 4, columns: 2), 2)
        XCTAssertEqual(ColorLookChooser.rows(count: 5, columns: 2), 3, "a fifth look starts a new row")
        XCTAssertEqual(ColorLookChooser.rows(count: 5, columns: 3), 2)
    }

    /// The chosen look sits in the last column of the first row of the unfolded grid, where the folded preview is.
    func testChosenLookKeepsItsCellWhenUnfolded() {
        for chosen in AppColorLook.allCases {
            for columns in [2, 3] {
                let order = ColorLookChooser.ordered(AppColorLook.allCases, chosen: chosen, columns: columns)
                XCTAssertEqual(order.firstIndex(of: chosen), ColorLookChooser.leadingCells(count: 4, columns: columns))
                XCTAssertEqual(Set(order), Set(AppColorLook.allCases))
                XCTAssertEqual(order.count, 4)
            }
        }
        XCTAssertEqual(ColorLookChooser.leadingCells(count: 4, columns: 2), 1, "right column in two columns")
        XCTAssertEqual(ColorLookChooser.leadingCells(count: 1, columns: 3), 0)
    }

    /// Subdued is meant to be faint (weakest today: Graphit dark on the Neutral row, 1.042:1), but it must still come off the surfaces around it.
    func testSubduedBandStillSetsItselfApart() {
        for scheme in HeaderBandScheme.allCases {
            for (appearance, surfaces) in [(ColorScheme.light, [Theme.canvasSpec.light, "#FFFFFF"]),
                                           (.dark, [Theme.canvasSpec.dark] + AppSurfaceStyle.allCases.map { Theme.surfaces($0).row.dark })] {
                let band = HeaderBand.appearance(surfaceScheme: scheme, style: .subdued, scheme: appearance, contrast: .standard)
                for surface in surfaces {
                    XCTAssertGreaterThanOrEqual(ReadableColor.contrast(band.fill, surface), 1.04, "\(scheme) \(appearance) on \(surface)")
                }
            }
        }
    }

    func testBadgeTextReachesAA() {
        for p in Theme.badgePairs {
            for (t, b) in zip(p.text.variants, p.background.variants) {
                let ratio = ReadableColor.contrast(t.hex, b.hex)
                XCTAssertGreaterThanOrEqual(ratio, minimum, "\(p.name) \(t.name): \(ratio)")
            }
        }
    }

    func testAmountSchemesReachAA() {
        for style in NegativeAmountStyle.allCases {
            assertText("\(style.rawValue) negative", style.negativeSpec)
            assertText("\(style.rawValue) positive", style.positiveSpec)
            for (t, b) in zip(style.positiveSpec.variants, style.positiveBadgeSpec.variants) {
                let ratio = ReadableColor.contrast(t.hex, b.hex)
                XCTAssertGreaterThanOrEqual(ratio, minimum, "\(style.rawValue) badge \(t.name): \(ratio)")
            }
        }
    }

    func testHighContrastIsNotWeaker() {
        for t in Theme.textSpecs {
            for s in Theme.surfaceHex {
                let l = ReadableColor.contrast(t.spec.light, s.light)
                let lh = ReadableColor.contrast(t.spec.lightHighContrast ?? t.spec.light, s.light)
                XCTAssertGreaterThanOrEqual(lh, l - 0.001, "\(t.name) light HC on \(s.name)")
                let d = ReadableColor.contrast(t.spec.dark, s.dark)
                let dh = ReadableColor.contrast(t.spec.darkHighContrast ?? t.spec.dark, s.dark)
                XCTAssertGreaterThanOrEqual(dh, d - 0.001, "\(t.name) dark HC on \(s.name)")
            }
        }
    }
}
