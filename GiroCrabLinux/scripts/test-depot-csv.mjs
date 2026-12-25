import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Depot-CSV-Export (DepotCSV.qml, DepotCSV.swift): Positionen und Aktivitäten, wie sie gezeigt werden;
// UTF-8 mit BOM, Semikolon, Dezimalkomma, CRLF, Schutz vor Tabellenformeln.
const read = name => readFileSync(new URL(`../qml/${name}.qml`, import.meta.url), "utf8");
function extract(source, name) {
    const start = source.indexOf(`function ${name}(`);
    assert.ok(start >= 0, name);
    let depth = 0;
    for (let i = source.indexOf("{", start); i < source.length; i++) {
        if (source[i] === "{") depth++;
        else if (source[i] === "}" && --depth === 0) return source.slice(start, i + 1);
    }
    throw new Error(name);
}
const metrics = read("DepotMetrics");
const ctx = { qsTr: s => s, AssetClassification: { classTitle: k => ({ equity: "Aktien", bond: "Anleihen" })[k], instrumentTitle: k => ({ etf: "ETF", direct: "Direktanlage" })[k] } };
vm.createContext(ctx);
vm.runInContext(`var DepotMetrics = { ${["kindTitle", "feeCents", "taxCents", "nativeCurrency", "has"].map(f => extract(metrics, f).replace(/^function /, "")).join(", ")} }`, ctx);
for (const f of ["importedCoin", "subcent"]) vm.runInContext(extract(metrics, f), ctx);
ctx.DepotMetrics.subcent = ctx.subcent;
const csv = read("DepotCSV");
for (const f of ["field", "filename", "amount", "quantity", "percent", "documentOf", "activities", "positions", "priceColumns"])
    vm.runInContext(extract(csv, f), ctx);

const lines = text => { assert.ok(text.startsWith("﻿")); assert.ok(text.endsWith("\r\n")); return text.slice(1, -2).split("\r\n") };

test("texts: formulas are defused, separators quoted, line breaks flattened", () => {
    assert.equal(ctx.field("=SUMME(A1)"), "'=SUMME(A1)");
    assert.equal(ctx.field("-5 Stück"), "'-5 Stück");
    assert.equal(ctx.field("-5", false), "-5");
    assert.equal(ctx.field("A;B \"C\""), "\"A;B \"\"C\"\"\"");
    assert.equal(ctx.field("Zeile\r\nzwei"), "Zeile  zwei");
    assert.equal(ctx.field(""), "");
});

test("numbers: decimal comma without grouping, quantities without trailing zeros", () => {
    assert.equal(ctx.amount(-123456), "-1234,56");
    assert.equal(ctx.amount(5), "0,05");
    assert.equal(ctx.amount(0), "0,00");
    assert.equal(ctx.quantity(12.5), "12,5");
    assert.equal(ctx.quantity(10), "10");
    assert.equal(ctx.quantity(0.1234567), "0,123457");
    assert.equal(ctx.percent(-3.456), "-3,46");
});

test("file name: account cleaned, kind and day", () => {
    assert.equal(ctx.filename("Welt Depot/ETF", "Positionen", null, new Date(2026, 11, 7)), "Welt-Depot-ETF_Positionen_2026-12-07");
    assert.equal(ctx.filename(" / ", "Aktivitaeten", 2025, new Date(2026, 0, 31)), "Depot_Aktivitaeten_2025_2026-01-31");
    // the name becomes part of a file URL: "#" would cut it off there
    assert.equal(ctx.filename("Depot #2 50%?", "Positionen", null, new Date(2026, 0, 31)), "Depot-2-50_Positionen_2026-01-31");
});

test("activities: kind, fee and tax figures, the account currency where the row has none", () => {
    const t = (o) => Object.assign({ booking_date: "2026-03-02", name: "Welt ETF", isin: "IE00B4L5Y983", wkn: "", direction: "Buy", quantity: 1.5,
                                     price_cents: 8000, currency: "", value_cents: -12000, fees_cents: 150, taxes_cents: 0, booking_text: "Sparplan" }, o);
    const out = lines(ctx.activities([t({}), t({ direction: "Tax", value_cents: -420, fees_cents: 0, quantity: 0, price_cents: 0, currency: "USD", booking_text: "=1+1" })], "EUR"));
    assert.equal(out[0], "Datum;Wertpapier;ISIN;WKN;Art;Menge;Kurs;Bruttobetrag;Gebühren;Steuern;Währung;Buchungstext");
    assert.equal(out[1], "2026-03-02;Welt ETF;IE00B4L5Y983;;Kauf;1,5;80,00;-120,00;1,50;0,00;EUR;Sparplan");
    assert.equal(out[2], "2026-03-02;Welt ETF;IE00B4L5Y983;;Steuer;0;0,00;-4,20;0,00;4,20;USD;'=1+1");
});

