pragma Singleton
import QtQuick

// AppModelTypes.swift › SidebarItem.accounts / combining (#3884): several accounts picked together in the
// sidebar (Strg+click adds or removes one, Umschalt+click takes a range, Umschalt+↑/↓ extends it). The
// selection is "accounts:<id>,<id>" with two or more ids, sorted; one account stays "account:<id>".
// Only accounts combine, any other row replaces them.
QtObject {
    id: picking

    /// Where a range starts: the account last chosen with a plain or Strg click.
    property string anchor: ""
    /// Its other end, from which Umschalt+↑/↓ goes on.
    property string lead: ""

    /// The accounts of a selection of one or several accounts, else [].
    function ids(selection) {
        const at = selection.startsWith("accounts:") ? 9 : selection.startsWith("account:") ? 8 : 0
        return at ? selection.slice(at).split(",").map(Number) : []
    }
    /// The selection of these accounts; "" for none.
    function selection(accountIDs) {
        const sorted = accountIDs.filter((id, i) => accountIDs.indexOf(id) === i).sort((a, b) => a - b)
        return sorted.length > 1 ? "accounts:" + sorted.join(",") : sorted.length ? "account:" + sorted[0] : ""
    }
    /// Strg+click on `key`; the last account cannot be taken away.
    function toggled(current, key) {
        if (!key.startsWith("account:")) return key
        const id = Number(key.slice(8)), picked = ids(current)
        return selection(picked.indexOf(id) >= 0 ? picked.filter(x => x !== id) : picked.concat([id])) || current
    }
    /// The accounts from row `from` to row `to` of the visible rows (`keys`, headers between them left out).
    function range(keys, from, to) {
        const a = keys.indexOf(from), b = keys.indexOf(to)
        if (a < 0 || b < 0) return to
        return selection([].concat(...keys.slice(Math.min(a, b), Math.max(a, b) + 1)
            .filter(k => k.startsWith("account:")).map(ids))) || to
    }

    /// `row` if it is visible and picked; a selection made elsewhere (palette, ‹ ›) starts at its first row.
    function startRow(current, keys, row) {
        const picked = ids(current), isPicked = k => k.startsWith("account:") && picked.indexOf(Number(k.slice(8))) >= 0
        return keys.indexOf(row) >= 0 && isPicked(row) ? row : keys.find(isPicked) || ""
    }
    /// A click on row `key`: the selection it makes.
    function clicked(current, key, keys, toggles, extends_) {
        if (!key.startsWith("account:")) { anchor = ""; lead = ""; return key }
        const start = startRow(current, keys, anchor)
        if (extends_ && start !== "") { anchor = start; lead = key; return range(keys, start, key) }
        anchor = key; lead = key
        return toggles ? toggled(current, key) : key
    }
    /// Umschalt+↑/↓: the next account row above or below joins or leaves the range; null = nothing to do.
    function extended(current, keys, delta) {
        anchor = startRow(current, keys, anchor)
        if (anchor === "") return null
        lead = startRow(current, keys, lead)
        for (let i = keys.indexOf(lead) + delta; i >= 0 && i < keys.length; i += delta)
            if (keys[i].startsWith("account:")) { lead = keys[i]; return range(keys, anchor, lead) }
        return null
    }
}
