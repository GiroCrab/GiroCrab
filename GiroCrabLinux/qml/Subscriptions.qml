pragma Singleton
import QtQuick
import QtCore

// „Abos & Verträge“ (GitHub #1787, docs/ABOS_UI.md): SubscriptionModel.swift and
// AppModel+Subscriptions.swift. Recurring expenses and incomes the user marked as subscription or
// contract, plus manual entries. The mark and the contract fields belong to the series (`series_key`);
// everything is one JSON setting `subscriptions.v2` in the vault, no schema step.
QtObject {
    id: subs

    readonly property string settingKey: "subscriptions.v2"
    /// First version: only a note per series.
    readonly property string legacySettingKey: "subscriptions.v1"

    /// `@AppStorage("subscriptions.sort")` / ("subscriptions.grouping") / ("subscriptions.basis") / ("subscriptions.hideEnded")
    property Settings prefs: Settings {
        category: "subscriptions"
        property string sort: "name"
        property string grouping: "rhythm"
        property string basis: "original"
        property bool hideEnded: false
    }

    // MARK: state (AppModel.subscriptionData, subscriptionBookings, selectedSubscriptionID)
    /// { entries: { seriesKey: details }, manual: [ManualSubscription] }
    property var data: ({ entries: {}, manual: [] })
    /// A failed read blocks writing: an unreadable setting must never be replaced by an empty snapshot.
    property bool loaded: false
    /// seriesKey → bookings of the series, newest first (icon, price rise, inspector).
    property var bookings: ({})
    property var selectedID: null
    /// SubscriptionAddSheet is shown.
    property bool showAdd: false
    property int loadGeneration: 0
    /// movedSubscriptionKeys: old key → new key of the entries `reconcile` moved this session.
    property var movedKeys: ({})

    /// resetSubscriptionState: nothing of the previous vault stays (demo ↔ own vault, lock).
    property Connections vaultWatch: Connections {
        target: AppModel
        function onVaultGenerationChanged() {
            subs.loadGeneration++
            subs.loaded = false
            subs.data = { entries: {}, manual: [] }
            subs.bookings = {}
            subs.selectedID = null
            subs.movedKeys = {}
        }
    }

    // MARK: SubscriptionGroup
    readonly property var groups: ["monthly", "quarterly", "halfYearly", "yearly", "custom"]
    function groupOf(interval) {
        return ({ Monthly: "monthly", Quarterly: "quarterly", HalfYearly: "halfYearly", Yearly: "yearly" })[interval] || "custom"
    }
    function groupTitle(g) {
        return ({ monthly: qsTr("Monatlich"), quarterly: qsTr("Vierteljährlich"), halfYearly: qsTr("Halbjährlich"),
                  yearly: qsTr("Jährlich"), custom: qsTr("Individuell") })[g]
    }
    /// "Monat", behind an amount booked once per rhythm.
    function perPeriod(g) {
        return ({ monthly: qsTr("Monat"), quarterly: qsTr("Quartal"), halfYearly: qsTr("Halbjahr"), yearly: qsTr("Jahr"), custom: qsTr("Zahlung") })[g]
    }
    /// Months between two payments (null for fixed days).
    function groupMonths(g) { return ({ monthly: 1, quarterly: 3, halfYearly: 6, yearly: 12 })[g] || null }
    /// RecurrenceInterval.manual: a manual entry with fixed days is booked yearly.
    function manualInterval(g) { return ({ monthly: "Monthly", quarterly: "Quarterly", halfYearly: "HalfYearly" })[g] || "Yearly" }
    function noticeUnitTitle(u) { return ({ days: qsTr("Tage"), weeks: qsTr("Wochen"), months: qsTr("Monate") })[u] }

    // MARK: SubscriptionDetails / SubscriptionStore
    /// Every field optional: nobody knows all of them.
    function details(raw) {
        const d = raw || {}
        return { note: d.note || "", noticeValue: d.noticeValue ?? null, noticeUnit: d.noticeUnit || "months",
                 contractEnd: d.contractEnd ?? null, renewalMonths: d.renewalMonths ?? null, cancelled: !!d.cancelled,
                 cancelledOn: d.cancelledOn ?? null, trialEnd: d.trialEnd ?? null,
                 // identity of the series when it was last seen (reconcile) and its own name (#2026): the Mac
                 // writes them too, a save here must keep them
                 baseKey: d.baseKey ?? null, lastAmountCents: d.lastAmountCents ?? null, accountId: d.accountId ?? null,
                 siblingKeys: Array.isArray(d.siblingKeys) ? d.siblingKeys.slice() : null, name: d.name ?? null }
    }
    /// SubscriptionDetails.displayName: the own name of a detected series when one is set (#2026), else `detected`.
    function displayName(d, detected) { const own = (d.name || "").trim(); return own !== "" ? own : detected }
    /// Only the set fields, keys sorted like JSONEncoder(.sortedKeys) of the Mac.
    function encodeDetails(d) {
        const out = {}
        const set = k => { if (d[k] !== null && d[k] !== undefined) out[k] = d[k] }
        for (const k of ["accountId", "baseKey"]) set(k)
        out.cancelled = !!d.cancelled
        for (const k of ["cancelledOn", "contractEnd", "lastAmountCents", "name"]) set(k)
        out.note = d.note || ""
        if (d.noticeUnit) out.noticeUnit = d.noticeUnit
        for (const k of ["noticeValue", "renewalMonths", "siblingKeys", "trialEnd"]) set(k)
        return out
    }
    function decode(json, legacy) {
        try {
            const v = JSON.parse(json)
            if (v && typeof v === "object") {
                const entries = {}
                for (const k in (v.entries || {})) entries[k] = details(v.entries[k])
                return { entries: entries, manual: (v.manual || []).map(m => Object.assign({}, m, { details: details(m.details) })) }
            }
        } catch (e) {}
        try {
            const notes = JSON.parse(legacy)
            const entries = {}
            for (const k in notes) entries[k] = details({ note: String(notes[k]) })
            return { entries: entries, manual: [] }
        } catch (e) {}
        return { entries: {}, manual: [] }
    }
    function encode(value) {
        const entries = {}
        for (const k of Object.keys(value.entries).sort()) entries[k] = encodeDetails(value.entries[k])
        const manual = value.manual.map(m => {
            const o = { amountCents: m.amountCents, currency: m.currency, details: encodeDetails(m.details), group: m.group,
                        id: m.id, name: m.name, startDate: m.startDate }
            if (m.symbol) o.symbol = m.symbol
            return o
        })
        return JSON.stringify({ entries: entries, manual: manual })
    }

    /// loadSubscriptionData: a failed read keeps what is there and blocks writing.
    function load() {
        if (!AppModel.isUnlocked) return
        try {
            const current = AppModel.core("get_setting", { key: settingKey })
            const legacy = current === null ? AppModel.core("get_setting", { key: legacySettingKey }) : null
            data = decode(current, legacy)
            loaded = true
        } catch (e) {
            loaded = false
            AppModel.errorMessage = AppModel.parseCoreError(e).message
        }
    }
    /// Publishes the new value only after it is stored; false when nothing was written.
    function store(value) {
        if (!loaded) load()
        if (!loaded) return false
        if (!AppModel.run(() => { AppModel.core("set_setting", { key: settingKey, value: encode(value) }); return true })) return false
        data = value
        return true
    }
    function copy() { return { entries: Object.assign({}, data.entries), manual: data.manual.slice() } }

    function isSubscription(s) { return data.entries[s.series_key] !== undefined }
    /// Recurring expenses and incomes that can still be marked.
    readonly property var candidates: AppModel.recurring.filter(s => !isSubscription(s))
    function setMarked(s, marked) {
        if (!loaded) load()
        if (!loaded) return
        const v = copy()
        if (marked) {
            const d = details(v.entries[s.series_key] || null)
            remember(s, d)
            v.entries[s.series_key] = d
        } else delete v.entries[s.series_key]
        if (store(v) && marked) reloadBookings([s.account_id])
    }
    /// false when the change could not be stored (the inspector keeps its draft); an entry that is gone counts as done
    function setDetails(item, d) {
        if (!loaded) load()
        if (!loaded) return false
        const v = copy()
        if (item.series) {
            // reconcile may have moved the entry while the inspector still shows the old key
            const key = currentKey(item.series.series_key, v)
            const current = v.entries[key]
            if (current === undefined) return true
            // the identity is never edited there: the stored one may be newer than the draft
            v.entries[key] = Object.assign({}, d, { baseKey: current.baseKey, lastAmountCents: current.lastAmountCents,
                                                    accountId: current.accountId, siblingKeys: current.siblingKeys })
        } else if (item.manual) {
            const i = v.manual.findIndex(m => m.id === item.manual.id)
            if (i < 0) return true
            v.manual[i] = Object.assign({}, v.manual[i], { details: d })
        } else return true
        return store(v)
    }
    function remember(s, d) {
        d.baseKey = s.base_key
        d.lastAmountCents = s.amount_cents
        d.accountId = s.account_id
        // taken once: a successor of this series (price rise) shows up next to it too, and must stay a candidate
        if (d.siblingKeys === null)
            d.siblingKeys = AppModel.recurring.filter(r => r.base_key === s.base_key && r.series_key !== s.series_key).map(r => r.series_key)
    }
    /// The base key an entry belongs to: stored, else the series key without its amount suffix (`…#1299`).
    function baseKeyOf(key, d) {
        if (d.baseKey) return d.baseKey
        const m = /#-?\d+$/.exec(key)
        return m ? key.slice(0, m.index) : key
    }
    /// The amount a series key carries (the core writes it without a sign); null for keys without one.
    function amountOf(key) { const m = /#-?\d+$/.exec(key); return m ? parseInt(m[0].slice(1), 10) : null }
    /// Unmarked series that are a known sibling under a new key (its price changed too): their amount is at least
    /// as near to that vanished sibling as to the entry's own. They must stay excluded like the sibling itself.
    function renamedSiblings(d, base, value) {
        const own = d.lastAmountCents, known = d.siblingKeys
        if (own === null || known === null) return []
        const live = new Set(AppModel.recurring.map(s => s.series_key))
        const gone = known.filter(k => !live.has(k)).map(amountOf).filter(a => a !== null)
        const mag = x => Math.abs(x)
        return AppModel.recurring.filter(s => s.base_key === base && value.entries[s.series_key] === undefined
            && known.indexOf(s.series_key) < 0 && (d.accountId === null || d.accountId === s.account_id)
            // magnitudes: the keys carry no sign, the amounts of expenses are negative
            && gone.some(g => mag(mag(s.amount_cents) - mag(g)) <= mag(mag(s.amount_cents) - mag(own)))).map(s => s.series_key)
    }
    /// reconcileSubscriptionKeys: the series key follows the typical amount, so a price rise gives a marked series
    /// a new key and the entry would drop out with its contract fields. An entry whose key is gone moves to the
    /// series with the same base key when that is unambiguous: one unmarked candidate within half of the last
    /// known amount, no marked series in that window, claimed by no other entry. Keeps the identity of the live
    /// entries current. Only what is visible now: `recurring` covers the selected accounts. The bookings are not
    /// reloaded here: both callers reload every account right after (the Mac schedules one coalesced reload).
    function reconcile() {
        const recurring = AppModel.recurring
        if (!loaded || !recurring.length) return
        const v = copy()
        const live = new Set(recurring.map(s => s.series_key))
        // all claims first, then the moves: which entry wins never depends on the order of the keys
        const claims = {}
        for (const key in data.entries) {
            if (live.has(key)) continue
            const d = data.entries[key]
            const base = baseKeyOf(key, d)
            const excluded = (d.siblingKeys || []).concat(renamedSiblings(d, base, data))
            // never by payee alone: the amount stays within half of the last known one (12.99 → 14.99 € is a price
            // rise, 12.99 → 2.99 € another contract)
            const last = d.lastAmountCents
            if (last === null) continue
            claims[key] = recurring.filter(s => s.base_key === base && excluded.indexOf(s.series_key) < 0
                && (d.accountId === null || d.accountId === s.account_id) && Math.abs(s.amount_cents - last) * 2 <= Math.abs(last))
        }
        const claimed = {}
        for (const key in claims) for (const s of claims[key]) claimed[s.series_key] = (claimed[s.series_key] || 0) + 1
        const moves = {}
        for (const key in claims) {
            // one candidate claimed by no other entry; a marked series in the window makes it unclear too
            const near = claims[key]
            if (near.length !== 1) continue
            const target = near[0]
            if (claimed[target.series_key] !== 1 || v.entries[target.series_key] !== undefined || v.entries[key] === undefined) continue
            const moved = details(v.entries[key])
            // earlier siblings stay excluded, also those not visible right now; the current ones are added
            const history = moved.siblingKeys || []
            moved.siblingKeys = null
            remember(target, moved)
            moved.siblingKeys = history.concat(moved.siblingKeys.filter(k => history.indexOf(k) < 0))
            delete v.entries[key]
            v.entries[target.series_key] = moved
            moves[key] = target.series_key
        }
        for (const s of recurring) {
            if (v.entries[s.series_key] === undefined) continue
            const d = details(v.entries[s.series_key])
            remember(s, d)
            const renamed = renamedSiblings(d, s.base_key, v)
            if (renamed.length) d.siblingKeys = d.siblingKeys.concat(renamed)
            v.entries[s.series_key] = d
        }
        if (encode(v) === encode(data)) return
        if (!store(v)) return
        // only once stored: a failed write keeps the old keys, so the selection stays on them too
        movedKeys = Object.assign({}, movedKeys, moves)
        if (selectedID !== null && moves[selectedID] !== undefined) selectedID = moves[selectedID]
    }
    /// currentSubscriptionKey: where an entry is stored now (a text edit is saved after a pause).
    function currentKey(key, value) {
        const seen = {}
        while (value.entries[key] === undefined && movedKeys[key] !== undefined && !seen[key]) { seen[key] = true; key = movedKeys[key] }
        return key
    }
    /// changeSubscriptionRhythm: like the recurring list; a new rhythm can give the series another key.
    function changeRhythm(s, interval) {
        pendingCarry = s
        AppModel.markRecurring({ id: s.last_booking_id }, interval)
    }
    /// The series whose rhythm was changed: its mark and fields follow it once the series are reloaded.
    property var pendingCarry: null
    property Connections carryWatch: Connections {
        target: AppModel
        enabled: subs.pendingCarry !== null
        function onRecurringChanged() { const old = subs.pendingCarry; subs.pendingCarry = null; subs.carry(old) }
    }
    /// carrySubscription: the same payee (base key); among several contracts the nearest amount is the same one.
    function carry(old) {
        if (!loaded || data.entries[old.series_key] === undefined) return
        const same = AppModel.recurring.filter(s => s.base_key === old.base_key)
        if (!same.length) return
        const now = same.reduce((a, b) => Math.abs(b.amount_cents - old.amount_cents) < Math.abs(a.amount_cents - old.amount_cents) ? b : a)
        if (now.series_key === old.series_key) return
        const v = copy()
        // two contracts merged into one series: the old entry stays (not shown, its fields are not lost)
        if (v.entries[now.series_key] === undefined) {
            v.entries[now.series_key] = v.entries[old.series_key]
            delete v.entries[old.series_key]
        }
        store(v)
        if (selectedID === old.series_key) selectedID = now.series_key
        reloadBookings([now.account_id])
    }
    /// `amountCents` carries the sign: negative is an expense, positive an income.
    function addManual(name, amountCents, group, currency, startDate, symbol, d) {
        if (!loaded) load()
        if (!loaded) return false
        const v = copy()
        v.manual.push({ id: uuid(), name: name, amountCents: amountCents, group: groups.indexOf(group), currency: currency,
                        startDate: startDate, symbol: symbol || null, details: d || details(null) })
        return store(v)
    }
    function updateManual(m) {
        if (!loaded) load()
        if (!loaded) return false
        const v = copy()
        const i = v.manual.findIndex(x => x.id === m.id)
        if (i < 0) return true
        v.manual[i] = m
        return store(v)
    }
    function removeManual(id) {
        if (!loaded) load()
        if (!loaded) return
        const v = copy()
        v.manual = v.manual.filter(m => m.id !== id)
        store(v)
    }
    function uuid() {
        const h = n => Array.from({ length: n }, () => Math.floor(Math.random() * 16).toString(16)).join("").toUpperCase()
        return h(8) + "-" + h(4) + "-4" + h(3) + "-" + "89AB"[Math.floor(Math.random() * 4)] + h(3) + "-" + h(12)
    }

    /// seedDemoSubscriptions: the demo vault only, the first time the view opens.
    function seedDemo() {
        if (!AppModel.isDemo || !loaded || Object.keys(data.entries).length || data.manual.length) return
        const v = { entries: {}, manual: [] }
        const day = n => Fmt.iso(new Date(Date.now() + n * 86400000))
        for (const s of AppModel.recurring.filter(s => s.amount_cents > 0).slice(0, 1)) v.entries[s.series_key] = details(null)
        AppModel.recurring.filter(s => s.amount_cents < 0).slice(0, 6).forEach((s, i) => {
            const d = details(null)
            if (i === 0) { d.noticeValue = 1; d.noticeUnit = "months"; d.contractEnd = day(50); d.renewalMonths = 12 }
            if (i === 1) { d.cancelled = true; d.note = "Zum Jahresende gekündigt" }
            if (i === 2) d.note = "Familientarif"
            v.entries[s.series_key] = d
        })
        const gym = details({ noticeValue: 3, noticeUnit: "weeks", contractEnd: day(140), renewalMonths: 6 })
        v.manual = [{ id: uuid(), name: "Fitnessstudio", amountCents: -8970, group: 1, currency: "EUR", startDate: "2026-01-10", symbol: null, details: gym },
                    { id: uuid(), name: "Haftpflichtversicherung", amountCents: -7480, group: 3, currency: "EUR", startDate: "2026-03-01", symbol: null, details: details(null) }]
        if (store(v) && items.length) selectedID = items[0].id
    }

    // MARK: SubscriptionMath
    function paymentsPerYear(interval, customCount) {
        return ({ Monthly: 12, Quarterly: 4, HalfYearly: 2, Yearly: 1 })[interval] || Math.max(customCount, 1)
    }
    function yearlyCents(amount, interval, customCount) { return amount * paymentsPerYear(interval, customCount) }
    /// A yearly amount for a period of `months` months, rounded to the nearest cent (Swift integer division).
    function centsFor(yearly, months) {
        const scaled = yearly * months
        return Math.trunc((scaled + (scaled < 0 ? -6 : 6)) / 12)
    }

    // MARK: SubscriptionContract
    function today() { const d = new Date(); d.setHours(0, 0, 0, 0); return d }
    /// Calendar.date(byAdding: .month): the day is clamped to the end of a shorter month.
    function addMonths(date, n) {
        const d = new Date(date.getFullYear(), date.getMonth() + n, 1)
        const last = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate()
        d.setDate(Math.min(date.getDate(), last))
        return d
    }
    function addDays(date, n) { const d = new Date(date); d.setDate(d.getDate() + n); return d }
    function daysBetween(a, b) { return Math.round((b - a) / 86400000) }
    function deadline(end, d) {
        const n = d.noticeValue
        if (!n || n <= 0) return null
        return d.noticeUnit === "days" ? addDays(end, -n) : d.noticeUnit === "weeks" ? addDays(end, -7 * n) : addMonths(end, -n)
    }
    /// A cancelled contract keeps its end (unless cancelled after the deadline: then it runs another term).
    /// Otherwise, with a renewal period, the term rolls forward while it is over or its deadline has passed;
    /// without one, a past end means the contract has run out.
    function status(d, todayDate) {
        let end = d.contractEnd ? Fmt.date(d.contractEnd) : null
        if (!end) return null
        const now = todayDate || today()
        if (d.cancelled) {
            let missed = null
            const on = d.cancelledOn ? Fmt.date(d.cancelledOn) : null
            if (on && d.renewalMonths > 0) {
                for (let n = 0; n < 1200; n++) {
                    const dl = deadline(end, d)
                    if (!dl || !(dl < on)) break
                    missed = missed || dl
                    end = addMonths(end, d.renewalMonths)
                }
            }
            const dl = deadline(end, d)
            return { end: end, deadline: dl, daysToDeadline: dl ? daysBetween(now, dl) : null, daysToEnd: daysBetween(now, end),
                     expired: false, deadlinePassed: false, ended: end < now, missedDeadline: missed }
        }
        let expired = false
        if (d.renewalMonths > 0) {
            for (let n = 0; n < 1200; n++) {
                const dl = deadline(end, d)
                if (!(end < now || (dl !== null && dl < now))) break
                end = addMonths(end, d.renewalMonths)
            }
        } else if (end < now) expired = true
        const dl = deadline(end, d)
        const toDeadline = dl ? daysBetween(now, dl) : null
        return { end: end, deadline: dl, daysToDeadline: toDeadline, daysToEnd: daysBetween(now, end),
                 expired: expired, deadlinePassed: (toDeadline ?? 0) < 0, ended: false, missedDeadline: null }
    }
    /// The next payment on or after today for a payment `anchor` and a rhythm in months.
    function nextPayment(anchor, months, todayDate) {
        const start = months > 0 && anchor ? Fmt.date(anchor) : null
        if (!start) return null
        const now = todayDate || today()
        let next = start
        for (let i = months; next < now && i <= 2400; i += months) next = addMonths(start, i)
        return Fmt.iso(next)
    }

    // MARK: SubscriptionAmountBasis
    readonly property var bases: ["original", "monthly", "quarterly", "halfYearly", "yearly"]
    function basisTitle(b) {
        return ({ original: qsTr("Original (eigener Turnus)"), monthly: qsTr("Pro Monat"), quarterly: qsTr("Pro Quartal"),
                  halfYearly: qsTr("Pro Halbjahr"), yearly: qsTr("Pro Jahr") })[b]
    }
    function basisShortTitle(b) {
        return ({ original: qsTr("Original"), monthly: qsTr("€ / Monat"), quarterly: qsTr("€ / Quartal"),
                  halfYearly: qsTr("€ / Halbjahr"), yearly: qsTr("€ / Jahr") })[b]
    }
    function basisMonths(b) { return ({ monthly: 1, quarterly: 3, halfYearly: 6, yearly: 12 })[b] || null }
    function basisPeriod(b) { return ({ monthly: qsTr("Monat"), quarterly: qsTr("Quartal"), halfYearly: qsTr("Halbjahr"), yearly: qsTr("Jahr") })[b] || null }

    // MARK: SubscriptionItem
    function makeItem(o) {
        const it = Object.assign({}, o)
        it.isManual = !!o.manual
        it.isIncome = o.amountCents > 0
        it.yearlyCents = yearlyCents(o.amountCents, o.interval, o.customCount)
        it.monthlyCents = centsFor(it.yearlyCents, 1)
        // effectiveDetails: without a contract end the next payment stands in for it (renewing by the rhythm)
        const e = Object.assign({}, o.details)
        if (e.cancelled && e.renewalMonths === null) e.renewalMonths = groupMonths(o.group)
        if (e.contractEnd === null && e.noticeValue !== null && o.nextDue) {
            e.contractEnd = o.nextDue
            if (e.renewalMonths === null) e.renewalMonths = groupMonths(o.group)
        }
        it.status = status(e)
        it.isEnded = o.details.cancelled && (it.status ? it.status.ended : true)
        it.isActive = !it.isEnded
        it.attention = it.isEnded ? "ended" : o.details.cancelled ? "cancelledRunning"
            : it.status && it.status.daysToDeadline !== null && it.status.daysToDeadline >= 0 && it.status.daysToDeadline <= 30 ? "deadlineSoon" : "none"
        const trial = o.details.trialEnd ? Fmt.date(o.details.trialEnd) : null
        it.trialEndDate = trial && trial >= today() ? trial : null
        it.cancelledInTime = o.details.cancelled && it.status && o.details.cancelledOn && it.status.deadline ? it.status.missedDeadline === null : null
        return it
    }
    /// The amount in the chosen basis (the own rhythm for „Original“).
    function cents(item, basis) { const m = basisMonths(basis); return m ? centsFor(item.yearlyCents, m) : item.amountCents }
    function period(item, basis) { return basisPeriod(basis) || perPeriod(item.group) }

    function accountCurrency(id) { const a = AppModel.allAccounts.find(x => x.id === id); return a ? a.currency || "EUR" : "EUR" }
    /// subscriptionItems: marked series that are still detected, plus the manual entries.
    readonly property var items: {
        const out = AppModel.recurring.filter(s => data.entries[s.series_key] !== undefined).map(s => makeItem({
            id: s.series_key, name: displayName(data.entries[s.series_key], s.name), amountCents: s.amount_cents, group: groupOf(s.interval), interval: s.interval,
            customCount: s.custom_dates.length, currency: accountCurrency(s.account_id), accountId: s.account_id,
            categorySymbol: s.category_symbol, nextDue: s.next_due, lastDate: s.last_date, series: s, manual: null,
            details: data.entries[s.series_key] }))
        for (const m of data.manual) {
            const g = groups[m.group] || "monthly"
            out.push(makeItem({ id: "manual:" + m.id, name: m.name, amountCents: m.amountCents, group: g, interval: manualInterval(g),
                                customCount: 0, currency: m.currency, accountId: null, categorySymbol: m.symbol || "",
                                nextDue: groupMonths(g) ? nextPayment(m.startDate, groupMonths(g)) : null, lastDate: null,
                                series: null, manual: m, details: m.details }))
        }
        return out
    }
    readonly property var selected: items.find(i => i.id === selectedID) || null

    // MARK: sort, filters
    function sortTitle(s) {
        return ({ name: qsTr("Name"), yearlyAmount: qsTr("Betrag pro Jahr"), nextPayment: qsTr("Nächste Zahlung"), deadline: qsTr("Kündigungsfrist") })[s]
    }
    function sorted(list, sort) {
        const byName = (a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" })
        const optional = (x, y, a, b) => x !== null && y !== null ? (x < y ? -1 : x > y ? 1 : byName(a, b))
                                        : x !== null ? -1 : y !== null ? 1 : byName(a, b)
        return list.slice().sort((a, b) => {
            switch (sort) {
            case "yearlyAmount": {
                // currencies are never compared: the amounts of one currency decide, EUR first
                if (a.currency !== b.currency) return a.currency === "EUR" ? -1 : b.currency === "EUR" ? 1 : (a.currency < b.currency ? -1 : 1)
                const x = Math.abs(a.yearlyCents), y = Math.abs(b.yearlyCents)
                return x !== y ? y - x : byName(a, b)
            }
            case "nextPayment": return optional(a.nextDue, b.nextDue, a, b)
            case "deadline": {
                // soonest deadline first; open deadlines and cancelled contracts last
                const key = i => i.details.cancelled || !i.status || !i.status.deadline ? null : i.status.deadline.getTime()
                return optional(key(a), key(b), a, b)
            }
            default: return byName(a, b)
            }
        })
    }
    function statusTitle(s) {
        return ({ all: qsTr("Alle"), active: qsTr("Aktiv"), inactive: qsTr("Inaktiv"), cancelled: qsTr("Gekündigt"), deadlineSoon: qsTr("Frist in 30 Tagen") })[s]
    }
    function statusMatches(s, i) {
        return s === "active" ? i.isActive : s === "inactive" ? i.isEnded : s === "cancelled" ? i.details.cancelled
             : s === "deadlineSoon" ? i.attention === "deadlineSoon" : true
    }
    function kindTitle(k) { return ({ all: qsTr("Ausgaben und Einnahmen"), expenses: qsTr("Ausgaben"), income: qsTr("Einnahmen") })[k] }
    function kindMatches(k, i) { return k === "expenses" ? !i.isIncome : k === "income" ? i.isIncome : true }
    function groupingTitle(g) { return ({ rhythm: qsTr("Nach Turnus"), activity: qsTr("Aktiv / Inaktiv"), none: qsTr("Nicht gruppieren") })[g] }

    /// Totals per currency (#569: never one sum across currencies), EUR first.
    function totals(list, centsOf) {
        const sums = {}
        for (const i of list) sums[i.currency] = (sums[i.currency] || 0) + centsOf(i)
        return Object.keys(sums).sort((a, b) => (a === "EUR" ? "" : a) < (b === "EUR" ? "" : b) ? -1 : 1)
            .map(c => ({ currency: c, cents: sums[c] }))
    }
    function joined(sums) { return sums.map(s => Fmt.money(s.cents, s.currency)).join(" + ") }

    /// SubscriptionPriceChange.detect: the newest payment is higher than the two before, which were the same.
    function priceChange(item) {
        const a = (bookings[item.id] || []).map(b => b.amount_cents)
        return a.length >= 3 && a[1] === a[2] && Math.abs(a[0]) > Math.abs(a[1]) ? { old: a[1], new: a[0] } : null
    }

    // MARK: bookings of the marked series
    /// Whether `b` belongs to the series (same rule as recurringSeries(for:)).
    function belongs(b, s) {
        return b.recurrence_key === s.base_key && (!s.amount_specific || Math.abs(b.amount_cents - s.amount_cents) * 100 <= Math.abs(s.amount_cents) * 15)
    }
    /// A one-off with the same payee (factor 4 away from the typical amount) is not part of the series.
    function seriesBookings(all, s) {
        const typical = Math.max(Math.abs(s.amount_cents), 1)
        return all.filter(b => belongs(b, s) && Math.abs(b.amount_cents) * 4 >= typical && Math.abs(b.amount_cents) <= typical * 4)
    }
    /// reloadSubscriptionBookings: one query per account on a worker thread (the core enriches every row),
    /// four years, at most 5000 bookings per account. `only`: these accounts, the others keep what they have.
    function reloadBookings(only) {
        const allMarked = AppModel.recurring.filter(s => data.entries[s.series_key] !== undefined)
        if (!allMarked.length) { bookings = {}; return }
        const marked = only ? allMarked.filter(s => only.indexOf(s.account_id) >= 0) : allMarked
        const accounts = [...new Set(marked.map(s => s.account_id))]
        const from = new Date(); from.setFullYear(from.getFullYear() - 4)
        const generation = ++loadGeneration
        const live = allMarked.map(s => s.series_key)
        const result = {}
        let open = accounts.length
        const done = () => {
            if (--open > 0 || generation !== loadGeneration) return
            const base = {}
            if (only) for (const k in bookings) if (live.indexOf(k) >= 0) base[k] = bookings[k]
            bookings = Object.assign(base, result)
        }
        for (const account of accounts) {
            const filter = { account_ids: [account], category_id: null, include_subcategories: true, uncategorized_only: false,
                             search: null, date_from: Fmt.iso(from), date_to: null, limit: 5000, offset: 0, scope: "All",
                             merchant_key: null, direction: "All", checked: null, whole_days: false }
            AppModel.coreAsync("list_transactions", { filter: filter }, page => {
                const rows = page.transactions.slice().sort((a, b) => a.booking_date < b.booking_date ? 1 : a.booking_date > b.booking_date ? -1 : 0)
                for (const s of marked.filter(s => s.account_id === account)) result[s.series_key] = seriesBookings(rows, s)
                done()
            }, err => { AppModel.errorMessage = AppModel.parseCoreError(err).message; done() })
        }
    }
    /// The view is shown: the series arrive on a worker thread, the demo entries and bookings follow them.
    property bool active: false
    property Connections recurringWatch: Connections {
        target: AppModel
        enabled: subs.active
        function onRecurringChanged() { subs.reconcile(); subs.seedDemo(); subs.reloadBookings(null) }
    }
    /// SubscriptionsView.task: series, data, demo entries, bookings.
    function open() {
        active = true
        load()
        AppModel.refreshRecurring()
        reconcile()
        seedDemo()
        reloadBookings(null)
    }
}