test("positions: bond prices in percent, own currency, hidden prices and gains stay empty", () => {
    const pos = (h, o) => Object.assign({ displayName: h.name, holding: Object.assign({ isin: "DE0001", wkn: "", quantity: 10, value_cents: 100000,
        purchase_price_cents: 9000, current_price_cents: 10000, currency: "EUR" }, h), basis: "perUnit", hidesPrice: false,
        gain: { cents: 10000, percent: 11.111 }, asset: { classification: { asset_class: "equity", instrument: "etf" } } }, o);
    const out = lines(ctx.positions([
        pos({ name: "Fonds" }),
        pos({ name: "Anleihe", quantity: 5000, current_price_cents: 9850, purchase_price_cents: 0, value_cents: 492500 },
            { basis: "percentOfNominal", gain: null, asset: { classification: { asset_class: "bond", instrument: "direct" } } }),
        pos({ name: "US-Aktie", currency: "USD", native_price_cents: 11000, native_purchase_price_cents: null }, { gain: { cents: -500, percent: null } }),
        pos({ name: "Ohne Kurs" }, { hidesPrice: true })
    ], "EUR"));
    assert.equal(out[0], "Wertpapier;ISIN;WKN;Menge;Mengeneinheit;Einstandskurs;Kurs;Kurseinheit;Wert;Gewinn/Verlust;Gewinn/Verlust %;Anlageklasse;Instrument;Währung");
    assert.equal(out[1], "Fonds;DE0001;;10;Stück;90,00;100,00;EUR;1000,00;100,00;11,11;Aktien;ETF;EUR");
    assert.equal(out[2], "Anleihe;DE0001;;5000;Nominal;;98,50;%;4925,00;;;Anleihen;Direktanlage;EUR");
    assert.equal(out[3], "US-Aktie;DE0001;;10;Stück;;110,00;USD;1000,00;-5,00;;Aktien;ETF;EUR");
    assert.equal(out[4], "Ohne Kurs;DE0001;;10;Stück;;;;1000,00;100,00;11,11;Aktien;ETF;EUR");
});

test("positions leave unavailable values and subcent prices empty", () => {
    const coin = { displayName: "SHIB", holding: { name: "SHIB", quantity: 1000000, value_cents: 0, current_price_cents: 0 },
                   asset: { classification: { asset_class: "crypto", asset_class_source: "Import" } } };
    const missing = { ...coin, hidesValue: true, hidesPrice: true };
    const priced = { ...coin, holding: { ...coin.holding, value_cents: 2000 } };
    const out = lines(ctx.positions([missing, priced], "EUR"));
    assert.deepEqual(out[1].split(";").slice(5, 11), ["", "", "", "", "", ""]);
    assert.deepEqual(out[2].split(";").slice(5, 11), ["", "", "", "20,00", "", ""]);
});

test("ISIN and WKN come from the bank: they get the formula guard too", () => {
    const out = lines(ctx.activities([{ booking_date: "2026-01-02", name: "X", isin: "=1+1", wkn: "@A", direction: "Buy", quantity: 1, price_cents: 100,
                                        currency: "EUR", value_cents: 100, fees_cents: 0, taxes_cents: 0, booking_text: "" }], "EUR"));
    assert.equal(out[1], "2026-01-02;X;'=1+1;'@A;Kauf;1;1,00;1,00;0,00;0,00;EUR;");
});

test("currencies come from the bank as well: guarded like every other text", () => {
    const out = lines(ctx.activities([{ booking_date: "2026-01-02", name: "X", isin: "", wkn: "", direction: "Buy", quantity: 1, price_cents: 100,
                                        currency: "=CMD", value_cents: 100, fees_cents: 0, taxes_cents: 0, booking_text: "" }], "EUR"));
    assert.equal(out[1], "2026-01-02;X;;;Kauf;1;1,00;1,00;0,00;0,00;'=CMD;");
});
