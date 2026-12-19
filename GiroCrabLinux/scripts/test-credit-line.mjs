import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Kontokopf (#1143, #2626): "Verfügbar X von Y" of a card (BalanceHeaderView.swift › balanceSummary)
const source = readFileSync(new URL("../qml/StreamHeaderCard.qml", import.meta.url), "utf8");
const fmtSource = readFileSync(new URL("../qml/Fmt.qml", import.meta.url), "utf8");
const rowSource = readFileSync(new URL("../qml/AccountRow.qml", import.meta.url), "utf8");
const modelSource = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function bodyAfter(marker, file = source) {
    assert.ok(file.includes(marker), marker);
    const start = file.indexOf("{", file.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < file.length; end++) {
        if (file[end] === "{") depth++;
        if (file[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return file.slice(start + 1, end - 1);
}
const ctx = { qsTr: s => s, Fmt: { money: (c, cur) => `${c} ${cur}` } };
vm.createContext(ctx);
vm.runInContext(`String.prototype.arg = function (v) { return this.replace(/%\\d/, v) };
function creditLine(a) {${bodyAfter("function creditLine(a)")}}
function visaUsedCredit(a, enabled) {${bodyAfter("function visaUsedCredit(a, enabled)", fmtSource)}}
function adjustUsedCredit(cents, currency, accounts, enabled) {${bodyAfter("function adjustUsedCredit(cents, currency, accounts, enabled)", fmtSource)}}
function displayUsedCreditHistory(points, today, currency, accounts, enabled) {${bodyAfter("function displayUsedCreditHistory(points, today, currency, accounts, enabled)", fmtSource)}}`, ctx);
const card = (o = {}) => ({ balance_cents: -12000, currency: "EUR", credit_limit_cents: null, available_credit_cents: null, ...o });

test("display totals use signed debt and leave booked values and other currencies alone", () => {
    const visa = card({connector: "AmazonVisa", balance_cents: -70000, credit_limit_cents: 500000, available_credit_cents: 425000});
    const amex = {...visa, connector: "AmericanExpress"};
    const archived = {...visa, archived_unix: 1};
    assert.equal(ctx.adjustUsedCredit(130000, "EUR", [visa, amex, archived], true), 125000);
    assert.equal(ctx.adjustUsedCredit(130000, "EUR", [visa], false), 130000);
    assert.equal(ctx.adjustUsedCredit(130000, "USD", [visa], true), 130000);
    assert.equal(ctx.adjustUsedCredit(130000, "EUR", [{...visa, available_credit_cents: null}], true), 130000);
    assert.equal(visa.balance_cents, -70000);
});
test("only today's point reflects authorizations; the source history stays unchanged", () => {
    const visa = card({connector: "AmazonVisa", balance_cents: -70000, credit_limit_cents: 500000, available_credit_cents: 425000});
    const points = [{date: "2026-12-18", balance_cents: -60000}, {date: "2026-12-19", balance_cents: -70000}];
    const display = ctx.displayUsedCreditHistory(points, "2026-12-19", "EUR", [visa], true);
    assert.equal(display[0].balance_cents, -60000);
    assert.equal(display[1].balance_cents, -75000);
    assert.equal(points[1].balance_cents, -70000);
    assert.equal(ctx.displayUsedCreditHistory(points, "2026-12-20", "EUR", [visa], true), points);
    assert.equal(ctx.displayUsedCreditHistory(points, "2026-12-19", "EUR", [visa], false), points);
});
// Exercise the real aggregate and membership functions, not a second implementation.
vm.runInContext(`
function accountTotals(showUsedCredit) {${bodyAfter("function accountTotals(showUsedCredit)", modelSource)}}
function userGroupBalanceAccounts(uuid) {${bodyAfter("function userGroupBalanceAccounts(uuid)", modelSource)}}`, ctx);
ctx.Fmt.adjustUsedCredit = ctx.adjustUsedCredit;

test("overall display totals include only counted accounts and preserve each currency", () => {
    const visa = card({connector: "AmazonVisa", balance_cents: -70000, credit_limit_cents: 500000, available_credit_cents: 425000, in_total: true});
    ctx.allAccounts = [visa, {...visa, in_total: false}, {currency: "EUR", balance_cents: 200000, in_total: true},
                       {currency: "USD", balance_cents: 12345, in_total: true}];
    const totals = enabled => JSON.parse(JSON.stringify(ctx.accountTotals(enabled)));
    assert.deepEqual(totals(false), [{currency: "USD", cents: 12345}, {currency: "EUR", cents: 130000}]);
    assert.deepEqual(totals(true), [{currency: "USD", cents: 12345}, {currency: "EUR", cents: 125000}]);
});
test("excluded group own-sum still excludes independently excluded children and archived accounts", () => {
    const active = {id: 1, in_total: false, include_in_total: true, archived_unix: null};
    const excluded = {...active, id: 2, include_in_total: false};
    const archived = {...active, id: 3, archived_unix: 1};
    const child = {...active, id: 4};
    ctx.userGroupSubtree = () => [
        {depth: 0, in_total: false, include_in_total: false, accounts: [active, excluded, archived]},
        {depth: 1, include_in_total: false, accounts: [{...active, id: 5}]},
        {depth: 2, include_in_total: true, accounts: [{...active, id: 6}]},
        {depth: 1, include_in_total: true, accounts: [child]}];
    assert.deepEqual(Array.from(ctx.userGroupBalanceAccounts("group"), a => a.id), [1, 4]);
});

test("without a credit line or an available figure nothing is shown", () => {
    assert.equal(ctx.creditLine(null), "");
    assert.equal(ctx.creditLine(card()), "");
    assert.equal(ctx.creditLine({ balance_cents: 0, currency: "EUR" }), "");
});

test("the available amount is the credit line less what is owed", () => {
    assert.equal(ctx.creditLine(card({ credit_limit_cents: 500000 })), "Verfügbar 488000 EUR von 500000 EUR");
});

test("a debt beyond the credit line leaves nothing available, never a negative amount", () => {
    assert.equal(ctx.creditLine(card({ credit_limit_cents: 10000 })), "Verfügbar 0 EUR von 10000 EUR");
});

test("the bank's own available figure wins, with or without a known credit line", () => {
    assert.equal(ctx.creditLine(card({ credit_limit_cents: 500000, available_credit_cents: 470000 })), "Verfügbar 470000 EUR von 500000 EUR");
    assert.equal(ctx.creditLine(card({ available_credit_cents: 470000 })), "Verfügbar 470000 EUR");
});

test("a reported 0 is a figure, not a missing one", () => {
    assert.equal(ctx.creditLine(card({ credit_limit_cents: 500000, available_credit_cents: 0 })), "Verfügbar 0 EUR von 500000 EUR");
});

test("Amazon Visa shows used credit and a separate availability line", () => {
    const visa = {connector: "AmazonVisa", credit_limit_cents: 500000, available_credit_cents: 470000};
    const a = card(visa);
    assert.equal(ctx.visaUsedCredit(a, true), 30000);
    assert.equal(a.balance_cents, -12000);
    assert.equal(ctx.creditLine(a), "Verfügbar 470000 EUR von 500000 EUR");
    assert.equal(ctx.creditLine(card({...visa, available_credit_cents: null})), "Verfügbar 488000 EUR von 500000 EUR");
    assert.equal(ctx.creditLine(card({...visa, credit_limit_cents: null})), "Verfügbar 470000 EUR");
});

test("used credit requires both reported values and belongs only to Amazon Visa", () => {
    const visa = {connector: "AmazonVisa", credit_limit_cents: 500000, available_credit_cents: 500000};
    assert.equal(ctx.visaUsedCredit(card(visa), true), 0);
    assert.equal(ctx.visaUsedCredit(card({...visa, available_credit_cents: null}), true), null);
    assert.equal(ctx.visaUsedCredit(card({...visa, credit_limit_cents: null}), true), null);
    assert.equal(ctx.visaUsedCredit(card({...visa, connector: "AmericanExpress"}), true), null);
    assert.equal(ctx.visaUsedCredit(card({...visa, available_credit_cents: -500}), true), 500500);
    assert.equal(ctx.visaUsedCredit(card({...visa, credit_limit_cents: Number.MAX_SAFE_INTEGER, available_credit_cents: -1}), true), null);
});

// Evaluate the real header visibility bindings, without launching Qt or opening a vault.
function displayedVisaUsed(a, enabled, file) {
    const expression = file.match(/readonly property var visaUsed: ([^\n]+)/)[1];
    return vm.runInNewContext(expression, {
        account: a, Fmt: {visaUsedCredit: ctx.visaUsedCredit},
        AppModel: {uiDefaults: {amazonVisaUsedCredit: enabled}}
    });
}
function headerLayout(a, compact, selectedItem = null, enabled = true) {
    const used = displayedVisaUsed(a, enabled, source);
    const visaBinding = source.match(/readonly property bool usesVisaHeader: ([^\n]+)/)[1];
    const labelBinding = source.match(/Text \{ visible: ([^;]+); Layout\.alignment: Qt\.AlignRight; text: card\.balance \? card\.balance\.label/)[1];
    const lineBinding = source.match(/readonly property string line: ([^\n]+)/)[1];
    const usesVisaHeader = vm.runInNewContext(visaBinding, {
        selectedItem, visaUsed: used, AppModel: { headerBalance: { cents: a.balance_cents } }
    });
    const card = { compact, selectedItem, usesVisaHeader, account: a, creditLine: ctx.creditLine };
    return {
        label: vm.runInNewContext(labelBinding, { card }),
        available: vm.runInNewContext(lineBinding, { card })
    };
}

test("Visa header shows its regular balance label, with availability also in compact mode", () => {
    const a = card({connector: "AmazonVisa", credit_limit_cents: 500000, available_credit_cents: 470000});
    for (const compact of [false, true]) {
        assert.deepEqual(headerLayout(a, compact), {
            label: !compact, available: "Verfügbar 470000 EUR von 500000 EUR"
        });
    }
});

test("normal headers keep the balance label and existing compact behavior", () => {
    const a = card({connector: "AmericanExpress", credit_limit_cents: 500000, available_credit_cents: 470000});
    assert.deepEqual(headerLayout(a, false), {label: true, available: "Verfügbar 470000 EUR von 500000 EUR"});
    assert.deepEqual(headerLayout(a, true), {label: false, available: ""});
    const missing = {...a, connector: "AmazonVisa", available_credit_cents: null};
    assert.deepEqual(headerLayout(missing, false), {label: true, available: "Verfügbar 488000 EUR von 500000 EUR"});
});

test("the preference defaults to off and affects the header and sidebar together", () => {
    assert.match(modelSource, /property bool amazonVisaUsedCredit: false/);
    const a = card({connector: "AmazonVisa", credit_limit_cents: 500000, available_credit_cents: 470000});
    const sidebarAmount = enabled => vm.runInNewContext(
        rowSource.match(/readonly property var displayBalance: ([^\n]+)/)[1],
        {account: a, visaUsed: displayedVisaUsed(a, enabled, rowSource)}
    );
    assert.equal(displayedVisaUsed(a, false, source), null);
    assert.deepEqual(headerLayout(a, false, null, false), {label: true, available: "Verfügbar 470000 EUR von 500000 EUR"});
    assert.equal(sidebarAmount(false), -12000);
    assert.equal(displayedVisaUsed(a, true, source), 30000);
    assert.equal(sidebarAmount(true), 30000);
    assert.equal(a.balance_cents, -12000);
});
