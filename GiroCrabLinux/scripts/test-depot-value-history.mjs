// Depot value history (#578, #761): the pure QML functions of DepotValueHistory.qml, the
// merged positions of DepotMetrics.qml and the history accounts of AppModel.qml (#2781), run in node.
// Run: node --test GiroCrabLinux/scripts/test-depot-value-history.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

/// The functions `names` of a QML singleton as plain JavaScript in one context (`globals`: what
/// they use of Qt and the other singletons).
function load(file, names, globals = {}) {
    const source = readFileSync(new URL(`../qml/${file}`, import.meta.url), "utf8");
    const body = (name) => {
        const marker = `function ${name}(`;
        assert.ok(source.includes(marker), marker);
        const start = source.indexOf("{", source.indexOf(marker));
        let depth = 1, end = start + 1;
        for (; depth && end < source.length; end++) {
            if (source[end] === "{") depth++;
            if (source[end] === "}") depth--;
        }
        return source.slice(source.indexOf(marker), end);
    };
    const context = { qsTr: (s) => s, ...globals };
    vm.runInNewContext(names.map(body).join("\n") + `\nthis.f = { ${names.join(", ")} }`, context);
    return context.f;
}

const history = load("DepotValueHistory.qml", ["sameCoverage", "isBreak", "drawn", "segments", "drawnSegments", "valued", "valueOn", "hoveredOn",
                                               "change", "changeIn", "percentChange", "axisDigits"]);
/// Dates of points from the other context, as an array of this one.
const dates = (points) => Array.from(points, p => p.date);
const point = (date, value, covered, total = 2) => ({ date, value_cents: value, covered_depots: covered, total_depots: total });

test("an unchanged partial stretch keeps its last day before full coverage starts", () => {
    const january = Array.from({ length: 31 }, (_, i) => point(`2026-01-${String(i + 1).padStart(2, "0")}`, 1000, 1));
    const february = [point("2026-02-01", 2500, 2), point("2026-02-02", 2600, 2)];
    const segments = history.drawnSegments([...january, ...february]);
    assert.equal(segments.length, 2);
    assert.deepEqual(dates(segments[0]), ["2026-01-01", "2026-01-31"], "the dashed stretch spans January");
    assert.deepEqual(dates(segments[1]), ["2026-02-01", "2026-02-02"]);
});

test("equal values collapse, the last day stays", () => {
    const points = [point("2026-03-01", 5, 2), point("2026-03-02", 5, 2), point("2026-03-03", 5, 2)];
    assert.deepEqual(dates(history.drawn(points)), ["2026-03-01", "2026-03-03"]);
});

test("thinning keeps both ends of every coverage run", () => {
    const points = [];
    for (let i = 0; i < 400; i++) points.push(point(`d${String(i).padStart(4, "0")}`, i, i < 201 ? 1 : 2));
    const thinned = history.drawn(points, 50);
    assert.ok(thinned.length < 120, `thinned to ${thinned.length}`);
    for (const date of ["d0000", "d0200", "d0201", "d0399"])
        assert.ok(thinned.some(p => p.date === date), date);
});

test("archived depot full-coverage transition stays continuous without false loss delta or gap hover", () => {
    const pts = [
        point("2026-03-01", 80000, 2, 2),
        point("2026-03-02", 81000, 2, 2),
        point("2026-03-03", 50000, 1, 1),
        point("2026-03-04", 55000, 1, 1),
    ];
    assert.equal(history.segments(pts).length, 1);
    assert.equal(history.change(pts[2], pts[0]), null);
    assert.equal(history.change(pts[3], pts[2]).cents, 5000);
    assert.equal(history.hoveredOn("2026-03-04", pts).value_cents, 55000);
    assert.equal(history.hoveredOn("2026-03-05", pts), null);

    // Omitted equal-coverage 0/2 interior gap hides stale hover readout.
    const gap = [point("2026-03-01", 50000, 1, 2), point("2026-03-03", 60000, 1, 2)];
    assert.equal(history.hoveredOn("2026-03-01", gap).value_cents, 50000);
    assert.equal(history.hoveredOn("2026-03-02", gap), null);
    assert.equal(history.hoveredOn("2026-03-03", gap).value_cents, 60000);
});

test("days without a value break the line and the change", () => {
    // 1/2 on March 1, nothing on March 2 (0/2, left out by the core), 1/2 again on March 3
    const gap = [point("2026-03-01", 50000, 1, 2), point("2026-03-03", 60000, 1, 2)];
    assert.deepEqual(Array.from(history.segments(gap), dates), [["2026-03-01"], ["2026-03-03"]]);
    assert.equal(history.hoveredOn("2026-03-02", gap), null);
    assert.equal(history.changeIn(gap[1], gap), null, "no gain across days without a value");
    assert.equal(history.segments([gap[0], point("2026-03-04", 60000, 1, 1)]).length, 2);

    // day after day the same partial sum is one stretch, with its change
    const daily = [point("2026-03-01", 10000, 1, 2), point("2026-03-02", 10500, 1, 2)];
    assert.equal(history.segments(daily).length, 1);
    assert.equal(history.changeIn(daily[1], daily).cents, 500);

    // a position's history is sparse and fully covered: one line, the change since its first value
    const sparse = [point("2026-03-01", 100, 1, 1), point("2026-03-05", 120, 1, 1), point("2026-03-12", 130, 1, 1)];
    assert.equal(history.segments(sparse).length, 1);
    assert.equal(history.changeIn(sparse[2], sparse).cents, 30);
    // an archived depot leaving on the next day (2/2 -> 1/1) is no break
    assert.equal(history.segments([point("2026-03-02", 81000, 2, 2), point("2026-03-03", 50000, 1, 1)]).length, 1);
});

