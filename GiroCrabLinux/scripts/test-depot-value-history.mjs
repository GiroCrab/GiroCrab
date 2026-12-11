// Depot value history (#578, #761): the pure QML functions of DepotValueHistory.qml and the
// merged positions of DepotMetrics.qml, run in node.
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

const history = load("DepotValueHistory.qml", ["drawn", "segments"]);
/// Dates of points from the other context, as an array of this one.
const dates = (points) => Array.from(points, p => p.date);
const point = (date, value, covered, total = 2) => ({ date, value_cents: value, covered_depots: covered, total_depots: total });

test("an unchanged partial stretch keeps its last day before full coverage starts", () => {
    const january = Array.from({ length: 31 }, (_, i) => point(`2026-01-${String(i + 1).padStart(2, "0")}`, 1000, 1));
    const february = [point("2026-02-01", 2500, 2), point("2026-02-02", 2600, 2)];
    const segments = history.segments(history.drawn([...january, ...february]));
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
     "clipboardLine", "tangibleGain", "tangibleAssets", "tangiblePositions"],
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
