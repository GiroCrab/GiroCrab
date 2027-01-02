import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// An account whose balance no bank has reported yet (`balance_unknown`): "—", never 0,00 €.
const read = name => readFileSync(new URL(`../qml/${name}`, import.meta.url), "utf8");
function body(source, marker) {
    const at = source.indexOf(marker);
    assert.ok(at >= 0, marker);
    const start = source.indexOf("{", at + marker.length - 1);
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return source.slice(start + 1, end - 1);
}
const fmt = read("Fmt.qml"), model = read("AppModel.qml"), wealth = read("WealthView.qml"), header = read("StreamHeaderCard.qml");
const fn = (source, signature) => `function ${signature} {${body(source, `function ${signature} {`)}}`;
function context(extra = {}) {
    const ctx = vm.createContext({ qsTr: s => s, prefs: { includeLiabilities: true }, ...extra });
    vm.runInContext(`function money(c, code) { return c + " " + (code || "EUR") }
        ${fn(fmt, "hasUnknown(accounts, code)")}
        ${fn(fmt, "balance(a)")}
        ${fn(fmt, "sum(cents, code, accounts)")}
        var Fmt = { money, hasUnknown, balance, sum, adjustUsedCredit: c => c }`, ctx);
    return ctx;
}
const account = (cents, o = {}) => ({ kind: "Checking", currency: "EUR", balance_cents: cents, balance_unknown: false,
                                      in_total: true, archived_unix: null, ...o });
const unknown = (o = {}) => account(0, { balance_unknown: true, ...o });

test("an unknown balance is a dash, a reported zero stays money", () => {
    const { Fmt } = context();
    assert.equal(Fmt.balance(unknown()), "—");
    assert.equal(Fmt.balance(account(0)), "0 EUR");
    assert.equal(Fmt.sum(500, "EUR", [account(500), unknown()]), "—");
    assert.equal(Fmt.sum(500, "EUR", [account(500), account(0)]), "500 EUR");
});

test("only the sum of the account's own currency is unknown", () => {
    const { Fmt } = context();
    const accounts = [account(500, { currency: "" }), unknown({ currency: "usd" })];
    assert.equal(Fmt.sum(500, "EUR", accounts), "500 EUR");
    assert.equal(Fmt.sum(0, "USD", accounts), "—");
});

test("a foreign account without a known balance stays visible in the overall totals", () => {
    const ctx = context({ allAccounts: [account(500), unknown({ currency: "USD" }), account(0, { currency: "CHF" })] });
    vm.runInContext(fn(model, "accountTotals(showUsedCredit)"), ctx);
    assert.deepEqual(JSON.parse(JSON.stringify(ctx.accountTotals(false))).map(t => t.currency), ["USD", "EUR"]);
});

test("the repayment of a loan needs a balance", () => {
    const repaid = (file, prefix) => a => {
        const source = read(file);
        const ctx = context({ account: a, initial: 1000, OfflineAccounts: { isOffline: () => false } });
        return vm.runInContext(prefix === "row"
            ? source.slice(source.indexOf("property var repaid:") + 20, source.indexOf("/// Bank name (or"))
            : `(() => {${body(source, "readonly property var repaid: {")}})()`, ctx);
    };
    for (const of of [repaid("AccountRow.qml", "row"), repaid("LoanProgressCard.qml", "card")]) {
        assert.equal(of(account(-250, { kind: "Loan", initial_balance_cents: 1000 })), 0.75);
        assert.equal(of(unknown({ kind: "Loan", initial_balance_cents: 1000 })), null);
    }
});

test("a card does not show its whole line as available", () => {
    const ctx = context();
    vm.runInContext(`String.prototype.arg = function (v) { return this.replace(/%\\d/, v) }; ${fn(header, "creditLine(a)")}`, ctx);
    const line = { credit_limit_cents: 5000, available_credit_cents: null };
    assert.equal(ctx.creditLine(account(-1000, line)), "Verfügbar 4000 EUR von 5000 EUR");
    assert.equal(ctx.creditLine(unknown(line)), "");
    assert.equal(ctx.creditLine(unknown({ ...line, available_credit_cents: 3000 })), "Verfügbar 3000 EUR von 5000 EUR");
});

test("the header says so for an account and for a sum", () => {
    const at = header.indexOf("property bool balanceUnknown:") + "property bool balanceUnknown:".length;
    const source = header.slice(at, header.indexOf("readonly property", at));
    const shown = (account, accounts, split = null) => vm.runInContext(source, context({ account, selectedItem: null, usesVisaHeader: false,
        AppModel: { displayHeaderAccounts: accounts, displayHeaderTotalSplit: split } }));
    assert.equal(shown(unknown(), []), true);
    assert.equal(shown(account(0), []), false);
    assert.equal(shown(null, [account(5), unknown()]), true);
    assert.equal(shown(null, [account(5), unknown({ currency: "USD" })], { currency: "EUR" }), false);
});

test("net worth, assets and debts follow the accounts they sum", () => {
    const ctx = context();
    vm.runInContext(["summarize(b, foreign)", "netCents(s)", "netText(s)"].map(s => fn(wealth, s)).join("\n"), ctx);
    const view = o => ctx.summarize({ cash: [account(900)], securities: [], tangibles: [], liabilities: [account(-300, { kind: "Loan" })], ...o }, 0);
    assert.equal(ctx.netText(view({})), "600 EUR");
    assert.equal(ctx.netText(view({ cash: [account(900), unknown()] })), "—");
    const debts = view({ liabilities: [unknown({ kind: "Loan" })] });
    assert.deepEqual([debts.unknownGross, debts.unknownLiabilities, ctx.netText(debts)], [false, true, "—"]);
    ctx.prefs.includeLiabilities = false;
    assert.equal(ctx.netText(debts), "900 EUR");
});

test("the views format balances through these helpers", () => {
    for (const [file, marker] of [["AccountRow.qml", "Fmt.balance(row.account)"], ["BookingStreamView.qml", "Fmt.balance(nh.account)"],
                                  ["WealthView.qml", "Fmt.balance(modelData)"], ["WealthView.qml", "wv.netText(sc.s)"]])
        assert.ok(read(file).includes(marker), `${file}: ${marker}`);
    assert.equal(read("SidebarView.qml").match(/text: Fmt\.sum\(/g).length, 3);
    for (const file of ["SidebarView.qml", "StreamHeaderCard.qml", "AssetHeaderCard.qml"])
        assert.match(read(file), /qsTr\("Kontostand"\); enabled: .*balance_unknown/);
});