test("a sum handed from one depot to another breaks the line at the same count", () => {
    // Monday: depot A alone (1/2). Tuesday: A has no value any more, depot B its first (1/2 again).
    const handoff = [point("2026-03-02", 50000, 1, 2), { ...point("2026-03-03", 60000, 1, 2), coverage_changed: true },
                     point("2026-03-04", 63000, 1, 2)];
    assert.deepEqual(Array.from(history.drawnSegments(handoff), dates), [["2026-03-02"], ["2026-03-03", "2026-03-04"]]);
    assert.equal(history.changeIn(handoff[1], handoff), null, "another depot's value is no gain");
    assert.equal(history.changeIn(handoff[2], handoff), null);
    assert.equal(history.hoveredOn("2026-03-03", handoff).value_cents, 60000);
    // the same days without the flag (the same depot behind both): one line and its change
    const same = handoff.map(p => point(p.date, p.value_cents, 1, 2));
    assert.equal(history.segments(same).length, 1);
    assert.equal(history.changeIn(same[1], same).percent, 20);
});

test("a day without any covered depot is unknown, not zero", () => {
    // an unpriced crypto holding: a total yesterday (1/1), no value today (0/1)
    const unknown = [point("2026-03-01", 80000, 1, 1), point("2026-03-02", 0, 0, 1)];
    assert.deepEqual(Array.from(history.drawnSegments(unknown), dates), [["2026-03-01"]]);
    assert.deepEqual(dates(history.valued(unknown)), ["2026-03-01"], "what the value axis spans");
    assert.equal(history.hoveredOn("2026-03-01", unknown).value_cents, 80000);
    assert.equal(history.hoveredOn("2026-03-02", unknown), null);
    // the unknown day still ends the line: the totals before and after it are not joined
    const between = [...unknown, point("2026-03-03", 90000, 1, 1), point("2026-03-04", 91000, 1, 1)];
    assert.deepEqual(Array.from(history.drawnSegments(between), dates), [["2026-03-01"], ["2026-03-03", "2026-03-04"]]);
    assert.equal(history.changeIn(between[3], between), null);

    // a covered 0 (everything sold) is a value: drawn and read out
    const sold = [point("2026-03-01", 80000, 1, 1), point("2026-03-02", 0, 1, 1)];
    assert.deepEqual(Array.from(history.drawnSegments(sold), dates), [["2026-03-01", "2026-03-02"]]);
    assert.equal(history.valued(sold).length, 2);
    assert.equal(history.hoveredOn("2026-03-02", sold).value_cents, 0);
});

test("thinning comes after the split, so it neither hides nor invents a break", () => {
    // five unchanged days of a partial sum, two days without a value, then the partial sum again
    const before = [1, 2, 3, 4, 5].map(d => point(`2026-03-0${d}`, 50000, 1, 2));
    const after = [point("2026-03-08", 60000, 1, 2), point("2026-03-09", 61000, 1, 2)];
    assert.deepEqual(Array.from(history.drawnSegments([...before, ...after]), dates),
                     [["2026-03-01", "2026-03-05"], ["2026-03-08", "2026-03-09"]]);
    // the collapsed unchanged days are not taken for missing ones
    assert.equal(history.drawnSegments([...before, point("2026-03-06", 60000, 1, 2)]).length, 1);
});

const model = load("AppModel.qml", ["historySelectionIDs"]);
const account = (id, currency, archived = false) => ({ id, currency, archived_unix: archived ? 1700000000 : null });

test("the EUR overview history never takes another currency", () => {
    const usd = account(901, "USD"), usd2 = account(904, "USD"), eur = account(902, "EUR"), archivedEur = account(903, "EUR", true);
    const overview = (active, eligible) => Array.from(model.historySelectionIDs(active, eligible, false));
    assert.deepEqual(overview([usd], [usd, archivedEur]), [903]);
    assert.deepEqual(overview([usd, usd2], [usd, usd2, archivedEur]), [903]);
    assert.deepEqual(overview([usd], [usd]), []);
    assert.deepEqual(overview([usd, eur], [usd, eur, archivedEur]), [902, 903]);
    // a group keeps its one dollar account (the chart is then labelled in dollars, historyCurrency)
    assert.deepEqual(Array.from(model.historySelectionIDs([usd], [usd, archivedEur])), [901]);
    // but not two accounts in other currencies: the core would drop both and with them the archived EUR history
    const gbp = account(905, "GBP");
    assert.deepEqual(Array.from(model.historySelectionIDs([usd, gbp], [usd, gbp, archivedEur])), [903]);
    assert.deepEqual(Array.from(model.historySelectionIDs([usd, gbp], [usd, gbp])), []);
    assert.deepEqual(Array.from(model.historySelectionIDs([usd, eur], [usd, eur])), [902]);
});

