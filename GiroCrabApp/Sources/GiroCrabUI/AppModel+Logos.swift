import Foundation
import SwiftUI
import ImageIO
import GiroCrabCore

extension AppModel {
    // MARK: - Logos (Tier 2)

    /// Positions in the depot view show their logo: a provider is set and
    /// Einstellungen › Darstellung › Logos › „Logos in der Depotansicht“ is on (default).
    var positionLogos: Bool {
        onlineLogos && settings.first { $0.key == "logos.positions" }?.value != "0"
    }

    /// Accounts in the sidebar show the logo of their bank instead of their symbol: a provider is set
    /// and „Bank-Logos in der Seitenleiste“ is on (default).
    var accountLogos: Bool {
        onlineLogos && settings.first { $0.key == "logos.accounts" }?.value != "0"
    }

    /// Account rows can show bank logos: „Bank-Logos in der Seitenleiste“ is on and the accounts are not grouped by bank.
    var sidebarShowsLogos: Bool { accountLogos && accountView != .byBank }

    /// The domain of the bank logo an account row shows in the sidebar, nil for the symbol: „Bank-Logos in
    /// der Seitenleiste“ is on and the bank is known. A symbol the user picked stays (#3237). Not under
    /// „Nach Bank“: there the group header already carries the logo and every account would repeat it.
    func sidebarLogoDomain(_ account: Account) -> String? {
        sidebarShowsLogos && !account.customSymbol ? account.logoDomain : nil
    }

    /// Cached PNG/ICO from the vault or the favicon of the selected provider
    /// for the first candidate domain that yields a real logo (default globe
    /// rejected in Rust). Requests for the same merchant are shared; results
    /// pop into every row automatically. Nil while online logos are off, even
    /// for logos cached earlier (#422): "Aus" shows no favicons at all.
    func logo(for merchant: MerchantInfo) async -> (image: Image, pixels: Int)? {
        let candidates = Self.logoCandidates(merchant)
        guard onlineLogos, !candidates.isEmpty, let vault else { return nil }
        let key = candidates.joined(separator: "|")
        if let hit = logoCache[key] { return hit }
        if let running = logoInflight[key] { return await running.value }
        let task = Task<(image: Image, pixels: Int)?, Never> {
            // Vault read (decryption) and PNG decoding off the main thread: a
            // signet scrolling into view must not cost a frame.
            let cached = try? await Self.offMain { () -> (image: Image, pixels: Int)? in
                for d in candidates {
                    if let data = try? vault.getMerchantLogoPng(domain: d) { return Self.decodeLogo(data) }
                }
                return nil
            }
            if let cached { return cached }
            guard let data = (try? await vault.fetchMerchantLogo(candidates: candidates))??.bytes else { return nil }
            return try? await Self.offMain { Self.decodeLogo(data) }
        }
        logoInflight[key] = task
        let result = await task.value
        logoInflight[key] = nil
        if let result { logoCache[key] = result }
        return result
    }

    /// The logo of `merchant` if it is already loaded – for a signet's first frame,
    /// so a row built while scrolling shows its logo at once instead of one
    /// frame later. Nil while online logos are off; the in-memory cache stays,
    /// so switching back on shows the logos again at once.
    func cachedLogo(for merchant: MerchantInfo) -> (image: Image, pixels: Int)? {
        let candidates = Self.logoCandidates(merchant)
        return !onlineLogos || candidates.isEmpty ? nil : logoCache[candidates.joined(separator: "|")]
    }

