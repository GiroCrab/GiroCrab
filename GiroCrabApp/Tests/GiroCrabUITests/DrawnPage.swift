#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// A whole page in a window that is never shown, and its colours point by point (never compared with another
/// picture, `scripts/lint-picture-tests.sh`).
@MainActor
final class DrawnPage {
    let window: NSWindow
    let width: Int, height: Int
    private let host: NSView
    private var bytes: [UInt8] = []

    init(_ page: some View, _ model: AppModel, look: NSAppearance.Name = .aqua, style: AppSurfaceStyle = .tinted,
         contrast: ColorSchemeContrast = .standard, defaults: UserDefaults, width: Int = 1000, height: Int = 3600) {
        (self.width, self.height) = (width, height)
        host = NSHostingView(rootView: page.environment(model).environment(\.surfaceStyle, style)
            .environment(\._colorSchemeContrast, contrast).defaultAppStorage(defaults))
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: [.borderless],
                          backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.colorSpace = .sRGB
        window.appearance = NSAppearance(named: look)
        window.contentView = host
    }

    func close() { window.contentView = nil; window.close() }

    /// Draws until `read` finds what it looks for: the pages load their rows after they appear.
    func wait<T>(for read: (DrawnPage) -> T?) async throws -> T {
        for _ in 0..<60 {
            try await Task.sleep(for: .milliseconds(100))
            try draw()
            if let found = read(self) { return found }
        }
        return try XCTUnwrap(read(self), "not drawn")
    }

    private func draw() throws {
        host.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                              space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.interpolationQuality = .none
        context.draw(try XCTUnwrap(rep.cgImage), in: CGRect(x: 0, y: 0, width: width, height: height))
        bytes = Array(UnsafeRawBufferPointer(start: try XCTUnwrap(context.data), count: width * height * 4))
    }

    /// Whether the point (from the top left) has this colour, give or take a rounding step.
    func has(_ hex: String, _ x: Int, _ y: Int) -> Bool {
        let wanted = Int(hex.dropFirst(), radix: 16) ?? 0, i = (y * width + x) * 4
        return zip([16, 8, 0], i...).allSatisfy { abs(Int(bytes[$1]) - (wanted >> $0) & 0xFF) <= 2 }
    }
}
#endif