const metrics = load("DepotMetrics.qml", ["has", "makeGain", "displayName", "compositionKey", "mergedPositions"]);
const position = (value, native, currency) => {
    const holding = { isin: "US0378331005", wkn: "", name: "Apple", currency, quantity: 1, value_cents: value,
                      native_value_cents: native, native_price_cents: native };
    return { holding, asset: { holding, classification: {}, asset_item_id: null }, basis: null, gain: null, share: null, hidesPrice: false };
};

test("the same USD security in two depots adds up its USD values", () => {
    const [merged] = metrics.mergedPositions([position(9000, 10000, "USD"), position(18000, 20000, "USD")]);
    assert.equal(merged.holding.value_cents, 27000);
    assert.equal(merged.holding.native_value_cents, 30000);
});

test("without a trading-currency value in every depot only the depot-currency sum shows", () => {
    const [merged] = metrics.mergedPositions([position(9000, 10000, "USD"), position(18000, null, "USD")]);
    assert.equal(merged.holding.value_cents, 27000);
    assert.equal(merged.holding.native_value_cents, null);
    assert.equal(merged.holding.native_price_cents, null);
});

test("trading values in different currencies are never added", () => {
    const [merged] = metrics.mergedPositions([position(9000, 10000, "USD"), position(18000, 20000, "CHF")]);
    assert.equal(merged.holding.native_value_cents, null);
});

// Stichtag (#2782): what a past day does not know is hidden per depot, never shown or copied as 0.
const money = (cents, code) => `${(cents / 100).toFixed(2)} ${code}`;
const past = load("DepotMetrics.qml",
    ["has", "makeGain", "calculatedGain", "gainOf", "matchesValue", "priceBasis", "isBond", "assetGain", "nativeCurrency", "share",
     "displayName", "compositionKey", "makePositions", "mergedPositions", "lacksField", "positionsAcrossDepots", "compareNames", "sortedPositions",
     "dayChange",
     "importedCoin", "missingQuote", "subcent", "unitPrice", "clipboardLine", "tangibleGain", "tangibleAssets", "tangiblePositions"],
    { Fmt: { money }, Qt: { locale: () => undefined } });
const security = (isin, name, value, quantity, price) => ({
    holding: { isin, wkn: "", name, quantity: quantity ?? 0, current_price_cents: price ?? 0, purchase_price_cents: 0, value_cents: value,
               currency: "", custody_type: "", native_value_cents: null, native_price_cents: null, profit_loss_purchase_cents: null },
    classification: { asset_class: "equity" }, asset_item_id: null });
const WORLD = "IE00B4L5Y983", EM = "IE00BKM4GZ66";
// Alice's depot (1) knows quantity and price of the World ETF, Bob's (2) has its value only; both know the EM ETF
const depots = [{ id: 1 }, { id: 2 }];
const held = { 1: [security(WORLD, "World ETF", 50000, 5, 10000), security(EM, "EM ETF", 20000, 2, 10000)],
               2: [security(WORLD, "World ETF", 30000, null, null), security(EM, "EM ETF", 30000, 3, 10000)] };
const gaps = { unknownQuantityKeys: { 2: { [WORLD]: true } }, unknownPriceKeys: { 2: { [WORLD]: true } } };
const row = (rows, isin) => Array.from(rows).find(p => p.holding.isin === isin);

test("imported crypto keeps subcent prices and omits unavailable values when copied", () => {
    const coin = security("", "SHIB", 2000, 1000000, 0);
    coin.classification = { asset_class: "crypto", asset_class_source: "Import" };
    const [priced] = past.makePositions([coin]);
    assert.ok(past.clipboardLine(coin.holding, "EUR", priced).includes("< 0.01 EUR"));
    coin.holding.value_cents = 0;
    const [missing] = past.makePositions([coin]);
    assert.equal(missing.hidesValue, true);
    assert.equal(missing.hidesPrice, true);
    assert.equal(missing.hidesQuantity, false);
    assert.ok(!past.clipboardLine(coin.holding, "EUR", missing).includes("EUR"));
});

test("a confirmed coin without a quote never becomes a loss after reclassification", () => {
    const coin = security("", "BTC", 0, 2, 0);
    coin.holding.purchase_price_cents = 100;
    coin.holding.profit_loss_purchase_cents = -200;
    coin.classification = { security_key: "crypto:BTC", asset_class: "crypto", asset_class_source: "User" };
    const [missing] = past.makePositions([coin]);
    assert.ok(missing.hidesValue && missing.hidesPrice);
    assert.equal(missing.gain, null);
    assert.equal(past.assetGain(coin), null);
    coin.classification.asset_class = "equity";
    coin.holding.value_cents = 1;
    assert.equal(past.unitPrice(missing, coin.holding, "EUR"), "< 0.01 EUR");
    coin.classification.security_key = "isin:DE0000000000";
    coin.holding.value_cents = 0;
    assert.equal(past.assetGain(coin).cents, -200);
});

