import SwiftUI

/// App-wide appearance (GitHub #388): follow the system, or force light/dark.
enum AppAppearance: String, CaseIterable, Identifiable {
    case system
    case light
    case dark

    static let defaultsKey = "appearance"
    var id: String { rawValue }

    var title: String {
        switch self {
        case .system: String(localized: "System")
        case .light: String(localized: "Hell")
        case .dark: String(localized: "Dunkel")
        }
    }

    /// For `.preferredColorScheme`; nil follows the system. Screenshot launches
    /// always follow the system (reproducible marketing shots).
    var colorScheme: ColorScheme? {
        guard LaunchOptions.current.screenshotPath == nil else { return nil }
        switch self {
        case .system: return nil
        case .light: return .light
        case .dark: return .dark
        }
    }
}

/// Colour style of the main column surfaces (rows, day bands, sidebar, inspector),
/// in light and dark: neutral graphite/paper or the slate-blue accent. The header band has its own
/// settings below; only `HeaderBandOptions.migrate` reads this style once, for installs that chose Neutral.
enum AppSurfaceStyle: String, CaseIterable, Identifiable {
    case neutral
    case tinted

    static let defaultsKey = "surfaceStyle"
    var id: String { rawValue }

    /// The style shown: `--surface-style` wins (screenshots of both styles).
    var effective: AppSurfaceStyle {
        LaunchOptions.current.surfaceStyle.flatMap(AppSurfaceStyle.init) ?? self
    }
}

enum HeaderBandScheme: String, CaseIterable, Identifiable {
    case slate, graphite

    /// Legacy key of the separate band colour; `HeaderBandOptions.migrate` folds it into the colour style.
    static let legacyDefaultsKey = "surfaceScheme"
    var id: String { rawValue }

    init(surfaceStyle: AppSurfaceStyle) {
        self = surfaceStyle == .neutral ? .graphite : .slate
    }

    var title: LocalizedStringKey {
        switch self {
        case .slate: "Schiefer"
        case .graphite: "Graphit"
        }
    }
}

enum HeaderBandEmphasis: String, CaseIterable, Identifiable {
    case accent, subdued

    static let defaultValue = HeaderBandEmphasis.accent

    static let defaultsKey = "headerStyle"
    var id: String { rawValue }

    init(surfaceStyle: AppSurfaceStyle) {
        self = surfaceStyle == .neutral ? .subdued : .accent
    }

    var title: LocalizedStringKey {
        switch self {
        case .accent: "Akzent"
        case .subdued: "Dezent"
        }
    }
}

/// The one colour choice in Einstellungen › Darstellung › Farbstil: the colour (Schiefer or Graphit) tints the
/// list, sidebar, inspector and header band together; Akzent or Dezent sets how clearly the band stands out.
/// Stored as `AppSurfaceStyle` (neutral = Graphit, tinted = Schiefer) and `HeaderBandEmphasis`.
enum AppColorLook: CaseIterable, Identifiable {
    case slateAccent, slateSubdued, graphiteAccent, graphiteSubdued

    var id: Self { self }
    static let defaultValue = AppColorLook.slateAccent

    init(surface: AppSurfaceStyle, emphasis: HeaderBandEmphasis) {
        switch (surface, emphasis) {
        case (.tinted, .accent): self = .slateAccent
        case (.tinted, .subdued): self = .slateSubdued
        case (.neutral, .accent): self = .graphiteAccent
        case (.neutral, .subdued): self = .graphiteSubdued
        }
    }

    var surface: AppSurfaceStyle {
        switch self {
        case .slateAccent, .slateSubdued: .tinted
        case .graphiteAccent, .graphiteSubdued: .neutral
        }
    }

    var emphasis: HeaderBandEmphasis {
        switch self {
        case .slateAccent, .graphiteAccent: .accent
        case .slateSubdued, .graphiteSubdued: .subdued
        }
    }

    var title: String {
        switch self {
        case .slateAccent: String(localized: "Schiefer · Akzent")
        case .slateSubdued: String(localized: "Schiefer · Dezent")
        case .graphiteAccent: String(localized: "Graphit · Akzent")
        case .graphiteSubdued: String(localized: "Graphit · Dezent")
        }
    }
}

/// Before the colour style and the band colour were one choice, the band had its own colour (`surfaceScheme`)
/// and, without a choice of its own, followed the colour style (Neutral: Dezent). Once: Neutral without a
/// stored band style becomes Dezent, a stored band colour moves into the colour style (Graphit = Neutral,
/// Schiefer = Akzent), and the old key goes. A stored band style stays.
enum HeaderBandOptions {
    static func migrate(_ defaults: UserDefaults = AppDefaults.store) {
        let oldSurface = defaults.string(forKey: AppSurfaceStyle.defaultsKey).flatMap(AppSurfaceStyle.init)
        if defaults.object(forKey: HeaderBandEmphasis.defaultsKey) == nil, oldSurface == .neutral {
            defaults.set(HeaderBandEmphasis.subdued.rawValue, forKey: HeaderBandEmphasis.defaultsKey)
        }
        if let scheme = defaults.string(forKey: HeaderBandScheme.legacyDefaultsKey).flatMap(HeaderBandScheme.init) {
            // Pin the emphasis the old surface implied before the surface changes, or the next launch reads it again.
            if defaults.object(forKey: HeaderBandEmphasis.defaultsKey) == nil {
                let pinned = HeaderBandEmphasis(surfaceStyle: oldSurface ?? .tinted)
                defaults.set(pinned.rawValue, forKey: HeaderBandEmphasis.defaultsKey)
            }
            let surface: AppSurfaceStyle = scheme == .graphite ? .neutral : .tinted
            defaults.set(surface.rawValue, forKey: AppSurfaceStyle.defaultsKey)
            defaults.removeObject(forKey: HeaderBandScheme.legacyDefaultsKey)
        }
    }
}

extension EnvironmentValues {
    @Entry var surfaceStyle: AppSurfaceStyle = .tinted
    @Entry var surfaceScheme: HeaderBandScheme = .slate
    @Entry var headerStyle: HeaderBandEmphasis = .accent
    /// The app's own „Transparenz reduzieren“ switch (`ViewLayout.reduceTransparencyKey`).
    @Entry var appReduceTransparency = false
    /// Opaque fills instead of materials: the system setting or the app's switch.
    var effectiveReduceTransparency: Bool { accessibilityReduceTransparency || appReduceTransparency }
}
