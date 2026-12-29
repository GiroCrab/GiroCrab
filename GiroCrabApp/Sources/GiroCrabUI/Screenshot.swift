#if os(macOS)
import AppKit
import CoreServices
import SwiftUI

/// `--screenshot <file.png>`: waits ~120 frames (2 s at 60 Hz), renders the
/// main window (including title bar and toolbar) into a PNG and quits.
public enum WindowScreenshot {
    @MainActor private static var resized = false
    @MainActor private static var scrolled = false
    @MainActor private static var settled = false

    /// `--screenshot-window`: windows of their own and their scene ids. Sheets and popovers need
    /// none of this, they are captured with the window they belong to.
    static let windowIDs = ["rules": RuleEditorWindow.id, "report": "bug-report", "customize": ViewCustomizeWindow.id]

    /// Whether the window with this identifier is the one to capture; `named` is `--screenshot-window`.
    static func isWanted(identifier: String?, width: CGFloat, named: String?, settings: Bool) -> Bool {
        if let named {
            guard let id = windowIDs[named] else { return false }
            return identifier?.contains(id) == true
        }
        let isSettings = identifier?.localizedCaseInsensitiveContains("settings") == true
        if settings { return isSettings }
        return !isSettings && width > 400 && !windowIDs.values.contains { identifier?.contains($0) == true }
    }

    @MainActor
    public static func scheduleIfRequested(_ options: LaunchOptions = .current) {
        guard let path = options.screenshotPath else { return }
        DispatchQueue.main.async {
            // A hidden helper window must not count: only a window of the app's own size does.
            guard !NSApp.windows.contains(where: {
                $0.contentView != nil && $0.frame.width > 400 && $0.identifier?.rawValue.localizedCaseInsensitiveContains("settings") != true
            }) else { return }
            // Route the CLI launch to the main WindowGroup through its external-event match.
            // The main view ignores this non-payment URL after SwiftUI opens the scene.
            let event = NSAppleEventDescriptor(
                eventClass: AEEventClass(kInternetEventClass), eventID: AEEventID(kAEGetURL),
                targetDescriptor: NSAppleEventDescriptor(processIdentifier: ProcessInfo.processInfo.processIdentifier),
                returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID)
            )
            event.setParam(NSAppleEventDescriptor(string: "https://\(PaymentLink.scheme).invalid/"), forKeyword: AEKeyword(keyDirectObject))
            do {
                _ = try event.sendEvent(options: .noReply, timeout: 1)
            } catch {
                FileHandle.standardError.write(Data("screenshot: could not request the main window: \(error)\n".utf8))
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.2) {
            capture(to: path, attempt: 0)
        }
    }

    @MainActor
    private static func capture(to path: String, attempt: Int) {
        // --demo-settings: capture the Settings window instead of the main window
        // (`groups` is the group editor, a sheet of the main window: captured below).
        let wantsSettings = LaunchOptions.current.demoSettings.map { !$0.hasPrefix("groups") } ?? false
        let nativeCapture = ProcessInfo.processInfo.environment["GIROCRAB_SCREENSHOT_NATIVE"] == "1"
        let candidates = NSApp.windows.filter { window in
            guard (window.isVisible || window.isMiniaturized), window.contentView != nil,
                  window.frame.width > 300, !window.isSheet else { return false }
            return isWanted(identifier: window.identifier?.rawValue, width: window.frame.width,
                            named: LaunchOptions.current.screenshotWindow, settings: wantsSettings)
        }
        let candidate = candidates.first(where: \.isVisible) ?? candidates.first
        // The view can draw while minimized. The native capture needs an onscreen window.
        if nativeCapture, let candidate, candidate.isMiniaturized { candidate.deminiaturize(nil) }
        guard let window = candidate, !nativeCapture || window.isVisible, let content = window.contentView else {
            if attempt < 20 {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { capture(to: path, attempt: attempt + 1) }
            } else {
                FileHandle.standardError.write("screenshot: no window found\n".data(using: .utf8)!)
                exit(2)
            }
            return
        }
        // --window-width: resize once, give the layout a moment, then capture
        if LaunchOptions.current.windowWidth != nil || LaunchOptions.current.windowHeight != nil, !resized {
            resized = true
            var frame = window.frame
            if let width = LaunchOptions.current.windowWidth { frame.size.width = max(width, window.minSize.width) }
            if let height = LaunchOptions.current.windowHeight {
                let h = max(height, window.minSize.height)
                frame.origin.y -= h - frame.size.height
                frame.size.height = h
            }
            window.setFrame(frame, display: true)
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { capture(to: path, attempt: attempt) }
            return
        }
        // A window of its own opens after the main one and loads its content then (the report: picture and logs).
        if LaunchOptions.current.screenshotWindow != nil, !settled {
            settled = true
            DispatchQueue.main.asyncAfter(deadline: .now() + 3) { capture(to: path, attempt: attempt) }
            return
        }
        // --scroll-end: the largest scroll view of the window to its bottom, then capture after a pause
        if LaunchOptions.current.scrollEnd, !scrolled {
            scrolled = true
            func all(_ v: NSView) -> [NSScrollView] { (v as? NSScrollView).map { [$0] } ?? [] + v.subviews.flatMap(all) }
            let candidates = all(content)
            if let sv = candidates.filter({ ($0.documentView?.frame.height ?? 0) > $0.frame.height }).max(by: { $0.frame.width < $1.frame.width }),
               let doc = sv.documentView {
                sv.contentView.scroll(to: NSPoint(x: 0, y: max(0, doc.frame.height - sv.contentView.bounds.height)))
                sv.reflectScrolledClipView(sv.contentView)
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) { capture(to: path, attempt: attempt) }
            return
        }
        // With a sheet open (e.g. --demo-sync), capture the sheet instead; the topmost one
        // when a sheet opened another (`--demo-sheet transfer-recipients`).
        let target = captureTarget(for: window)
        // GIROCRAB_SCREENSHOT_NATIVE=1: activate the app and let `screencapture`
        // grab the real window, so default buttons and focus look as on screen.
        if nativeCapture {
            // Compare native active/inactive frame decoration without changing saved settings.
            let inactive = prepareNativeCapture(window: window)
            if let title = LaunchOptions.current.demoMenu {
                captureMenu(title, over: window, to: path)
                return
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) {
                // A sheet or alert may have appeared meanwhile: take the topmost one.
                let target = captureTarget(for: window)
                if !inactive { window.makeKeyAndOrderFront(nil) }
                print(captureState(target: target, parent: window))
                // Alerts come out blank with `screencapture -l`: draw those in-process.
                if target != window, target.className.contains("Alert") || target.contentViewController == nil {
                    render(target, to: path)
                    return
                }
                let task = Process()
                task.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
                task.arguments = ["-x", "-o", "-l", String(target.windowNumber), path]
                try? task.run()
                task.waitUntilExit()
                print("screenshot saved (native): \(path)")
                exit(task.terminationStatus == 0 ? 0 : 6)
            }
            return
        }
        _ = content
        render(target, to: path)
    }