test("only an undated Bitvavo depot awaits its first valuation", () => {
    const { awaitingDepotValuation } = load("DepotMetrics.qml", ["awaitingDepotValuation"]);
    const depot = { connector: "Bitvavo", kind: "Brokerage", balance_date: "", balance_cents: 0 };
    assert.equal(awaitingDepotValuation(depot), true);
    assert.equal(awaitingDepotValuation({ ...depot, balance_date: "2026-01-05" }), false);
    assert.equal(awaitingDepotValuation({ ...depot, kind: "Checking" }), false);
    assert.equal(awaitingDepotValuation({ ...depot, connector: null }), false);
    assert.equal(awaitingDepotValuation(null), false);
});

test("depot footer distinguishes unknown valuations from zero and excludes hidden rows", () => {
    const coin = security("", "SHIB", 0, 123, 0);
    coin.classification = { asset_class: "crypto", asset_class_source: "Import" };
    const [missing] = past.makePositions([coin]);
    const [known] = past.makePositions([security(WORLD, "ETF", 5000, 1, 5000)]);
    const [zero] = past.makePositions([security(EM, "ETF", 0, 1, 0)]);
    const { footerTotals, missingValueText } = load("DepotMetrics.qml", ["importedCoin", "footerTotals", "missingValueText"]);
    assert.equal(missingValueText(missing), "Nicht verfügbar");
    assert.equal(missingValueText(known), "Keine historischen Daten");
    for (const [rows, value, share] of [[[missing], null, null], [[], 0, 0], [[zero], 0, null],
        [[known, missing], 5000, 1], [[{ ...known, hidesValue: true }], null, null]]) {
        const totals = footerTotals(rows);
        assert.equal(totals.value, value);
        assert.equal(totals.share, share);
    }
});

test("another depot's missing quantity never hides the figures of the depot shown", () => {
    const hers = row(past.positionsAcrossDepots([depots[0]], held, gaps), WORLD);
    assert.equal(hers.hidesQuantity, false);
    assert.equal(hers.hidesPrice, false);
    assert.equal(hers.holding.quantity, 5);
    const his = row(past.positionsAcrossDepots([depots[1]], held, gaps), WORLD);
    assert.equal(his.hidesQuantity, true);
    assert.equal(his.hidesPrice, true);
});

test("a merged row hides the quantity and price one of its depots lacks", () => {
    const rows = past.positionsAcrossDepots(depots, held, gaps);
    const world = row(rows, WORLD);
    assert.equal(world.holding.value_cents, 80000);
    assert.equal(world.hidesQuantity, true, "5 pieces next to the value of both depots would be wrong");
    assert.equal(world.hidesPrice, true);
    const em = row(rows, EM);
    assert.equal(em.hidesQuantity, false);
    assert.equal(em.holding.quantity, 5);
    // today (no snapshot) nothing is hidden
    assert.ok(Array.from(past.positionsAcrossDepots(depots, held, null)).every(p => !p.hidesQuantity && !p.hidesPrice));
});

test("the clipboard leaves out what the row hides instead of writing 0", () => {
    const rows = past.positionsAcrossDepots(depots, held, gaps);
    const world = row(rows, WORLD), em = row(rows, EM);
    assert.equal(past.clipboardLine(world.holding, "EUR", world), `World ETF · ${WORLD} · 800.00 EUR`);
    assert.equal(past.clipboardLine(em.holding, "EUR", em), `EM ETF · ${EM} · 5 × 100.00 EUR · 500.00 EUR`);
    assert.equal(past.clipboardLine(em.holding, "EUR"), `EM ETF · ${EM} · 5 × 100.00 EUR · 500.00 EUR`, "no position: all figures");
    assert.equal(past.clipboardLine(em.holding, "EUR", { hidesQuantity: true }), `EM ETF · ${EM} · 100.00 EUR · 500.00 EUR`);
});

test("a Sachwert without a valuation on the Stichtag shows no value, price, share or gain", () => {
    const item = (id, name, source, unit) => ({
        id, sold: false, setup: { name, price_source: source, quantity: 2, purchase_price_cents: 400000 },
        holding: { isin: "", wkn: "", name, quantity: 2, current_price_cents: unit, purchase_price_cents: 200000, value_cents: 2 * unit } });
    const items = [item(1, "Bild", "manual", 50000), item(2, "Goldmünze", "XAU", 0)];
    const rows = Array.from(past.tangiblePositions(items, [], { 2: true }));
    const gold = rows.find(p => p.asset.asset_item_id === 2), art = rows.find(p => p.asset.asset_item_id === 1);
    assert.equal(gold.hidesValue, true, "unknown, not 0,00 €");
    assert.equal(gold.hidesPrice, true);
    assert.equal(gold.gain, null, "a value of 0 must not turn into a total loss");
    assert.equal(gold.share, null);
    assert.equal(past.clipboardLine(gold.holding, "EUR", gold), "Goldmünze · 2");
    assert.equal(art.hidesValue, false);
    assert.equal(art.holding.value_cents, 100000);
    // an unknown value sorts behind every known one, in both directions
    for (const ascending of [true, false])
        assert.equal(Array.from(past.sortedPositions(rows, { key: "value", ascending })).at(-1).asset.asset_item_id, 2);
    // today's view of the same items keeps its figures
    assert.ok(Array.from(past.tangiblePositions(items, [])).every(p => !p.hidesValue));
});