    /// The logo of the website of a bank connection's provider, from the vault cache or the selected
    /// provider (the same setting and cache as merchant logos). Nil while online logos are off (also for
    /// ones cached earlier), unknown or on failure: the group keeps its symbol.
    /// `localOnly`: from memory or the vault cache, the provider is never asked.
    func institutionLogo(domain: String, localOnly: Bool = false) async -> Image? {
        guard onlineLogos, let vault else { return nil }
        if let hit = institutionLogoCache[domain] { return hit }
        if localOnly {
            return try? await Self.offMain {
                (try? vault.getMerchantLogoPng(domain: domain)).flatMap { Self.decodeLogo($0)?.image }
            }
        }
        if let running = institutionLogoInflight[domain], running.vault === vault { return await running.task.value }
        let task = Task<Image?, Never> {
            let cached = try? await Self.offMain { () -> Image? in
                (try? vault.getMerchantLogoPng(domain: domain)).flatMap { Self.decodeLogo($0)?.image }
            }
            if let cached { return cached }
            guard let data = (try? await vault.fetchLogo(domain: domain)) ?? nil else { return nil }
            return try? await Self.offMain { Self.decodeLogo(data)?.image }
        }
        institutionLogoInflight[domain] = (vault, task)
        let result = await task.value
        if institutionLogoInflight[domain]?.vault === vault { institutionLogoInflight[domain] = nil }
        // only into the cache of the vault it was loaded for
        if let result, onlineLogos, self.vault === vault { institutionLogoCache[domain] = result }
        return result
    }

    /// Already loaded logo for a first frame; nil while online logos are off.
    func cachedInstitutionLogo(domain: String) -> Image? {
        onlineLogos ? institutionLogoCache[domain] : nil
    }

    private nonisolated static func logoCandidates(_ merchant: MerchantInfo) -> [String] {
        if merchant.domainCandidates.isEmpty && !merchant.domain.isEmpty { return [merchant.domain] }
        return merchant.domainCandidates
    }

    /// Decodes a favicon (PNG/ICO) into a ready-to-draw bitmap once: `NSImage`
    /// would decode lazily at first draw, i.e. on the main thread mid-scroll.
    /// `pixels` is the largest representation (the "sharp logo" threshold).
    nonisolated static func decodeLogo(_ data: Data) -> (image: Image, pixels: Int)? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        var best = -1, bestWidth = 0
        for i in 0..<CGImageSourceGetCount(src) {
            let props = CGImageSourceCopyPropertiesAtIndex(src, i, nil) as? [CFString: Any]
            let w = props?[kCGImagePropertyPixelWidth] as? Int ?? 0
            if w > bestWidth || best < 0 { best = i; bestWidth = w }
        }
        guard best >= 0 else { return nil }
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: 128,
        ]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(src, best, opts as CFDictionary) else { return nil }
        return (image: Image(decorative: cg, scale: 1), pixels: bestWidth)
    }

    /// Sets / clears the original loan amount ("Ursprünglicher Kreditbetrag").
    func setAccountInitialBalance(_ accountId: Int64, cents: Int64?) {
        guard let vault else { return }
        runCore { try vault.setAccountInitialBalance(accountId: accountId, cents: cents) }
        reloadAccounts()
    }

    /// Manual domain from the inspector; nil/empty removes the override.
    func setMerchantDomain(_ merchant: MerchantInfo, _ domain: String?) {
        runCore { try storeMerchantDomain(merchant, domain) }
    }

    /// Like `setMerchantDomain`, but throws instead of showing the main window's alert:
    /// Settings › Händler reports the error in its own pane (#2127).
    func storeMerchantDomain(_ merchant: MerchantInfo, _ domain: String?) throws {
        guard let vault else { return }
        let stored = try vault.setMerchantDomain(merchantKey: merchant.key, domain: domain)
        toast = stored.map {
            // with online logos off, no logo will appear (#422)
            onlineLogos ? String(localized: "Domain für \(merchant.name): \($0) – Logo wird geladen")
                : String(localized: "Domain für \(merchant.name): \($0)")
        } ?? String(localized: "Domain-Zuordnung entfernt")
        logoCache = [:]
        logoVersion += 1
        reloadBookings()
        reloadMerchantStats()
        // Einstellungen › Händler shows the domain too
        merchantSettingsRevision += 1
    }

    static func image(from data: Data) -> Image? {
        #if os(macOS)
        NSImage(data: data).map { Image(nsImage: $0) }
        #else
        UIImage(data: data).map { Image(uiImage: $0) }
        #endif
    }

    func clearLogoCache() {
        guard let vault else { return }
        runCore { _ = try vault.clearLogoCache() }
        logoCache = [:]
        institutionLogoCache = [:]
        toast = String(localized: "Logo-Cache geleert")
    }
}
