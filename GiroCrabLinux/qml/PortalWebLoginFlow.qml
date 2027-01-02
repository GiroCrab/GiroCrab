import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs
import QtCore

// PortalUI.swift › PortalWebSheet (American Express, Amazon Visa): the user signs in to
// the card portal; the portal's own JSON responses (captured by the traffic hook) or the
// visible booking table are handed to the core (`import_portal_capture`). Recognised
// bookings are counted live; the import starts by itself once the count is stable.
// Amex (#243): every card of the switcher is opened once; each response carries a short hash
// of its card token, so each card gets its own account (`import_portal_capture_cards`).
// Unlike the Mac, a login stored in the vault is not typed into the sign-in form: the user
// signs in in the window themselves.
WebLoginFlow {
    id: flow
    title: connection ? qsTr("%1 – Direkt-Login").arg(AppModel.masking(connection.display_name)) : ""
    captureTraffic: true
    badgeText: qsTr("Erkannte Umsätze: %1").arg(recognized)
    badgeSymbol: recognized > 0 ? "checkmark.circle.fill" : "circle.dashed"
    badgeColor: recognized > 0 ? Theme.inflow : Theme.secondary
    busy: importing
    info: {
        if (browser.blockedHost !== "")
            return qsTr("Unsichere Seite blockiert (%1) – nur HTTPS-Seiten werden geöffnet.").arg(browser.blockedHost)
        if (browser.onLoginPage) return qsTr("Melden Sie sich wie gewohnt an (Benutzername, Passwort, 2FA) und öffnen Sie die Umsatzübersicht.")
        if (openHolds.length > 0 && importedCount > 0)
            return qsTr("%1 Umsätze übernommen. %2 vorgemerkte Umsätze sind nicht mehr offen, ihre Buchung wurde aber noch nicht gefunden. Öffnen Sie im Portal den vorherigen Abrechnungszeitraum.").arg(importedCount).arg(openHolds.length)
        if (openHolds.length > 0)
            return qsTr("%1 vorgemerkte Umsätze sind nicht mehr offen, ihre Buchung wurde aber noch nicht gefunden. Öffnen Sie im Portal den vorherigen Abrechnungszeitraum.").arg(openHolds.length)
        if (holdsToCheck > 0)
            return qsTr("%1 vorgemerkte Umsätze sind nicht mehr offen. „Umsätze übernehmen“ gleicht sie mit den Buchungen ab – liegt eine Buchung in einem früheren Abrechnungszeitraum, öffnen Sie diesen vorher im Portal.").arg(holdsToCheck)
        if (browsingHistory)
            return qsTr("Öffnen Sie im Portal frühere Abrechnungszeiträume. „Umsätze übernehmen“ übernimmt alle erkannten Umsätze und schließt das Fenster.")
        if (importedCount > 0 && olderOffered)
            return qsTr("%1 Umsätze übernommen. Für ältere Umsätze im Portal „Umsätze anzeigen“ wählen und den SMS-Code bestätigen – die Übernahme läuft danach automatisch weiter.").arg(importedCount)
        if (loadingCard !== "") return qsTr("Umsätze der Karte „%1“ werden geladen …").arg(loadingCard)
        if (importedCount > 0) return qsTr("%1 Umsätze übernommen – weitere werden geladen …").arg(importedCount)
        if (recognized === 0) return qsTr("Angemeldet – öffnen Sie die Umsatzübersicht, damit das Portal die Buchungen lädt.")
        return qsTr("%1 Umsätze erkannt – Übernahme startet automatisch, sobald die Seite fertig geladen ist.").arg(recognized)
    }

    readonly property string kind: connection ? connection.connector : ""
    property var bodies: []
    property var seenPaths: []
    property int recognized: 0
    property real lastChange: Date.now()
    property int lastSeenCount: 0
    /// Bookings stored so far while the sheet stays open for older history.
    property int importedCount: 0
    /// The portal offers older history ("Umsätze anzeigen" + SMS code).
    property bool olderOffered: false
    /// The booking list was opened after sign-in (only once, so the user may browse freely).
    property bool openedTransactions: false
    /// Labels logged once at the end of the list (to adapt to portal changes).
    property bool loggedLabels: false
    property bool importing: false
    property bool ticking: false
    property bool finished: false
    /// ConnectorKind.portalHasBillingPeriods (#629): the portal shows one billing period at a
    /// time; older ones are picked in the portal itself while the sheet stays open.
    readonly property bool hasBillingPeriods: kind === "AmericanExpress"
    /// The user browses older billing periods: no automatic import, the blue button imports
    /// everything recognised and closes. Bookings are only stored on closing.
    property bool browsingHistory: false
    /// Pending charges no longer open whose posting is not among the captured pages ([PortalHold]).
    property var openHolds: []
    /// Stored pending charges the portal no longer lists, found before importing: they are
    /// matched on the blue button, so the automatic import (which closes) stays off.
    property int holdsToCheck: 0

    // MARK: statement PDFs (#1925), PortalBrowser.statementList / AppModel.importPortalStatementPDFs
    /// Card portals whose statement PDFs are downloaded in the signed-in page.
    readonly property bool loadsStatements: kind === "AmericanExpress" || kind === "AmazonVisa"
    /// Amex: the latest statement list (`documents/info/statements`) and the card key of its
    /// request; Amazon Visa: the last captured response that is a readable statement list and
    /// whose URL names a statement ({ body, url, card }). The URL is kept because the Visa list
    /// names its PDFs only by document id: their requests go to the same API host. In memory
    /// only, for the download while the session is open.
    property var statementList: null
    property bool loadingStatements: false
    /// „Alle Kontoauszüge laden“ was used: the automatic import keeps the window open.
    property bool statementsLoadedByHand: false
    /// `refund_vault_identity` when the statement download started.
    property string statementVault: ""
    /// The login has an account the statements can go to (a new connection has none before its
    /// first import).
    readonly property bool hasStatementAccount: { void AppModel.allAccounts
        return connection !== null && AppModel.allAccounts.some(a => a.connection_id === connection.id && !a.archived_unix) }
    /// Callers waiting for the download that runs (closing never cuts it off).
    property var statementWaiters: []

    // MARK: Amex cards (#243), PortalBrowser.bodyCards / cards / listCard, PortalWebSheet.cardQueue
    /// Card of each body (`cardKey`, "" = unknown), parallel to `bodies`.
    property var bodyCards: []
    /// Labels of the card keys seen so far ([PortalCard]).
    property var cards: []
    /// Card of the latest booking-list response: the card the portal shows.
    property string listCard: ""
    /// The card the portal is being switched to, and the card shown before the switch.
    property var expectedCard: null
    /// When the switch to `expectedCard` began: the round waits for its bookings, at most
    /// `cardResponseLimit` ms, so a late answer is never stored under the next card's name.
    property real expectedSince: 0
    readonly property int cardResponseLimit: 20000
    /// The card whose answer did not come in time: the round ends there, so a late answer can
    /// only belong to this card and is stored under its name, never under another card.
    property var lateCard: null
    /// Cards that could not be opened (selection refused or no answer in time): the round
    /// says so at its end instead of leaving them out silently.
    property var failedCards: []
    /// Cards of the switcher still to open; null until the switcher was read.
    property var cardQueue: null
    /// The card the portal is switching to right now ("" = none).
    property string loadingCard: ""
    /// PortalWebSheet.cardsSince: when the card round began waiting, for its time limit (#1010).
    property real cardsSince: 0
    /// Not every card of the switcher has been opened yet: importing now would take only the
    /// cards loaded so far and close the sheet, so it waits.
    readonly property bool cardsPending: kind === "AmericanExpress" && (cardQueue === null || cardQueue.length > 0 || loadingCard !== "")
    // GiroCrab switches the cards itself: the page stays hidden meanwhile, so nobody clicks
    // into it or imports a half-loaded card.
    covering: cardsPending && recognized > 0 && !browser.onLoginPage
    cover: Component {
        Rectangle {
            color: Theme.canvas
            ColumnLayout {
                anchors.centerIn: parent
                spacing: 12
                BusyIndicator { running: true; Layout.alignment: Qt.AlignHCenter }
                Text { text: qsTr("Karten werden geladen …"); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text
                       Layout.alignment: Qt.AlignHCenter }
                Text { visible: flow.loadingCard !== ""; text: flow.loadingCard; font.pixelSize: Theme.callout; color: Theme.secondary
                       Layout.alignment: Qt.AlignHCenter }
            }
        }
    }
    /// The portal's booking list (not balances or summaries).
    function isBookingList(url) {
        const u = browser.urlParts(url)
        return (u ? u.pathname : url).toLowerCase().endsWith("/transactions")
    }
    /// Names the card the booking list shows now.
    function labelCurrentCard(name, number) {
        if (listCard === "" || cards.some(c => c.key === listCard)) return
        cards = cards.concat([{ key: listCard, name: name, number: number }])
    }
    /// Shared part of the switcher scripts: `sw` is the switcher button ("-12345"),
    /// `entries()` lists `[button, name, digits]` of the open menu.
    readonly property string amexSwitcherJS: `var vis = function(e) { var r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
var txt = function(e) { return (e.innerText || '').trim().replace(/\\s+/g, ' '); };
var buttons = function() { return Array.prototype.filter.call(document.querySelectorAll('button'), vis); };
var sw = buttons().find(function(b) { return /^-[0-9]{4,5}$/.test(txt(b)); });
var entries = function() { return buttons().map(function(b) {
  var m = /^(.+?)\\s*•+\\s*([0-9]{4,5})$/.exec(txt(b)); return m ? [b, m[1], m[2]] : null; }).filter(Boolean); };
`
    /// PortalBrowser.amexCards: opens the Amex card switcher, reads its entries and closes it again.
    readonly property string amexCardsJS: amexSwitcherJS + `if (!sw) return JSON.stringify({current: '', cards: []});
var current = txt(sw).replace(/[^0-9]/g, '');
sw.click(); await new Promise(function(r) { setTimeout(r, 800); });
var seen = {}, cards = [];
entries().forEach(function(m) { if (!seen[m[2]]) { seen[m[2]] = 1; cards.push({name: m[1].trim(), number: m[2]}); } });
sw.click();
return JSON.stringify({current: current, cards: cards});`
    /// PortalBrowser.selectAmexCard: switches the portal to the card with these last digits.
    readonly property string selectAmexCardJS: amexSwitcherJS + `if (!sw) return false;
sw.click(); await new Promise(function(r) { setTimeout(r, 800); });
var hit = entries().find(function(m) { return m[2] === number; });
if (!hit) { sw.click(); return false; }
hit[0].click();
return true;`
    function amexCards(done) {
        browser.runAsync(amexCardsJS, {}, browser.mainWorld).then(s => {
            let list = { current: "", cards: [] }
            try { list = Object.assign(list, JSON.parse(s)) } catch (e) {}
            done(list)
        }, () => done({ current: "", cards: [] }))
    }
    /// `done(true)` once the portal took the selection, `done(false)` if it refused it.
    function selectAmexCard(name, number, done) {
        expectedCard = { name: name, number: number, previous: listCard }
        expectedSince = Date.now()
        browser.runAsync(selectAmexCardJS, { number: number }, browser.mainWorld).then(ok => {
            if (ok !== true) expectedCard = null
            done(ok === true)
        }, () => { expectedCard = null; done(false) })
    }
    /// PortalWebSheet.openNextCard: switches the portal to the next card not seen yet.
    /// `done(true)` while switching (the caller waits for its bookings), `done(false)` once
    /// every card was opened.
    function openNextCard(done) {
        const next = () => {
            if (!cardQueue || !cardQueue.length) {
                loadingCard = ""
                if (failedCards.length) {
                    console.info("portal cards: " + failedCards.length + " not opened")
                    AppModel.toast = qsTr("Nicht alle Karten ließen sich öffnen – übernommen werden die bisher geladenen Karten.")
                    failedCards = []
                }
                done(false)
                return
            }
            const card = cardQueue[0]
            cardQueue = cardQueue.slice(1)
            loadingCard = card.name
            // a card the portal does not select is noted and skipped, not waited for
            selectAmexCard(card.name, card.number, ok => {
                if (ok) { done(true); return }
                failedCards = failedCards.concat([card.name])
                next()
            })
        }
        if (cardQueue !== null) { next(); return }
        failedCards = []
        amexCards(list => {
            let queue = list.cards
            const current = list.cards.find(c => c.number === list.current)
            if (current) {
                labelCurrentCard(current.name, current.number)
                queue = queue.filter(c => c.number !== current.number)
            }
            // A single card: nothing to switch to. Without a card key on the booking list
            // the cards could not be told apart, and switching would mix their bookings.
            cardQueue = list.cards.length > 1 && listCard !== "" ? queue : []
            console.info("portal cards: " + list.cards.length)
            next()
        })
    }

    // Billing-period portals: the first sync of a connection offers the older periods.
    Component.onCompleted: if (hasBillingPeriods && !portalDefaults.value(historyOfferedKey, false)) browsingHistory = true

    /// The older history (SMS code) is offered once per connection; later syncs close on their own.
    Settings { id: portalDefaults; category: "portal" }
    readonly property string historyOfferedKey: connection ? "historyOffered." + connection.id : ""

    /// URL paths that may carry bookings/balances; other JSON (config, i18n, tracking)
    /// is only kept as a path.
    readonly property var relevantURLWords: ["transaction", "activity", "balance", "account", "statement", "card", "umsa", "booking",
                                             "posting", "movement", "movimiento", "operation", "history", "contract", "product", "position"]
    /// Customer profile / login endpoints: never handed to the parser.
    readonly property var privateURLWords: ["customer", "profile", "personal", "authentication", "authorize", "login", "kyc"]

    /// `key`: the card's short hash from the capture hook (WebLoginSheet.captureHook), "" = unknown.
    function captured(body, url, key) {
        key = key || ""
        const lower = url.toLowerCase()
        if (lower.indexOf("documents/info/statements") >= 0) statementList = { body: body, url: url, card: key }
        else if (kind === "AmazonVisa" && (lower.indexOf("statement") >= 0 || lower.indexOf("abrechnung") >= 0) && !isBookingList(url)) {
            // only a readable statements list replaces the capture (also an empty one): a later
            // response that merely has "statement" in its URL must not shove the list aside
            const parsed = statementListing(body)
            if (parsed.listing.readable) statementList = { body: body, url: url, card: key, parsed: parsed }
            else console.info("portal: Visa – Kandidat nicht als Liste lesbar (" + maskedPath(url) + ")")
        }
        seenPaths.push(maskedPath(url))
        if (seenPaths.length > 200) seenPaths.splice(0, seenPaths.length - 200)
        if (!relevantURLWords.some(w => lower.indexOf(w) >= 0) || privateURLWords.some(w => lower.indexOf(w) >= 0)) return
        bodies.push(body)
        bodyCards.push(key)
        // room for a long history paged in with "mehr anzeigen" (≈20 bookings per page)
        if (bodies.length > 300) {
            bodies.splice(0, bodies.length - 300)
            bodyCards.splice(0, bodyCards.length - 300)
        }
        if (key !== "" && isBookingList(url)) {
            listCard = key
            const e = expectedCard
            if (e && key !== e.previous) {
                expectedCard = null
                if (!cards.some(c => c.key === key)) cards = cards.concat([{ key: key, name: e.name, number: e.number }])
            } else if (!e && lateCard && key !== lateCard.previous && !cards.some(c => c.key === key)) {
                cards = cards.concat([{ key: key, name: lateCard.name, number: lateCard.number }])
                lateCard = null
            }
        }
    }
    /// Host + path without query, digits masked – no ids or card numbers.
    function maskedPath(url) {
        const u = browser.urlParts(url)
        const s = u ? u.hostname + u.pathname : url.slice(0, 120)
        return s.replace(/[0-9]/g, "9")
    }

    readonly property string domRowsScript: `(function(){ var rows = [];
  document.querySelectorAll('tr,[role=\"row\"]').forEach(function(r) { var cells = [];
    r.querySelectorAll('td,th,[role=\"cell\"],[role=\"gridcell\"]').forEach(function(c) {
      var t = (c.innerText || '').trim().replace(/\\s+/g, ' '); if (t) cells.push(t); });
    if (cells.length >= 2) rows.push(cells); });
  return JSON.stringify(rows); })()`
    function domRows(done) {
        if (!browser.onPortal) { done("[]"); return }
        browser.evaluate(domRowsScript, browser.mainWorld, r => done(typeof r === "string" ? r : "[]"))
    }

    /// Paging buttons of the Amazon Visa (Open Bank) transaction list: "mehr anzeigen"
    /// loads the next page (clicked when `clickMore`), "Umsätze anzeigen" unlocks history
    /// older than ~3 months behind an SMS code (left to the user).
    function pagerScript(clickMore) {
        return `(function(){
  var vis = function(e){ var r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  var label = function(b){ return (b.innerText || b.getAttribute('aria-label') || '').trim().replace(/\\s+/g, ' '); };
  var buttons = Array.prototype.filter.call(document.querySelectorAll('button,a,[role=button]'),
    function(b){ var t = label(b); return vis(b) && !b.disabled && t && t.length <= 40; });
  var more = buttons.find(function(b){ return /^(mehr|weitere) (anzeigen|laden)$/i.test(label(b)); });
  var older = buttons.find(function(b){ return /umsätze anzeigen|ältere umsätze|alle umsätze/i.test(label(b)); });
  if (more && ${clickMore ? "true" : "false"}) more.click();
  var labels = buttons.map(function(b){ return label(b).replace(/[0-9]/g, '9'); })
    .filter(function(t, i, a){ return a.indexOf(t) === i; }).slice(0, 25);
  return JSON.stringify({more: !!more, older: !!older, labels: labels});
})()`
    }
    function pager(clickMore, done) {
        browser.evaluate(pagerScript(clickMore), browser.mainWorld, r => {
            let p = { more: false, older: false, labels: [] }
            try { p = Object.assign(p, JSON.parse(r)) } catch (e) {}
            done(p)
        })
    }

    // Count recognised bookings live; auto-import only when >= 1 booking is recognised,
    // the user is past login/2FA and the count has been stable for 4 s.
    Timer {
        interval: 1500
        repeat: true
        running: !flow.finished
        onTriggered: flow.tick()
    }
    function tick() {
        // the statement download moves the page and drains the captures itself
        if (ticking || importing || finished || loadingStatements) return
        ticking = true
        browser.drainCaptures(() => {
            const away = browser.onLoginPage || !browser.onPortal
            // the sheet may have moved on to another login meanwhile (this flow is gone then)
            const preview = rows => AppModel.previewPortalCapture(connection, bodies, rows, n => { if (flow && typeof flow.afterPreview === "function") flow.afterPreview(n, away) })
            if (away) preview("[]")
            else domRows(preview)
        })
    }
    function afterPreview(n, away) {
        if (finished) return
        if (n !== lastSeenCount || n !== recognized) { lastSeenCount = n; lastChange = Date.now() }
        recognized = n
        const list = AppModel.portalTransactionsURL(kind)
        const here = browser.urlParts(browser.currentURL)
        if (!openedTransactions && !browser.onLoginPage && !browser.loading && list && here && here.hostname === new URL(list).hostname) {
            openedTransactions = true
            if (here.pathname !== new URL(list).pathname) browser.load(list)
        }
        // Amazon Visa lists ~20 bookings per page: keep paging until the end.
        if (kind === "AmazonVisa" && !away) pager(!browser.loading, p => afterPager(n, away, p))
        else afterPager(n, away, { more: false, older: false, labels: [] })
    }
    function afterPager(n, away, p) {
        if (kind === "AmazonVisa" && !away) {
            olderOffered = p.older
            if (p.more) lastChange = Date.now()
            if (!p.more && n > 0 && !loggedLabels) {
                loggedLabels = true
                console.info("portal pager: older=" + p.older + " buttons=" + p.labels.join(" | "))
            }
        }
        // Amex: open every card of the switcher once before importing (#243).
        // PortalWebSheet.cardRoundTimedOut: a card round still running after 90 s gives up, so
        // the page is not hidden for good and the cards loaded so far can be imported (#1010).
        if (cardsPending && n > 0 && !away) {
            if (cardsSince === 0) cardsSince = Date.now()
            if (Date.now() - cardsSince > 90000) {
                console.info("portal cards: gave up, " + (cardQueue ? cardQueue.length : -1) + " left")
                cardQueue = []
                loadingCard = ""
                AppModel.toast = qsTr("Nicht alle Karten ließen sich öffnen – übernommen werden die bisher geladenen Karten.")
            }
        }
        // PortalWebSheet.switchesCard: also while older billing periods are browsed – switching
        // cards neither imports nor closes the sheet (#1010).
        // The open answer of the card switched to comes first: a late one would otherwise be
        // stored under the next card. Without an answer in time the card counts as not opened
        // and the round ends: switching on while its answer may still arrive could not tell
        // the two answers apart.
        if (expectedCard !== null && Date.now() - expectedSince > cardResponseLimit) {
            failedCards = failedCards.concat([expectedCard.name], (cardQueue || []).map(c => c.name))
            cardQueue = []
            lateCard = expectedCard
            expectedCard = null
        }
        if (kind === "AmericanExpress" && n > 0 && !away && Date.now() - lastChange > 4000 && !p.cardsOpened
                && expectedCard === null) {
            openNextCard(switching => {
                if (finished) return
                if (switching) { lastChange = Date.now(); ticking = false }
                else afterPager(n, away, Object.assign({}, p, { cardsOpened: true }))
            })
            return
        }
        // Never while browsing older periods: the automatic import closes the sheet.
        // Nor while a card round is still open or a card's answer is outstanding (#243).
        if (!browsingHistory && n > importedCount && !away && !p.more && Date.now() - lastChange > 4000
                && !cardsPending && expectedCard === null) {
            // The automatic import closes the sheet, so it never runs while stored pending
            // charges are no longer listed: they are matched (or discarded) via the button.
            openHoldsNow(unlisted => {
                if (finished) return
                if (unlisted.length) {
                    holdsToCheck = unlisted.length
                    browsingHistory = true
                    ticking = false
                    return
                }
                // First sync with older history on offer: store what is there, but keep the
                // sheet open so the user can unlock the rest (SMS code).
                const firstSync = importedCount === 0 && !portalDefaults.value(historyOfferedKey, false)
                const keepOpen = p.older && firstSync || statementsLoadedByHand
                attempt(!keepOpen, false, ok => {
                    if (ok && (keepOpen || openHolds.length)) importedCount = n
                    ticking = false
                })
            })
            return
        }
        ticking = false
    }

    /// AppModel.portalOpenHolds: off the GUI thread; [] on failure.
    function openHoldsNow(done) {
        AppModel.coreAsync("portal_open_holds", { connection_id: connection.id, json_bodies: bodies },
                           h => done(h || []), () => done([]))
    }

    /// Imports what is recognised and closes. Unresolved pending charges (#629) keep the
    /// sheet open in history mode: from the button with the discard warning right away,
    /// from the automatic import with the hint only.
    function attempt(closing, fromButton, done) {
        importing = true
        domRows(rows => {
            const ok = AppModel.importPortalCapture(connection, bodies, rows, bodyCards, cards)
            if (!ok) { importing = false; if (done) done(false); return }
            importedCount = Math.max(importedCount, recognized)
            holdsToCheck = 0
            openHoldsNow(holds => {
                importing = false
                if (finished) return
                openHolds = holds
                if (holds.length) {
                    // its posting may be in an older billing period
                    browsingHistory = true
                    if (fromButton) confirmDiscard.open()
                } else if (closing) loadStatements(false, () => close(true))
                if (done) done(true)
            })
        })
    }

    /// Closing with unresolved pending charges asks first: they would be discarded.
    function requestClose() {
        if (openHolds.length > 0) { confirmDiscard.open(); return }
        closeAfterStatements(false)
    }
    /// The last step of every way out once the holds are decided: a running statement download
    /// finishes first, after an import the new statements load, then the window closes.
    function closeAfterStatements(success) {
        if (!finished && (loadingStatements || (importedCount > 0 && loadsStatements))) loadStatements(false, () => close(success))
        else close(success)
    }

    /// Amex: the statement PDFs of the card the portal shows, newest first, whose closing date
    /// the card does not have yet and is on or after `since` (ISO, "" = any), at most `limit`.
    /// The portal opens a statement as `<url>?account_key=…&client_id=OneAmex`, `account_key`
    /// being a parameter of its own page; its statements page loads the list.
    /// `done({ card, number, statements: [{ date, pdf }], failed })`, the PDFs as base64;
    /// `failed` counts statements not fetched, or 1 when the list could not be read.
    function amexStatements(since, limit, done) {
        const result = (card, number, statements, failed) => done({ card: card, number: number, statements: statements, failed: failed })
        if (!browser.onPortal || browser.onLoginPage) { result("", "", [], 0); return }
        // a list captured for another card than the one shown is not used (#243)
        if (statementList && !listForShownCard()) statementList = null
        if (statementList === null) {
            browser.evaluate("location.href = location.origin + '/activity/statements' + location.search", browser.mainWorld)
            statementWait.begin(() => flow.listForShownCard(), () => amexStatementsListed(since, limit, result))
        } else amexStatementsListed(since, limit, result)
    }
    /// The captured list belongs to the card the portal shows (or the card is not known yet).
    function listForShownCard() { return statementList !== null && (listCard === "" || statementList.card === listCard) }
    /// The PDF link of an Amex statement list entry, "" when it has none.
    function amexPdf(i) {
        const f = (Array.isArray(i.available_formats) ? i.available_formats : []).find(f => f && String(f.format || "").toUpperCase() === "PDF")
        return f && typeof f.url === "string" ? f.url : ""
    }
    /// Available, not archived statements with a PDF but without a usable closing date: they
    /// exist but cannot be identified, so they count as not fetched.
    function amexUndated(items) {
        return items.filter(i => i && i.available !== false && i.archived !== true && amexPdf(i) !== ""
                                 && !(typeof i.end_date === "string" && i.end_date.length === 10)).length
    }
    /// The entries of the Amex statement list to download ([{ date, path }]): available, not
    /// archived, with a PDF and a closing date the card does not have (`known`) on or after
    /// `since`; newest first, at most `limit`.
    function amexWanted(items, known, since, limit) {
        return items.filter(i => i && i.available !== false && i.archived !== true && typeof i.end_date === "string"
                                 && i.end_date.length === 10 && i.end_date >= since && known.indexOf(i.end_date) < 0 && amexPdf(i) !== "")
            .map(i => ({ date: i.end_date, path: amexPdf(i) }))
            .sort((a, b) => a.date < b.date ? 1 : a.date > b.date ? -1 : 0)
            .slice(0, limit)
    }
    function amexStatementsListed(since, limit, result) {
        let items = null
        try { items = JSON.parse(statementList ? statementList.body : "") } catch (e) {}
        // a late list of another card never stands in for the one shown
        if (!browser.onPortal || !Array.isArray(items) || !listForShownCard()) { result("", "", [], 1); return }
        const card = statementList.card
        const named = cards.find(c => c.key === card)
        const number = named ? named.number : ""
        const undated = amexUndated(items)
        AppModel.coreAsync("portal_statement_dates", { connection_id: connection.id, card_key: card, card_number: number,
                                                       vault_identity: statementVault }, known => {
            const todo = amexWanted(items, known || [], since, limit)
            if (!todo.length) { result(card, number, [], undated); return }
            // the portal moved to another card meanwhile: its page key must not fetch this list
            if (listCard !== "" && listCard !== card) { result(card, number, [], undated + todo.length); return }
            // The key belongs to the portal page it was read from: it is only ever sent from that
            // page (same host), never from a page the window moved to meanwhile.
            const keyHost = (browser.urlParts(browser.currentURL) || {}).host || ""
            browser.runAsync("var k = new URLSearchParams(location.search).get('account_key');"
                             + " if (!k && window.qsp) k = window.qsp.account_key; return k || '';", {}, browser.mainWorld).then(key => {
                if (!key || !keyHost) { result(card, number, [], undated + todo.length); return }
                const out = []
                let failed = undated
                const next = n => {
                    const here = browser.urlParts(browser.currentURL)
                    if (n >= todo.length) { result(card, number, out, failed); return }
                    if (!browser.onPortal || browser.onLoginPage || !here || here.host !== keyHost) { result(card, number, out, failed + todo.length - n); return }
                    browser.runAsync(amexDownloadJS, { path: todo[n].path, key: key, host: keyHost }, browser.mainWorld).then(b64 => {
                        // "%PDF" in base64
                        if (typeof b64 === "string" && b64.indexOf("JVBER") === 0) out.push({ date: todo[n].date, pdf: b64 })
                        else failed++
                        next(n + 1)
                    }, () => { failed++; next(n + 1) })
                }
                next(0)
            }, () => result(card, number, [], undated + todo.length))
        }, () => result(card, number, [], 1 + undated))
    }
    /// The PDF as base64; "" when the portal answers with something else or the page is no
    /// longer the one the key came from. Request and body abort after 60 s, so a hanging answer
    /// cannot hold the statement download (and the window's close) open.
    readonly property string amexDownloadJS: `try {
  if (location.protocol !== 'https:' || location.host !== host) return '';
  var u = new URL(path, location.origin);
  if (u.host !== host) return '';
  u.searchParams.set('account_key', key); u.searchParams.set('client_id', 'OneAmex');
  var ac = new AbortController(); setTimeout(function() { ac.abort(); }, 60000);
  var r = await fetch(u.toString(), {credentials: 'include', signal: ac.signal});
  if (!r.ok) return '';
  var blob = await r.blob();
  return await new Promise(function(done) {
    var f = new FileReader();
    f.onload = function() { done(String(f.result).split(',')[1] || ''); };
    f.onerror = function() { done(''); };
    f.readAsDataURL(blob);
  });
} catch (e) { return ''; }`
    /// Waits for the statements page's list (`listed()`): the captures are drained every 0.5 s,
    /// at most 20 s.
    Timer {
        id: statementWait
        interval: 500; repeat: true
        property int left: 0
        property var listed: null
        property var then: null
        function begin(cond, f) { listed = cond; then = f; left = 40; start() }
        onTriggered: browser.drainCaptures(() => {
            if (!running) return
            if (!listed() && --left > 0) return
            stop()
            const f = then
            then = null
            if (f) f()
        })
    }

    // MARK: Amazon Visa (Open Bank, #1925)
    /// `portal_statement_listing`: { listing: { items, readable, rejected }, refs } of a captured
    /// response; nothing readable when the call fails.
    function statementListing(body) {
        try { return AppModel.core("portal_statement_listing", { body: body }) }
        catch (e) { return { listing: { items: [], readable: false, rejected: 0 }, refs: [] } }
    }
    /// The captured list's entries – PDF links, or document ids whose PDF the download resolves
    /// in a second request – whether it is a statement list at all, and how many PDFs it names
    /// without a usable date.
    function visaEntries() {
        if (statementList === null) return { entries: [], readable: false, rejected: 0 }
        // parsed once per captured list: the wait polls this every 0.5 s
        if (!statementList.parsed) statementList.parsed = statementListing(statementList.body)
        const p = statementList.parsed
        return { entries: p.listing.items.map(i => ({ date: i.date, path: i.path, ref: null }))
                              .concat(p.refs.map(r => ({ date: r.date, path: "", ref: r }))),
                 readable: p.listing.readable, rejected: p.listing.rejected }
    }
    /// The entries to download: a closing date the card does not have (`known`) on or after
    /// `since`; newest first, at most `limit`.
    function visaWanted(entries, known, since, limit) {
        return entries.filter(e => e.date.length === 10 && e.date >= since && known.indexOf(e.date) < 0)
            .sort((a, b) => a.date < b.date ? 1 : a.date > b.date ? -1 : 0)
            .slice(0, limit)
    }
    /// PortalBrowser.visaStatements: the statement PDFs of the signed-in portal. The list comes
    /// from a captured response (else the statements tab is opened and waited for), else from
    /// the visible PDF links of the page; the closing date decides, the portal's own ids change
    /// with every login. `done` as for Amex; `failed` also counts statements without a usable
    /// date, and 1 when no list could be read (only a verifiably empty list is no failure).
    function visaStatements(since, limit, done) {
        const result = (card, statements, failed) => done({ card: card, number: "", statements: statements, failed: failed })
        if (!browser.onPortal || browser.onLoginPage) { result("", [], 0); return }
        const listed = parsed => {
            if (parsed.entries.length) { visaStatementsListed(parsed, since, limit, result); return }
            browser.evaluate(visaPdfLinksJS, browser.mainWorld, rows => {
                let links = []
                try { links = JSON.parse(typeof rows === "string" ? rows : "[]") } catch (e) {}
                const entries = (Array.isArray(links) ? links : []).filter(r => r && typeof r.href === "string" && typeof r.date === "string")
                    .map(r => ({ date: r.date, path: r.href, ref: null }))
                if (!entries.length) console.info(statementList === null ? "portal: Visa – keine Abrechnungsliste erfasst (auch nicht nach dem Laden der Tab-Seite)"
                    : "portal: Visa – Liste erfasst, aber kein Eintrag (lesbar=" + parsed.readable + ", rejected=" + parsed.rejected + ", url=" + maskedPath(statementList.url) + ")")
                visaStatementsListed({ entries: entries, readable: parsed.readable, rejected: parsed.rejected }, since, limit, result)
            })
        }
        const first = visaEntries()
        if (first.entries.length) { listed(first); return }
        // the statements tab loads its list (and its PDF links); even a readable empty list
        // waits for the tab's own list
        browser.evaluate("location.href = location.origin + '/amazon/card-settings/card-statements'", browser.mainWorld)
        statementWait.begin(() => flow.visaEntries().entries.length > 0, () => listed(visaEntries()))
    }
    function visaStatementsListed(parsed, since, limit, result) {
        const entries = parsed.entries
        // signed out while discovering (redirect to the login): the rest is lost
        if (!browser.onPortal || browser.onLoginPage) { result("", [], 1); return }
        if (!parsed.readable && !entries.length) { result("", [], 1); return }
        const card = statementList ? statementList.card : ""
        // undated visible links and captured PDFs without a date: statements that exist but
        // cannot be identified – failures, while known or older ones count fine
        const undated = entries.filter(e => e.date.length !== 10).length + parsed.rejected
        AppModel.coreAsync("portal_statement_dates", { connection_id: connection.id, card_key: card, card_number: "",
                                                       vault_identity: statementVault }, known => {
            const todo = visaWanted(entries, known || [], since, limit)
            const keyHost = (browser.urlParts(browser.currentURL) || {}).host || ""
            if (!todo.length) { result(card, [], undated); return }
            // signed out meanwhile: the chosen statements were not fetched
            if (!browser.onPortal || browser.onLoginPage || !keyHost) { result(card, [], undated + todo.length); return }
            // the API host the statements list came from: the document requests (with the
            // portal's access token) go there, only over https to one of the portal's domains
            const listURL = statementList ? browser.urlParts(statementList.url) : null
            const api = listURL && listURL.protocol === "https:" && AppModel.domainAllows(domains, listURL.hostname)
                ? listURL.protocol + "//" + listURL.host : ""
            const out = []
            let failed = undated
            const next = n => {
                const here = browser.urlParts(browser.currentURL)
                if (n >= todo.length) { result(card, out, failed); return }
                if (!browser.onPortal || browser.onLoginPage || !here || here.host !== keyHost) { result(card, out, failed + todo.length - n); return }
                const s = todo[n]
                const fail = () => { failed++; next(n + 1) }
                if (s.ref && api) {
                    // the signed URL resolves in the page, the PDF itself loads in the app
                    // (the signature authenticates, no portal cookies); never logged
                    browser.runAsync(visaResolveDocumentJS, { api: api, id: s.ref.document_id, ver: s.ref.version || "1" }, browser.mainWorld).then(raw => {
                        let info = null
                        try { info = JSON.parse(raw) } catch (e) {}
                        if (!info || typeof info.uri !== "string") {
                            console.info("portal: Visa-Dokument nicht auflösbar – " + (info ? "step=" + String(info.step).slice(0, 40) + " status=" + String(info.status).slice(0, 20) : "keine Antwort"))
                            fail()
                            return
                        }
                        AppModel.coreAsync("portal_signed_pdf", { url: info.uri }, b64 => { out.push({ date: s.date, pdf: b64 }); next(n + 1) },
                                           err => { console.info("portal: Visa-PDF nicht ladbar – signierte URL (" + AppModel.parseCoreError(err).message + ")"); fail() })
                    }, fail)
                    return
                }
                if (s.ref) console.info("portal: Visa – documentId ohne API-Host (Liste-url=" + maskedPath(statementList ? statementList.url : "") + ")")
                browser.runAsync(visaDownloadJS, { path: s.path, host: keyHost }, browser.mainWorld).then(b64 => {
                    if (typeof b64 === "string" && b64.indexOf("JVBER") === 0) { out.push({ date: s.date, pdf: b64 }); next(n + 1) }
                    else { console.info("portal: PDF-Link nicht ladbar – keine Antwort"); fail() }
                }, fail)
            }
            next(0)
        }, () => result(card, [], 1 + undated))
    }
    /// A PDF link of the page as base64; "" when it answers with something else or the page is
    /// no longer on the host it was found on. Request and body abort after 60 s (as below).
    readonly property string visaDownloadJS: `try {
  if (location.protocol !== 'https:' || location.host !== host) return '';
  var u = new URL(path, document.baseURI);
  if (u.host !== host) return '';
  var ac = new AbortController(); setTimeout(function() { ac.abort(); }, 60000);
  var r = await fetch(u.toString(), {credentials: 'include', signal: ac.signal});
  if (!r.ok) return '';
  var blob = await r.blob();
  return await new Promise(function(done) {
    var f = new FileReader();
    f.onload = function() { done(String(f.result).split(',')[1] || ''); };
    f.onerror = function() { done(''); };
    f.readAsDataURL(blob);
  });
} catch (e) { return ''; }`
    /// Open Bank: an entry names its PDF by document id. The documents request goes to the API
    /// host of the captured list and authenticates with the `accesstoken` header, whose value
    /// the portal reads from its `accessToken` cookie (without credentials: a credentialed one
    /// fails on a wildcard CORS answer). The answer's `documentUri` is a signed URL. A failure
    /// answers the step and status (no secrets) for the log.
    readonly property string visaResolveDocumentJS: `try {
  if (location.protocol !== 'https:') return JSON.stringify({step: 'scheme'});
  var m = document.cookie.match(/(?:^|;\\s*)accessToken=([^;]*)/);
  if (!m) return JSON.stringify({step: 'token'});
  var ac = new AbortController(); setTimeout(function() { ac.abort(); }, 60000);
  var r = await fetch(api + '/mb-api-documents/v2/documents/' + encodeURIComponent(id) + '/versions/' + encodeURIComponent(ver), {credentials: 'omit', headers: {'accesstoken': m[1]}, signal: ac.signal});
  if (!r.ok) return JSON.stringify({step: 'documents', status: r.status});
  var j = await r.json();
  var uri = j && typeof j.documentUri === 'string' ? j.documentUri : '';
  if (!uri || uri.indexOf('https:') !== 0) return JSON.stringify({step: 'documentUri', hasUri: !!uri});
  return JSON.stringify({uri: uri});
} catch (e) { return JSON.stringify({step: 'error', msg: String(e).slice(0, 80)}); }`
    /// PDF links of the visible page with a closing date from their row (the date out of the
    /// link's or its list entry's text). Rows whose closing date stays ambiguous (several
    /// dates, none or more than one period end) come back without a date.
    readonly property string visaPdfLinksJS: `(function(){
  var vis = function(e) { var r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  var norm = function(s) {
    var iso = s.match(/^(\\d{4})-(\\d{2})-(\\d{2})$/), de = s.match(/^(\\d{1,2})\\.(\\d{1,2})\\.(\\d{4})$/);
    if (!iso && !de) return '';
    var y = iso ? iso[1] * 1 : de[3] * 1, mo = (iso ? iso[2] : de[2]) * 1, d = (iso ? iso[3] : de[1]) * 1;
    var t = new Date(Date.UTC(y, mo - 1, d));
    if (t.getUTCFullYear() !== y || t.getUTCMonth() !== mo - 1 || t.getUTCDate() !== d) return '';
    return y + '-' + String(mo).padStart(2, '0') + '-' + String(d).padStart(2, '0');
  };
  var date = function(t) {
    var re = /(\\d{4}-\\d{2}-\\d{2}|\\d{1,2}\\.\\d{1,2}\\.\\d{4})/g, ms = [], m;
    while ((m = re.exec(t || ''))) {
      var d = norm(m[1]);
      if (d && ms.indexOf(d) < 0) ms.push(d);
    }
    if (!ms.length) return '';
    if (ms.length === 1) return ms[0];
    var pairs = /(\\d{4}-\\d{2}-\\d{2}|\\d{1,2}\\.\\d{1,2}\\.\\d{4})\\s*(?:–|—|-|bis)\\s*(\\d{4}-\\d{2}-\\d{2}|\\d{1,2}\\.\\d{1,2}\\.\\d{4})/gi, ends = [], p;
    while ((p = pairs.exec(t))) {
      var e = norm(p[2]);
      if (e && ends.indexOf(e) < 0) ends.push(e);
    }
    return ends.length === 1 ? ends[0] : '';
  };
  var out = [];
  document.querySelectorAll('a[href]').forEach(function(a) {
    var href = a.href || '';
    if (/\\.pdf(\\?|#|$)/i.test(href) === false || !vis(a)) return;
    var scope = a.closest('tr, li, article') || a;
    out.push({ href: href, date: scope !== a ? date(scope.innerText || '') : date(a.innerText || '') });
  });
  return JSON.stringify(out);
})()`

    /// Amex / Amazon Visa: downloads the new statement PDFs while the portal session is open; `all` without
    /// the two-year limit (button), else at most 24 of the last two years before closing. A
    /// download already running is waited for. Then `done()`.
    function loadStatements(all, done) {
        if (!loadsStatements || finished) { done(); return }
        if (loadingStatements) { statementWaiters = statementWaiters.concat([done]); return }
        loadingStatements = true
        // the vault the download started in; a vault opened meanwhile gets none of its PDFs
        statementVault = AppModel.coreOrNull("refund_vault_identity") || ""
        const from = new Date()
        from.setMonth(from.getMonth() - 24)
        const since = all ? "" : Qt.formatDate(from, "yyyy-MM-dd")
        const finish = (added, failed) => {
            loadingStatements = false
            const notes = []
            if (added > 0) notes.push(qsTr("%1 neue Kontoauszüge").arg(added))
            if (failed > 0) notes.push(qsTr("%1 Kontoauszüge konnten nicht geladen werden – beim nächsten Abruf erneut versuchen.").arg(failed))
            if (!notes.length && all) notes.push(qsTr("Keine neuen Kontoauszüge"))
            if (notes.length) AppModel.toast = all || !AppModel.toast ? notes.join(" · ") : AppModel.toast + " · " + notes.join(" · ")
            const waiting = statementWaiters
            statementWaiters = []
            done()
            waiting.forEach(f => f())
        }
        const listStatements = kind === "AmericanExpress" ? amexStatements : visaStatements
        listStatements(since, all ? 1000000 : 24, r => {
            console.info("portal statements: new=" + r.statements.length + " failed=" + r.failed)
            if (!r.statements.length) { finish(0, r.failed); return }
            AppModel.coreAsync("import_portal_statements", { connection_id: connection.id, card_key: r.card, card_number: r.number,
                                                             statements: r.statements, vault_identity: statementVault },
                               added => {
                                   // also without a new statement: a stored copy may have got the card's account (#4111)
                                   AppModel.documentsVersion++
                                   finish(added || 0, r.failed)
                               }, () => finish(0, r.failed + r.statements.length))
        })
    }
    /// discardMessage (an alert on the Mac, never part of a bug report picture)
    readonly property string discardMessage: qsTr("Zu diesen Vormerkungen wurde weder ein offener noch ein gebuchter Umsatz gefunden:")
        + "\n\n" + openHolds.map(h => Fmt.medium(h.booking_date) + " · " + h.counterparty + " · " + Fmt.money(h.amount_cents)).join("\n")
        + "\n\n" + qsTr("„Vorerst behalten“ lässt sie als Vormerkung stehen; beim nächsten Abruf wird erneut gesucht.")
    ConfirmDialog {
        id: confirmDiscard
        heading: qsTr("Vorgemerkte Umsätze nicht gefunden")
        message: flow.discardMessage
        actionTitle: qsTr("Verwerfen und schließen")
        // "Weiter suchen" is the cancel button of the Mac's alert
        cancelTitle: qsTr("Weiter suchen")
        // holds stay pending and are checked again on the next sync (#864)
        secondaryTitle: qsTr("Vorerst behalten")
        onSecondary: flow.closeAfterStatements(true)
        onConfirmed: {
            AppModel.coreAsync("discard_portal_holds", { connection_id: flow.connection.id, ids: flow.openHolds.map(h => h.id) }, () => {
                AppModel.reloadAll()
                flow.closeAfterStatements(true)
            }, err => {
                AppModel.errorTitle = qsTr("Vormerkungen konnten nicht verworfen werden")
                AppModel.errorMessage = AppModel.parseCoreError(err).message
                flow.closeAfterStatements(true)
            })
        }
    }

    function close(success) {
        if (finished) return
        finished = true
        if (importedCount > 0) portalDefaults.setValue(historyOfferedKey, true)
        // Nothing taken over: in a batch this login counts as skipped.
        if (success || importedCount > 0) AppModel.closeWebLogin()
        else AppModel.cancelWebLogin()
    }
    function cancel() { requestClose() }

    FileDialog {
        id: statementDialog
        title: qsTr("CSV- oder PDF-Kontoauszug importieren …")
        nameFilters: [qsTr("Kontoauszüge (*.csv *.txt *.pdf)"), qsTr("Alle Dateien (*)")]
        currentFolder: StandardPaths.writableLocation(StandardPaths.DownloadLocation)
        onAccepted: { AppModel.importStatement(flow.connection, selectedFile); flow.closeAfterStatements(true) }
    }

    Button { text: flow.importedCount > 0 ? qsTr("Fertig") : qsTr("Abbrechen"); onClicked: flow.requestClose() }
    IconButton {
        visible: flow.hasBillingPeriods && !flow.browsingHistory
        symbol: "clock.arrow.circlepath"; text: qsTr("Ältere Abrechnungen laden"); tint: Theme.accent
        onClicked: flow.browsingHistory = true
        ToolTip.text: qsTr("Lässt dieses Fenster offen, damit Sie im Portal frühere Abrechnungszeiträume öffnen können.")
    }
    IconButton { symbol: "doc.badge.plus"; text: qsTr("CSV- oder PDF-Kontoauszug importieren …"); tint: Theme.accent; onClicked: statementDialog.open() }
    IconButton {
        visible: flow.loadsStatements && browser.onPortal && !browser.onLoginPage
        enabled: !flow.importing && !flow.loadingStatements
        symbol: "doc.on.doc"; text: qsTr("Alle Kontoauszüge laden"); tint: Theme.accent
        onClicked: {
            // a new connection has no account yet: the PDFs would have nowhere to go
            if (!flow.hasStatementAccount) { AppModel.toast = qsTr("Erst die Umsätze übernehmen: Die Kontoauszüge kommen zum Konto der Karte."); return }
            flow.statementsLoadedByHand = true; flow.loadStatements(true, () => {})
        }
        ToolTip.text: qsTr("Lädt alle Kontoauszüge, die das Portal anbietet und die noch nicht im Tresor sind.")
    }
    Item { Layout.fillWidth: true }
    Button {
        text: qsTr("Umsätze übernehmen (%1 erkannt)").arg(flow.recognized)
        highlighted: true
        enabled: !flow.importing && flow.recognized > 0 && !flow.cardsPending && flow.expectedCard === null
        onClicked: flow.attempt(true, true)
    }
}
