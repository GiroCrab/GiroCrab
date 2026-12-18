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
/// in light and dark: neutral graphite/paper or the slate-blue accent. It also supplies the defaults
/// of the two header band settings below.
enum AppSurfaceStyle: String, CaseIterable, Identifiable {
    case neutral
    case tinted

    static let defaultsKey = "surfaceStyle"
    var id: String { rawValue }

    /// The style shown: `--surface-style` wins (screenshots of both styles).
    var effective: AppSurfaceStyle {
        LaunchOptions.current.surfaceStyle.flatMap(AppSurfaceStyle.init) ?? self
    }

    var title: String {
        switch self {
        case .neutral: String(localized: "Neutral (Graphit / Papier)")
        case .tinted: String(localized: "Akzent (Schieferblau)")
        }
    }
}

enum AppSurfaceScheme: String, CaseIterable, Identifiable {
    case slate, graphite

    static let defaultsKey = "surfaceScheme"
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

enum AppHeaderStyle: String, CaseIterable, Identifiable {
    case accent, subdued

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

extension EnvironmentValues {
    @Entry var surfaceStyle: AppSurfaceStyle = .tinted
    @Entry var surfaceScheme: AppSurfaceScheme = .slate
    @Entry var headerStyle: AppHeaderStyle = .accent
    /// The app's own „Transparenz reduzieren“ switch (`ViewLayout.reduceTransparencyKey`).
    @Entry var appReduceTransparency = false
    /// Opaque fills instead of materials: the system setting or the app's switch.
    var effectiveReduceTransparency: Bool { accessibilityReduceTransparency || appReduceTransparency }
}