// A holding without ISIN/WKN is keyed by its name, and "constructor" is a name too.
const wealth = load("WealthView.qml", ["addOpt", "aggregate", "knownCents", "lacksAll"], { DepotMetrics: past });
const named = (name, value, quantity) => security("", name, value, quantity, 10000);

test("a holding named like an Object member neither vanishes nor counts as incomplete", () => {
    const perDepot = { 1: [named("constructor", 50000, 5), named("toString", 20000, 2)], 2: [named("constructor", 30000, 3)] };
    // depot 2 has no gaps at all, depot 1 only for another holding
    const noGaps = { unknownQuantityKeys: { 1: Object.assign(Object.create(null), { other: true }) }, unknownPriceKeys: Object.create(null) };
    const rows = Array.from(past.positionsAcrossDepots(depots, perDepot, noGaps));
    const merged = rows.find(p => p.holding.name === "constructor");
    assert.equal(merged.holding.value_cents, 80000);
    assert.equal(merged.holding.quantity, 8);
    assert.equal(merged.hidesQuantity, false, "Object.prototype.constructor is no missing quantity");
    assert.equal(merged.hidesPrice, false);
    assert.equal(past.lacksField(noGaps.unknownQuantityKeys, 1, "constructor"), false);
    assert.equal(past.lacksField(noGaps.unknownQuantityKeys, 1, "other"), true);

    const lacks = (i, h) => past.lacksField(noGaps.unknownQuantityKeys, depots[i].id, past.compositionKey(h));
    const all = Array.from(wealth.aggregate(depots.map(d => perDepot[d.id].map(a => a.holding)), lacks));
    assert.deepEqual(all.map(p => p.id).sort(), ["constructor", "toString"], "both holdings are listed");
    const sum = all.find(p => p.id === "constructor");
    assert.equal(sum.valueCents, 80000);
    assert.equal(sum.quantity, 8);
    assert.equal(sum.quantityKnown, true);
});

test("a class of unvalued Sachwerte only has no total, a genuine 0 stays a figure", () => {
    const row = (cents, valueUnknown) => ({ cents, valueUnknown });
    assert.equal(wealth.knownCents([row(0, true), row(0, true)]), null);
    assert.equal(wealth.knownCents([row(0, true), row(500, false)]), 500);
    assert.equal(wealth.knownCents([row(0, false)]), 0);
    assert.equal(wealth.knownCents([]), 0);
});

test("a tab or an owner whose accounts are all missing on the Stichtag has no total", () => {
    const tab = (securities) => ({ cash: [], securities, tangibles: [], liabilities: [] });
    const depot = { id: 1 };
    // Alice's only depot is missing: her chip and the class total say so
    assert.equal(wealth.lacksAll(tab([]), [depot]), true);
    assert.equal(wealth.knownCents([], true), null);
    // Bob's depot is known and empty: a genuine 0,00 €
    assert.equal(wealth.lacksAll(tab([depot]), []), false);
    assert.equal(wealth.knownCents([], false), 0);
    // one known account next to a missing one is a total; nothing missing is one too
    assert.equal(wealth.lacksAll(tab([depot]), [{ id: 2 }]), false);
    assert.equal(wealth.lacksAll(tab([]), []), false);
});

test("hiding the only valued item of a Sachwerte account leaves no total, not 0,00 €", () => {
    const account = { id: 40 };
    const tab = { cash: [], securities: [], tangibles: [account], liabilities: [] };
    const house = { asset_item_id: 3 }, art = { asset_item_id: 2 };
    const unvalued = Object.assign(Object.create(null), { 2: true });
    // "Direkt gehaltene Immobilien ausblenden": only the art without a valuation is left
    assert.equal(wealth.lacksAll(tab, [], { 40: [art] }, unvalued), true);
    assert.equal(wealth.knownCents([{ cents: 0, valueUnknown: true }], false), null, "the class total agrees");
    // with the house shown the account has a value
    assert.equal(wealth.lacksAll(tab, [], { 40: [house, art] }, unvalued), false);
    // an account that held nothing that day is a known 0,00 €; today (no snapshot) nothing is unvalued
    assert.equal(wealth.lacksAll(tab, [], { 40: [] }, unvalued), false);
    assert.equal(wealth.lacksAll(tab, [], { 40: [art] }, null), false);
});

