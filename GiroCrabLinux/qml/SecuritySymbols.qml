pragma Singleton
import QtQuick

// AppModel+SecuritySymbols.swift (#3694): the ticker symbol stored per ISIN. Kept apart from the
// holdings, so a bank fetch never touches it. „Ermitteln“ of the Mac app is missing here: the core
// does not offer that search to the Linux app, the symbol is typed by hand.
QtObject {
    id: store
    /// Counts the saves of the sheet; another vault reads again by itself.
    property int version: 0
    /// { ISIN: symbol } of the open vault, empty while locked or when the read fails.
    readonly property var symbols: {
        void AppModel.vaultGeneration; void version
        return AppModel.isUnlocked ? AppModel.coreOrNull("security_symbols") || {} : {}
    }
    /// The symbol stored for a holding's ISIN, however the bank wrote the ISIN; "" without one.
    function ticker(isin) {
        const key = String(isin || "").trim().toUpperCase()
        return Object.prototype.hasOwnProperty.call(symbols, key) ? symbols[key] : ""
    }
    /// The ISIN a ticker symbol can be kept for: a security (key `isin:…`), not a Sachwert or a
    /// directly held coin (some banks give one an ISIN of their own); "" for the others.
    function isinOf(c) {
        if (!c || (c.asset_class === "crypto" && c.instrument === "direct")) return ""
        const key = c.security_key || ""
        return key.startsWith("isin:") ? key.slice(5) : ""
    }
    /// Stores the typed symbol, "" removes it. Throws the core's reason (it validates the form).
    function save(isin, symbol) {
        AppModel.core("set_security_symbol", { isin: isin, symbol: symbol })
        version++
    }
}