    @MainActor
    static func prepareNativeCapture(
        window: NSWindow, environment: [String: String] = ProcessInfo.processInfo.environment,
        activate: @MainActor () -> Void = { NSApp.activate(ignoringOtherApps: true) },
        deactivate: @MainActor () -> Void = { NSApp.deactivate() }
    ) -> Bool {
        let inactive = environment["GIROCRAB_SCREENSHOT_INACTIVE"] == "1"
        if inactive { deactivate() }
        else { activate(); window.makeKeyAndOrderFront(nil) }
        return inactive
    }

    @MainActor
    static func captureTarget(for window: NSWindow) -> NSWindow {
        var target = window
        while let sheet = target.attachedSheet { target = sheet }
        return target
    }

    @MainActor
    static func captureState(target: NSWindow, parent: NSWindow) -> String {
        "screenshot target key=\(target.isKeyWindow), main=\(target.isMainWindow); "
            + "parent key=\(parent.isKeyWindow), main=\(parent.isMainWindow)"
    }

    /// Draws `window` (title bar, toolbar and content) in-process. Also used by
    /// the bug report (#301), so nothing else on screen ends up in the picture.
    @MainActor
    static func bitmap(of window: NSWindow) -> NSBitmapImageRep? {
        guard let content = window.contentView else { return nil }
        let view = content.superview ?? content // frame view = title bar + toolbar + content
        view.layoutSubtreeIfNeeded()
        view.displayIfNeeded()
        let bounds = view.bounds
        guard let rep = view.bitmapImageRepForCachingDisplay(in: bounds) else { return nil }
        view.cacheDisplay(in: bounds, to: rep)
        return rep
    }

    @MainActor
    private static func render(_ target: NSWindow, to path: String) {
        guard target.contentView != nil else { exit(2) }
        guard let drawn = bitmap(of: target) else { exit(3) }
        let rep = withPopovers(drawn, of: target)
        guard let png = rep.representation(using: .png, properties: [:]) else { exit(4) }
        let url = URL(fileURLWithPath: path)
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        do {
            try png.write(to: url)
            print("screenshot saved: \(url.path) (\(rep.pixelsWide)x\(rep.pixelsHigh))")
            exit(0)
        } catch {
            FileHandle.standardError.write("screenshot: \(error)\n".data(using: .utf8)!)
            exit(5)
        }
    }