test("a liability the total leaves out is no known value either", () => {
    const art = { asset_item_id: 2 };
    const unvalued = Object.assign(Object.create(null), { 2: true });
    const tab = (card) => ({ cash: [], securities: [], tangibles: [{ id: 40 }], liabilities: [card] });
    // "Kredite und Karten abziehen" off and the only valued Sachwert hidden: the card's debt is
    // no part of the total, so the headline agrees with the class total ("Keine Daten", not 0,00 €)
    assert.equal(wealth.lacksAll(tab({ balance_cents: -2000 }), [], { 40: [art] }, unvalued, false), true);
    // with the debts deducted the card is a known contributor: a total
    assert.equal(wealth.lacksAll(tab({ balance_cents: -2000 }), [], { 40: [art] }, unvalued, true), false);
    // a card with credit stays an asset without the deduction, a debt-free one a known 0,00 €
    assert.equal(wealth.lacksAll(tab({ balance_cents: 500 }), [], { 40: [art] }, unvalued, false), false);
    assert.equal(wealth.lacksAll(tab({ balance_cents: 0 }), [], { 40: [art] }, unvalued, false), false);
});

test("copyHoldings blocks clipboard writes in privacy mode or with a locked vault and all holdings copyAll handlers use it", () => {
    const sentinel = "SENTINEL_CLIPBOARD";
    const state = { privacy: false, unlocked: true, clipboard: sentinel };
    const appModelSource = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
    const marker = "function copyHoldings(";
    assert.ok(appModelSource.includes(marker), "AppModel.qml defines copyHoldings");
    const start = appModelSource.indexOf("{", appModelSource.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < appModelSource.length; end++) {
        if (appModelSource[end] === "{") depth++;
        if (appModelSource[end] === "}") depth--;
    }
    const fnBody = appModelSource.slice(appModelSource.indexOf(marker), end);
    const ctx = {
        get exportAllowed() { return !state.privacy && state.unlocked; },
        copyToClipboard: (s) => { state.clipboard = s; },
    };
    vm.runInNewContext(`${fnBody}\nthis.copyHoldings = copyHoldings;`, ctx);

    // Privacy mode on -> rejected, clipboard sentinel unchanged
    state.privacy = true; state.unlocked = true; state.clipboard = sentinel;
    assert.equal(ctx.copyHoldings("World ETF · 800,00 €"), false);
    assert.equal(state.clipboard, sentinel);

    // Locked vault -> rejected, clipboard sentinel unchanged
    state.privacy = false; state.unlocked = false; state.clipboard = sentinel;
    assert.equal(ctx.copyHoldings("World ETF · 800,00 €"), false);
    assert.equal(state.clipboard, sentinel);

    // Unlocked + privacy mode off -> allowed
    state.privacy = false; state.unlocked = true; state.clipboard = sentinel;
    assert.equal(ctx.copyHoldings("World ETF · 800,00 €"), true);
    assert.equal(state.clipboard, "World ETF · 800,00 €");

    // Every holdings onCopyAll handler routes through AppModel.copyHoldings (never raw copyToClipboard)
    for (const qml of ["WealthView.qml", "DepotDetailView.qml", "TangibleAccountDetailView.qml"]) {
        const src = readFileSync(new URL(`../qml/${qml}`, import.meta.url), "utf8");
        const handlers = src.match(/onCopyAll:[^\n]+/g) || [];
        assert.ok(handlers.length > 0, `${qml} has onCopyAll handler(s)`);
        for (const h of handlers) {
            assert.ok(h.includes("AppModel.copyHoldings("), `${qml}: ${h}`);
            assert.ok(!h.includes("copyToClipboard("), `${qml} must not bypass copyHoldings: ${h}`);
        }
    }
});

// Helper emulating Qt's qsTr("...%1...").arg(x) chain in Node VM tests.
function qtTr(s) {
    let idx = 1;
    const wrap = (str) => Object.assign(new String(str), {
        arg(v) { return wrap(str.replace(`%${idx++}`, String(v))); },
        toString() { return str; },
        valueOf() { return str; },
    });
    return wrap(s);
}

