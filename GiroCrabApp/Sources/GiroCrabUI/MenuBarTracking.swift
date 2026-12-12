#if os(macOS)
import AppKit

/// Knows whether a menu of the menu bar is open and can close it.
///
/// SwiftUI rebuilds the menu bar's menus while a window changes; when that hits an open menu,
/// AppKit can throw an `NSRangeException` (index beyond bounds, #734, #3055). The unlock
/// therefore closes an open menu before it swaps the vault and the window's content.
@MainActor
enum MenuBarTracking {
    private static var installed = false
    /// The menu bar itself and its open submenus, by identity.
    private static var openMenus: Set<ObjectIdentifier> = []

    static var isMenuOpen: Bool { !openMenus.isEmpty }

    static func install() {
        guard !installed else { return }
        installed = true
        let center = NotificationCenter.default
        center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { note in
            MainActor.assumeIsolated {
                guard let menu = note.object as? NSMenu, belongsToMenuBar(menu) else { return }
                openMenus.insert(ObjectIdentifier(menu))
            }
        }
        center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: .main) { note in
            MainActor.assumeIsolated {
                guard let menu = note.object as? NSMenu else { return }
                if menu === NSApp.mainMenu { openMenus = [] } else { openMenus.remove(ObjectIdentifier(menu)) }
            }
        }
    }

    /// Closes an open menu and returns once it is gone; returns at once, without suspending,
    /// when none is open. Gives up after about a second: a missed end must not block the unlock.
    static func closeOpenMenu() async {
        guard isMenuOpen else { return }
        NSApp.mainMenu?.cancelTracking()
        for _ in 0..<50 {
            // also lets AppKit leave its menu event loop after the last notification
            try? await Task.sleep(for: .milliseconds(20))
            if !isMenuOpen { return }
        }
        openMenus = []
    }

    /// Context and pop-up menus have no link to the main menu: they are left alone.
    private static func belongsToMenuBar(_ menu: NSMenu) -> Bool {
        var current: NSMenu? = menu
        while let m = current {
            if m === NSApp.mainMenu { return true }
            current = m.supermenu
        }
        return false
    }
}
#endif