    /// `rep` of `window` with its visible popovers drawn on top (e.g. `--demo-sheet tag-filter`):
    /// a popover is a window of its own, which `bitmap(of:)` leaves out.
    @MainActor
    private static func withPopovers(_ rep: NSBitmapImageRep, of window: NSWindow) -> NSBitmapImageRep {
        let popovers = NSApp.windows.filter { $0 != window && $0.isVisible && $0.className.contains("Popover") }
        guard !popovers.isEmpty, window.frame.width > 0,
              let out = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: rep.pixelsWide, pixelsHigh: rep.pixelsHigh,
                                         bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                         colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
              let context = NSGraphicsContext(bitmapImageRep: out) else { return rep }
        let scale = CGFloat(rep.pixelsWide) / window.frame.width
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = context
        rep.draw(in: NSRect(x: 0, y: 0, width: rep.pixelsWide, height: rep.pixelsHigh))
        for popover in popovers {
            guard let picture = bitmap(of: popover) else { continue }
            let f = popover.frame
            picture.draw(in: NSRect(x: (f.minX - window.frame.minX) * scale, y: (f.minY - window.frame.minY) * scale,
                                    width: f.width * scale, height: f.height * scale))
        }
        NSGraphicsContext.restoreGraphicsState()
        return out
    }

    /// `--demo-menu <title>`: renders the items of that menu-bar menu (titles,
    /// key equivalents, separators, enabled state) into a PNG. Drawn by the app
    /// itself, so no other window on screen can end up in the picture.
    @MainActor
    private static func captureMenu(_ title: String, over window: NSWindow, to path: String) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            guard let menu = NSApp.mainMenu?.items.first(where: { $0.title == title })?.submenu else {
                FileHandle.standardError.write("screenshot: menu \(title) not found\n".data(using: .utf8)!)
                exit(7)
            }
            menu.update()
            // Like NSMenu: no leading, trailing or doubled separators, no empty items.
            var rows: [MenuRow] = []
            for row in menu.items.filter({ !$0.isHidden }).map(MenuRow.init) {
                if row.separator && (rows.isEmpty || rows.last!.separator) { continue }
                if !row.separator && row.title.isEmpty { continue }
                rows.append(row)
            }
            if rows.last?.separator == true { rows.removeLast() }
            let renderer = ImageRenderer(content: MenuPicture(title: title, rows: rows))
            renderer.scale = 2
            guard let image = renderer.nsImage, let tiff = image.tiffRepresentation,
                  let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) else { exit(4) }
            do {
                try png.write(to: URL(fileURLWithPath: path))
                print("screenshot saved (menu): \(path)")
                exit(0)
            } catch { exit(5) }
        }
    }
}

private struct MenuRow: Identifiable {
    let id = UUID()
    let title: String
    let shortcut: String
    let separator: Bool
    let enabled: Bool
    let submenu: Bool
    let checked: Bool

    @MainActor
    init(_ item: NSMenuItem) {
        title = item.title
        separator = item.isSeparatorItem
        enabled = item.isEnabled
        submenu = item.hasSubmenu
        checked = item.state == .on
        var s = ""
        let m = item.keyEquivalentModifierMask
        if !item.keyEquivalent.isEmpty {
            if m.contains(.control) { s += "⌃" }
            if m.contains(.option) { s += "⌥" }
            if m.contains(.shift) || item.keyEquivalent != item.keyEquivalent.lowercased() { s += "⇧" }
            if m.contains(.command) { s += "⌘" }
            let k = item.keyEquivalent
            switch k.unicodeScalars.first?.value {
            case 0xF700: s += "↑"
            case 0xF701: s += "↓"
            case 0xF702: s += "←"
            case 0xF703: s += "→"
            case 0x08, 0x7F: s += "⌫"
            default: s += k.uppercased()
            }
        }
        shortcut = s
    }
}

private struct MenuPicture: View {
    let title: String
    let rows: [MenuRow]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .font(.system(size: 13, weight: .semibold))
                .padding(.horizontal, 10).padding(.vertical, 4)
                .background(RoundedRectangle(cornerRadius: 5).fill(Color.primary.opacity(0.1)))
                .padding(.bottom, 6)
            VStack(alignment: .leading, spacing: 0) {
                ForEach(rows) { r in
                    if r.separator {
                        Divider().padding(.vertical, 5).padding(.horizontal, 10)
                    } else {
                        HStack(spacing: 6) {
                            Text(r.checked ? "✓" : "").frame(width: 12)
                            Text(r.title)
                            Spacer(minLength: 30)
                            if r.submenu { Text("›") } else { Text(r.shortcut).monospaced() }
                        }
                        .font(.system(size: 13))
                        .foregroundStyle(r.enabled ? Color.primary : Color.secondary.opacity(0.6))
                        .padding(.horizontal, 8).padding(.vertical, 3)
                    }
                }
            }
            .padding(.vertical, 5)
            .frame(minWidth: 280)
            .background(RoundedRectangle(cornerRadius: 9).fill(Color(nsColor: .windowBackgroundColor)))
            .overlay(RoundedRectangle(cornerRadius: 9).stroke(Color.primary.opacity(0.15)))
        }
        .padding(14)
        .background(Color(nsColor: .underPageBackgroundColor))
        .environment(\.colorScheme, .light)
    }
}
#endif