test("AppModel activeInHeader, chartAccountIDs, historyRequest and publishHistory preserve currency, Order accounts and selection", () => {
    const eurCheck = { id: 1, currency: "EUR", kind: "Checking", in_total: true, in_history: true, archived_unix: null };
    const eurOrder = { id: 2, currency: "EUR", kind: "Order", in_total: false, in_history: false, archived_unix: null };
    const archOrder = { id: 3, currency: "EUR", kind: "Order", in_total: false, in_history: false, archived_unix: 1700000000 };
    const usdCheck = { id: 4, currency: "USD", kind: "Checking", in_total: true, in_history: true, archived_unix: null };
    const exclEur = { id: 5, currency: "EUR", kind: "Checking", in_total: false, in_history: false, archived_unix: null };
    const archEur = { id: 6, currency: "EUR", kind: "Checking", in_total: false, in_history: true, archived_unix: 1700000000 };
    const byId = Object.fromEntries([eurCheck, eurOrder, archOrder, usdCheck, exclEur, archEur].map(a => [a.id, a]));
    const bankMap = {
        mixed: { id: "mixed", accounts: [eurCheck, eurOrder, archOrder, archEur] },
        orderOnly: { id: "orderOnly", accounts: [eurOrder, archOrder] },
        usdOnly: { id: "usdOnly", accounts: [usdCheck, exclEur] },
    };
    const state = {
        sidebarSelection: "bank:mixed",
        groups: [{ id: 10, accounts: [eurCheck, eurOrder, archOrder, exclEur] }],
        allAccounts: Object.values(byId),
        liquidAccounts: [eurCheck],
        accountsByID: byId,
        history: [],
        historyCurrency: "EUR",
        historySelection: "",
        historyCreditSnapshot: null,
        bankGroup: (k) => bankMap[k] || null,
        userGroupHistoryAccounts: () => ({ active: [usdCheck], eligible: [usdCheck, archEur] }),
        periodRange: () => ["2026-01-01", "2026-03-01"],
        // Use the same pure Fmt functions as AppModel, not a second implementation.
        Fmt: load("Fmt.qml", ["date", "iso", "visaUsedCredit", "usedCreditHistorySnapshot", "sameUsedCreditHistorySnapshot"]),
    };
    const ctx = {
        get sidebarSelection() { return state.sidebarSelection; },
        get history() { return state.history; },
        set history(v) { state.history = v; },
        get historyCurrency() { return state.historyCurrency; },
        set historyCurrency(v) { state.historyCurrency = v; },
        get historySelection() { return state.historySelection; },
        set historySelection(v) { state.historySelection = v; },
        get historyCreditSnapshot() { return state.historyCreditSnapshot; },
        set historyCreditSnapshot(v) { state.historyCreditSnapshot = v; },
        groups: state.groups,
        allAccounts: state.allAccounts,
        liquidAccounts: state.liquidAccounts,
        accountsByID: state.accountsByID,
        bankGroup: state.bankGroup,
        userGroupHistoryAccounts: state.userGroupHistoryAccounts,
        periodRange: state.periodRange,
        Fmt: state.Fmt,
    };
    const appSource = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
    const extractFn = (name) => {
        const marker = `function ${name}(`;
        const start = appSource.indexOf("{", appSource.indexOf(marker));
        let depth = 1, end = start + 1;
        for (; depth && end < appSource.length; end++) {
            if (appSource[end] === "{") depth++;
            if (appSource[end] === "}") depth--;
        }
        return appSource.slice(appSource.indexOf(marker), end);
    };
    const fnNames = ["activeInHeader", "chartAccountIDs", "historySelectionIDs", "historyRequest", "trimHistory", "publishHistory"];
    vm.runInNewContext(fnNames.map(extractFn).join("\n") + `\nthis.f = { ${fnNames.join(", ")} }`, ctx);
    const app = ctx.f;

    // Active Order accounts stay included in bank and kind group header/pie accounts; archived Order accounts stay out.
    assert.equal(app.activeInHeader(eurOrder), true);
    assert.equal(app.activeInHeader(archOrder), false);
    assert.equal(app.activeInHeader(exclEur), false);
    assert.deepEqual(Array.from(app.chartAccountIDs()), [1, 2]);
    state.sidebarSelection = "bank:orderOnly";
    assert.deepEqual(Array.from(app.chartAccountIDs()), [2]);
    state.sidebarSelection = "group:10";
    assert.deepEqual(Array.from(app.chartAccountIDs()), [1, 2]);
    state.sidebarSelection = "bank:usdOnly";
    assert.deepEqual(Array.from(app.chartAccountIDs()), [4]);

    // historyRequest selects aggregate=false only for single accounts and preserves USD currency on single-account/single-USD groups.
    state.sidebarSelection = "account:4";
    const singleReq = app.historyRequest();
    assert.equal(singleReq.aggregate, false);
    assert.equal(singleReq.currency, "USD");
    assert.equal(singleReq.selection, "account:4");
    assert.deepEqual(Array.from(singleReq.credit.ids), [4]);
    assert.equal(singleReq.credit.currency, "USD");
    assert.equal(singleReq.credit.entries.length, 0);

    state.sidebarSelection = "bank:mixed";
    const bankReq = app.historyRequest();
    assert.equal(bankReq.aggregate, true);
    assert.deepEqual(Array.from(bankReq.ids), [1, 6]);
    assert.equal(bankReq.currency, "EUR");
    assert.equal(bankReq.selection, "bank:mixed");
    assert.deepEqual(Array.from(bankReq.credit.ids), [1, 6]);

    // publishHistory keeps the request's currency & selection even after sidebarSelection moved elsewhere.
    // Previously retained issuer metadata must not survive the mismatched publication.
    state.historyCreditSnapshot = singleReq.credit;
    state.sidebarSelection = "bank:mixed";
    app.publishHistory({points: [{ date: "2026-02-01", balance_cents: 12300 }], active_account_ids: [4], contributions: []}, ["2026-01-01", "2026-03-01"], singleReq);
    assert.equal(state.historyCurrency, "USD");
    assert.equal(state.historySelection, "account:4");
    assert.equal(state.history.length, 1);
    assert.equal(state.historyCreditSnapshot, null);
});

