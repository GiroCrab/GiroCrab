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
function usedCreditHistorySnapshot(ids, currency, date, accounts) {${bodyAfter("function usedCreditHistorySnapshot(ids, currency, date, accounts)", fmtSource)}}
function sameUsedCreditHistorySnapshot(snapshot, current) {${bodyAfter("function sameUsedCreditHistorySnapshot(snapshot, current)", fmtSource)}}
function displayUsedCreditHistory(points, snapshot, current, enabled, core) {${bodyAfter("function displayUsedCreditHistory(points, snapshot, current, enabled, core)", fmtSource)}}`, ctx);
const card = (o = {}) => ({ kind: "CreditCard", balance_cents: -12000, currency: "EUR", credit_limit_cents: null, available_credit_cents: null, ...o });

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
const chartVisa = () => card({id: 1, kind: "CreditCard", connector: "AmazonVisa", balance_cents: -70000,
    credit_limit_cents: 500000, available_credit_cents: 425000, balance_date: "2026-12-19", balance_derived: false});
const today = "2026-12-19";
const chartChecking = (id = 2) => ({id, kind: "Checking", currency: "EUR", balance_cents: 200000});
const groupPoints = () => [{date: "2026-12-18", balance_cents: 140000}, {date: today, balance_cents: 130000}];
const chartPoints = () => [{date: "2026-12-18", balance_cents: -60000}, {date: today, balance_cents: -70000}];
const snapshot = (ids, accounts, date = today) => ctx.usedCreditHistorySnapshot(ids, "EUR", date, accounts);

const coreRead = (points, observed, contribution = null) => ({
    points, active_account_ids: observed.activeIDs,
    contributions: observed.entries.map(([id, booked, used]) => ({
        account_id: id, booked_cents: booked, used_cents: used, contribution_cents: contribution ?? booked
    }))
});
const project = (points, captured, current, enabled, core = coreRead(points, captured)) =>
    ctx.displayUsedCreditHistory(points, captured, current, enabled, core);

test("only today's point reflects authorizations; the source history stays unchanged", () => {
    const visa = chartVisa(), points = chartPoints(), captured = snapshot([1], [visa]);
    const display = project(points, captured, captured, true);
    assert.equal(display[0].balance_cents, -60000);
    assert.equal(display[1].balance_cents, -75000);
    assert.equal(points[1].balance_cents, -70000);
    assert.equal(project(points, captured, snapshot([1], [visa], "2026-12-20"), true), points);
    assert.equal(project(points, captured, captured, false), points);
});
test("history cannot mix a retained series with a newer booked or issuer balance", () => {
    const visa = chartVisa(), points = chartPoints(), captured = snapshot([1], [visa]);
    visa.balance_cents = -80000;
    visa.available_credit_cents = 415000;
    const updated = snapshot([1], [visa]);
    assert.equal(project(points, captured, updated, true), points);
    assert.equal(project(points, updated, updated, true, coreRead(points, captured)), points); // mismatched Core observation
    const newerPoints = [points[0], {date: today, balance_cents: -80000}];
    assert.equal(project(newerPoints, updated, updated, true)[1].balance_cents, -85000);
    // Captured primitives were not mutated with the account.
    assert.equal(project(points, captured, captured, true)[1].balance_cents, -75000);
});
test("same group selection with changed membership cannot use the old history adjustment", () => {
    const visa = chartVisa(), checking = chartChecking(), points = groupPoints(), captured = snapshot([1, 2], [visa, checking]);
    const moved = snapshot([1, 3], [visa, chartChecking(3)]);
    assert.equal(project(points, captured, moved, true), points);
    assert.equal(project(points, captured, snapshot([2, 1], [checking, visa]), true)[1].balance_cents, 125000);
});
test("aggregate history uses exact Core card contribution despite an unrelated future debit", () => {
    const visa = chartVisa(), checking = chartChecking(), points = groupPoints();
    const captured = snapshot([1, 2], [visa, checking]);
    assert.equal(project(points, captured, captured, true)[1].balance_cents, 125000);
    // The listed offline balance already includes a future debit of 10000.
    // Today's actual booked point excludes it, but the Visa observation is current.
    const datedPoints = [points[0], {date: today, balance_cents: 140000}];
    assert.equal(project(datedPoints, captured, captured, true)[1].balance_cents, 135000);
    // Even when the aggregate matches, offsetting changes may hide a stale card.
    const newerVisa = snapshot([1, 2], [{...visa, balance_cents: -80000, available_credit_cents: 415000}, checking]);
    assert.equal(project(points, captured, captured, true, coreRead(points, newerVisa)), points);
    // Subtract the actual today contribution, not the listed card balance.
    assert.equal(project(points, captured, captured, true, coreRead(points, captured, -72000))[1].balance_cents, 127000);
    const changed = snapshot([1, 2], [visa, {...checking, balance_cents: 210000}]);
    assert.equal(project(points, captured, changed, true)[1].balance_cents, 125000);
    for (const accounts of [[visa], [visa, checking, checking]]) {
        const unknown = snapshot([1, 2], accounts);
        assert.equal(project(points, unknown, unknown, true), points);
    }
    const differentMembership = coreRead(points, snapshot([1], [visa]));
    assert.equal(project(points, captured, captured, true, differentMembership), points);
    assert.equal(points[1].balance_cents, 130000);
});
test("archived accounts remain in past history but not today's comparison total", () => {
    const visa = chartVisa(), checking = chartChecking();
    const archived = {...chartVisa(), id: 3, archived_unix: 1, balance_cents: -10000};
    const accounts = [visa, checking, archived];
    const captured = snapshot([1, 2, 3], accounts);
    const points = groupPoints();
    // The historical point can include the archived account; today's point never does.
    const display = project(points, captured, captured, true);
    assert.equal(display[0].balance_cents, 140000);
    assert.equal(display[1].balance_cents, 125000);
    assert.equal(points[1].balance_cents, 130000);
    assert.equal(project(points, captured, captured, false), points);
    // Keep checking membership, even for an archived account not in today's total.
    const missing = snapshot([1, 2, 3], [visa, checking]);
    assert.equal(project(points, missing, missing, true), points);
    const duplicate = snapshot([1, 2, 3], [...accounts, archived]);
    assert.equal(project(points, duplicate, duplicate, true), points);
    const lone = snapshot([3], [archived]);
    const raw = [{date: today, balance_cents: -10000}];
    assert.equal(project(raw, lone, lone, true), raw);
});
test("archiving a zero-balance account invalidates an in-flight history projection", () => {
    const visa = chartVisa(), checking = {...chartChecking(), balance_cents: 0};
    const captured = snapshot([1, 2], [visa, checking]);
    const archived = snapshot([1, 2], [visa, {...checking, archived_unix: 1}]);
    const points = chartPoints();
    assert.equal(project(points, captured, archived, true), points);
    assert.equal(project(points, archived, archived, true)[1].balance_cents, -75000);
});
test("archived balance cannot conceal a stale Visa snapshot", () => {
    const visa = chartVisa(), checking = chartChecking();
    // The old UI sum including the archived balance would accidentally match the
    // new Core group point after a new booking reduced the active balance.
    const archived = {...chartChecking(3), archived_unix: 1, balance_cents: -10000};
    const captured = snapshot([1, 2, 3], [visa, checking, archived]);
    const newerPoints = [groupPoints()[0], {date: today, balance_cents: 120000}];
    const refreshed = snapshot([1, 2, 3], [{...visa, balance_cents: -80000, available_credit_cents: 415000}, checking, archived]);
    assert.equal(project(newerPoints, captured, captured, true, coreRead(newerPoints, refreshed)), newerPoints);
    assert.equal(project(newerPoints, refreshed, refreshed, true)[1].balance_cents, 115000);
});
test("older bank balances leave today's Core history unchanged", () => {
    const points = groupPoints(), visa = {...chartVisa(), balance_date: "2026-12-18"};
    const captured = snapshot([1, 2], [visa, chartChecking()]);
    assert.equal(project(points, captured, captured, true), points);
});
test("derived Visa uses the actual day contribution even with a future-dated card debit", () => {
    const visa = {...chartVisa(), balance_derived: true, balance_date: "2026-12-20", balance_cents: -80000};
    const points = groupPoints(); // today: -70000 + 200000, not the listed -80000 + 200000
    const captured = snapshot([1, 2], [visa, chartChecking()]);
    const core = {points, active_account_ids: [1, 2], contributions: [{
        account_id: 1, booked_cents: -80000, contribution_cents: -70000, used_cents: 75000
    }]};
    assert.equal(project(points, captured, captured, true, core)[1].balance_cents, 125000);
    assert.equal(project(points, captured, captured, false, core), points);
    // Missing or changed issuer observations must not project an outdated series.
    assert.equal(project(points, captured, captured, true, {...core, contributions: []}), points);
    assert.equal(project(points, captured, snapshot([1, 2], [{...visa, available_credit_cents: 415000}, chartChecking()]), true, core), points);
});
// Exercise the real aggregate and membership functions, not a second implementation.
vm.runInContext(`
function accountTotals(showUsedCredit) {${bodyAfter("function accountTotals(showUsedCredit)", modelSource)}}
function userGroupBalanceAccounts(uuid) {${bodyAfter("function userGroupBalanceAccounts(uuid)", modelSource)}}`, ctx);
ctx.Fmt.adjustUsedCredit = ctx.adjustUsedCredit;
ctx.Fmt.sameUsedCreditHistorySnapshot = ctx.sameUsedCreditHistorySnapshot;
ctx.Fmt.displayUsedCreditHistory = ctx.displayUsedCreditHistory;
vm.runInContext(`function publishHistory(response, range, request) {${bodyAfter("function publishHistory(response, range, request)", modelSource)}}
function displayedHistory() {${bodyAfter("readonly property var displayHistory:", modelSource)}}`, ctx);

test("history publication retains its request's issuer snapshot and rejects stale replies", () => {
    const points = groupPoints(), visa = chartVisa(), captured = snapshot([1, 2], [visa, chartChecking()]);
    ctx.sidebarSelection = "userGroup:demo";
    ctx.uiDefaults = {amazonVisaUsedCredit: true};
    ctx.trimHistory = pts => pts;
    ctx.historyRequest = () => ({credit: captured});
    const request = {selection: ctx.sidebarSelection, currency: "EUR", credit: captured};
    ctx.publishHistory(coreRead(points, captured), [], request);
    assert.equal(ctx.displayedHistory()[1].balance_cents, 125000);
    const changed = snapshot([1, 3], [visa, chartChecking(3)]);
    ctx.historyRequest = () => ({credit: changed});
    assert.equal(ctx.displayedHistory(), points);
    ctx.publishHistory(coreRead(points, captured), [], request);
    assert.equal(ctx.historyCreditSnapshot, null);
    assert.equal(ctx.displayedHistory(), points);
});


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

test("a reclassified Visa account keeps the booked amount in every view", () => {
    const visa = {...chartVisa(), kind: "Checking"};
    assert.equal(ctx.visaUsedCredit(visa, true), null);
    assert.equal(ctx.adjustUsedCredit(130000, "EUR", [visa], true), 130000);
    assert.equal(snapshot([1], [visa]).entries.length, 0);
    assert.equal(displayedVisaUsed(visa, true, source), null);
    assert.equal(displayedVisaUsed(visa, true, rowSource), null);
});

test("only the Core-confirmed fresh cards are projected in an aggregate", () => {
    const fresh = chartVisa(), stale = {...chartVisa(), id: 2, balance_derived: true};
    const captured = snapshot([1, 2], [fresh, stale]);
    const points = [{date: today, balance_cents: -140000}];
    const core = coreRead(points, captured);
    core.contributions = core.contributions.slice(0, 1);
    assert.equal(project(points, captured, captured, true, core)[0].balance_cents, -145000);
    const duplicate = {...core, contributions: [...core.contributions, ...core.contributions]};
    assert.equal(project(points, captured, captured, true, duplicate), points);
    const unknown = {...core, contributions: [{...core.contributions[0], account_id: 3}]};
    assert.equal(project(points, captured, captured, true, unknown), points);
    const mismatch = {...core, contributions: [{...core.contributions[0], used_cents: 80000}]};
    assert.equal(project(points, captured, captured, true, mismatch), points);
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

test("only Visa-adjusted header amounts acquire the new copy restriction", () => {
    const menuStart = source.indexOf("id: balanceCopyMenu");
    const menu = source.slice(menuStart, source.indexOf("\n                Text {", menuStart));
    const tap = source.slice(source.lastIndexOf("TapHandler {", menuStart), menuStart);
    const enabled = part => part.match(/enabled: ([^\n]+)/)[1];
    const evaluate = (state, unlocked, allowed) => {
        let copied = [];
        const AppModel = {isUnlocked: unlocked, allowsBookingCopy: allowed,
            headerBalance: state.headerBalance, copyToClipboard: amount => copied.push(amount)};
        const card = {...state};
        const bindings = {...state, AppModel, card, Fmt: {clipboard: n => n}};
        for (const name of ["usesVisaBalance", "balanceCopyAllowed"]) {
            const match = source.match(new RegExp("readonly property bool " + name + ": ([^\n]+)"));
            if (match) card[name] = bindings[name] = vm.runInNewContext(match[1], bindings);
        }
        const tapEnabled = vm.runInNewContext(enabled(tap), bindings);
        const itemEnabled = vm.runInNewContext(enabled(menu), bindings);
        vm.runInNewContext(bodyAfter("onTriggered:", menu), bindings);
        return [tapEnabled, itemEnabled, copied];
    };
    const booked = {usesVisaHeader: false, selectedItem: null, isOfflineLoan: false, balanceUnknown: false,
        balance: {cents: -70000}, headerBalance: {cents: -70000}};
    const visa = {...booked, usesVisaHeader: true, balance: {cents: 75000}};
    const aggregate = {...booked, balance: {cents: 125000}, headerBalance: {cents: 130000}};
    for (const state of [visa, aggregate]) {
        assert.deepEqual(evaluate(state, true, true), [true, true, [state.balance.cents]]);
        assert.deepEqual(evaluate(state, true, false), [false, false, []]);
        assert.deepEqual(evaluate(state, false, true), [false, false, []]);
    }
    // Existing (unadjusted) figures retain the pre-feature behavior.
    assert.deepEqual(evaluate(booked, true, false), [true, true, [-70000]]);
    assert.deepEqual(evaluate({...booked, selectedItem: {}, balance: {cents: 12345}}, true, false),
        [true, true, [12345]]);
    // "—" is nothing to copy
    assert.deepEqual(evaluate({...booked, balanceUnknown: true}, true, true), [false, false, []]);
    assert.deepEqual(evaluate({...booked, isOfflineLoan: true, balance: {cents: 70000}}, true, false),
        [true, true, [70000]]);
    assert.deepEqual(evaluate({...booked, balance: null}, false, false), [false, false, []]);
});