test("DepotValueChart accessibleSummary handles unknown-only, covered zero and amount redaction toggles", () => {
    const chart = load("DepotValueChart.qml", ["accessibleSummary"], {
        DepotValueHistory: history,
        Fmt: { money },
        qsTr: qtTr,
    });
    const unknownOnly = [point("2026-03-01", 0, 0, 1)];
    assert.equal(String(chart.accessibleSummary(unknownOnly, "EUR", false)), "");

    const coveredZero = [point("2026-03-01", 80000, 1, 1), point("2026-03-02", 0, 1, 1)];
    const announced = String(chart.accessibleSummary(coveredZero, "EUR", false));
    assert.ok(announced.includes("800.00 EUR") && announced.includes("0.00 EUR"), announced);
    assert.equal(String(chart.accessibleSummary(coveredZero, "EUR", true)), "");
    // Toggling redaction back off restores the announcement for the same points.
    assert.equal(String(chart.accessibleSummary(coveredZero, "EUR", false)), announced);
});

test("BalanceChart accessibleDescription formats EUR and USD points and suppresses on amount redaction", () => {
    const bc = load("BalanceChart.qml", ["accessibleDescription"], { Fmt: { money }, qsTr: qtTr });
    const pts = [{ date: "2026-03-01", balance_cents: 125000 }];
    const bars = [{ average: 120000, closing: 125000 }];
    assert.equal(String(bc.accessibleDescription(0, false, pts, bars, "EUR", false, "1. März")), "1. März: 1250.00 EUR");
    assert.equal(String(bc.accessibleDescription(0, false, pts, bars, "USD", false, "1. März")), "1. März: 1250.00 USD");
    assert.equal(String(bc.accessibleDescription(0, true, pts, bars, "USD", false, "März")), "März: Ø 1200.00 USD, Ende 1250.00 USD");
    assert.equal(String(bc.accessibleDescription(0, false, pts, bars, "USD", true, "1. März")), "");
    assert.equal(String(bc.accessibleDescription(0, true, pts, bars, "EUR", true, "März")), "");
});

test("HeaderPieChart queryCurrency and entryDescription preserve single-account currency and redaction", () => {
    let redacted = false;
    const pie = load("HeaderPieChart.qml", ["queryCurrency", "entryDescription"], {
        Fmt: { money },
        AppModel: { masking: (text, flag) => (redacted && flag ? "•••" : text) },
    });
    const byId = { 1: { id: 1, currency: "EUR" }, 4: { id: 4, currency: "USD" } };
    assert.equal(pie.queryCurrency([4], byId), "USD");
    assert.equal(pie.queryCurrency([1, 4], byId), "EUR");
    assert.equal(pie.queryCurrency([-1], byId), "EUR");

    redacted = false;
    assert.equal(pie.entryDescription(4500, "USD", "50,0 %", 1), "45.00 USD · 50,0 %");
    assert.equal(pie.entryDescription(4500, "EUR", "50,0 %", 1), "45.00 EUR · 50,0 %");
    redacted = true;
    assert.equal(pie.entryDescription(4500, "USD", "50,0 %", 1), "•••");
});

// Wertverlauf in % (#2908, DepotValueHistory.percentChange): the change since the start of the period
test("the % line continues across a joining depot instead of jumping", () => {
    const points = [point("2026-01-01", 10000, 1), point("2026-01-02", 11000, 1),
                    point("2026-01-03", 31000, 2), point("2026-01-04", 31000 * 1.1, 2)];
    const p = history.percentChange(points);
    assert.equal(p["2026-01-01"], 0);
    assert.ok(Math.abs(p["2026-01-02"] - 10) < 1e-9);
    // the second depot joins: the line goes on from +10 %, not from +210 %
    assert.ok(Math.abs(p["2026-01-03"] - 10) < 1e-9, String(p["2026-01-03"]));
    assert.ok(Math.abs(p["2026-01-04"] - 21) < 1e-9, String(p["2026-01-04"]));
    // the amount of change stops at the join: that step is the new depot's value
    assert.equal(history.changeIn(points[2], points), null);
});

test("no % line when a stretch starts at zero or below; unvalued days are skipped", () => {
    assert.equal(history.percentChange([point("2026-01-01", 0, 1, 1), point("2026-01-02", 500, 1, 1)]), null);
    const p = history.percentChange([point("2026-01-01", 0, 0, 1), point("2026-01-02", 2000, 1, 1), point("2026-01-03", 1000, 1, 1)]);
    assert.equal(p["2026-01-01"], undefined, "a day without a value has no percentage");
    assert.equal(p["2026-01-03"], -50);
});

test("percent axis labels get the decimals that tell neighbouring ticks apart", () => {
    assert.equal(history.axisDigits([0, 5, 10]), 0);
    assert.equal(history.axisDigits([0, 2.5, 5]), 1);
    assert.equal(history.axisDigits([0.25, 0.5, 0.75]), 2);
    assert.equal(history.axisDigits([3]), 0);
});
