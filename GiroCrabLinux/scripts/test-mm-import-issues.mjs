// Bookings the database import did not bring over as in the imported data: every kind
// the core reports has its own, non-empty reason on the result page of the Linux app.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const view = readFileSync(new URL("../qml/MoneyMoneyDatabaseImportView.qml", import.meta.url), "utf8");
const core = readFileSync(new URL("../../girocrab-core/src/importers/moneymoney_db.rs", import.meta.url), "utf8");
function bodyAfter(marker, text) {
    assert.ok(text.includes(marker), marker);
    const start = text.indexOf("{", text.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < text.length; end++) {
        if (text[end] === "{") depth++;
        if (text[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return text.slice(start + 1, end - 1);
}

// the variants of the core enum, as serde names them in the JSON the app gets
const kinds = bodyAfter("pub enum MoneyMoneyDbIssueKind", core)
    .split("\n").map(l => l.trim()).map(l => /^([A-Z]\w*),?$/.exec(l)).filter(Boolean).map(m => m[1]);
const issueReason = vm.runInNewContext(`(function (kind) {${bodyAfter("function issueReason(kind)", view)}})`,
                                       { qsTr: t => t });

test("request PDF counting from the core even when the preview found none (#3278)", () => {
    const runImport = bodyAfter("function runImport()", view);
    function requested(listed, found, enabled) {
        const account = { mm_id: 1 };
        const choices = { 1: { selected: true, kind: "Checking", target: null } };
        let request;
        vm.runInNewContext(`(function () {${runImport}})()`, {
            preview: { accounts: [account], banks: [], statement_count: listed, statements_found: found },
            choices, choice: a => choices[a.mm_id], undecidedSelected: false,
            loading: false, isDemo: false, step: "banks", filePath: "", password: "", statementsPath: "",
            importStatements: enabled, importCategories: true, importNotes: true, createConnections: false,
            importGroups: true, importTemplates: false,
            AppModel: { coreAsync(method, args) { request = args.options; } },
        });
        return request.import_statements;
    }
    assert.equal(requested(4, 0, true), true);
    assert.equal(requested(4, 2, true), true);
    assert.equal(requested(4, 0, false), false);
    assert.equal(requested(4, 4, false), false);
    assert.equal(requested(0, 0, true), false);
});

test("every issue kind has a reason of its own", () => {
    assert.ok(kinds.length >= 10, kinds.join(","));
    const reasons = kinds.map(issueReason);
    reasons.forEach((r, i) => assert.notEqual(r, "", kinds[i]));
    assert.equal(new Set(reasons).size, reasons.length);
    assert.equal(issueReason("SplitSumDiffers"), "Teile ergeben nicht den Betrag");
});

test("same-named accounts keep their own issues without exposing source IDs in the headings", () => {
    const groupIssues = vm.runInNewContext(`(function(issues) {${bodyAfter("function groupIssues(issues)", view)}})`);
    const first = { mm_account_key: "9007199254740992", account: "Girokonto" };
    const second = { mm_account_key: "9007199254740993", account: "Girokonto" };
    const third = { mm_account_key: "4", account: "Sparkonto" };
    const groups = groupIssues([first, second, first, third]);
    assert.deepEqual(Array.from(groups, g => g.title), ["Girokonto (1)", "Girokonto (2)", "Sparkonto"]);
    assert.deepEqual(Array.from(groups, g => g.issues.length), [2, 1, 1]);
    assert.equal(groups[1].issues[0], second);
});

test("booking issues make the summary warn even when the account check passes", () => {
    const summaryChecksOK = vm.runInNewContext(`(function(result) {${bodyAfter("function summaryChecksOK(result)", view)}})`);
    const result = { account_checks: [{ ok: true }], booking_issues: [] };
    assert.equal(summaryChecksOK(result), true);
    result.booking_issues.push({ kind: "SplitSumDiffers" });
    assert.equal(summaryChecksOK(result), false);
    assert.ok(/v\.allChecksOk\s*\?\s*"checkmark\.circle\.fill"\s*:\s*"exclamationmark\.triangle\.fill"/.test(view));
});

test("issue details redact the counterparty and amount with the correct privacy scope", () => {
    const row = bodyAfter("component IssueRow: RowLayout", view);
    const nameMarker = bodyAfter("Sensitive", row.slice(row.indexOf("Text { text: modelData.name")));
    const amountMarker = bodyAfter("Sensitive", row.slice(row.indexOf("Text { text: modelData.amount_cents")));
    const headingMarker = bodyAfter("Sensitive", view.slice(view.indexOf("text: issueGroup.modelData.title")));
    const sensitive = readFileSync(new URL("../qml/Sensitive.qml", import.meta.url), "utf8");
    const visible = sensitive.match(/\bvisible: ([\s\S]*?)\n    z:/)[1];
    const mask = sensitive.match(/property int mask: ([\s\S]*?)\n    \/\/\//)[1];
    const app = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
    const effectiveRedaction = app.match(/readonly property int effectiveRedaction: (.*)/)[1];
    const modelData = { name: "A B", amount_cents: -12345 };
    const redactPersonal = 1, redactLabels = 2, redactAmounts = 4;
    function obscured(marker, redaction) {
        const scope = vm.runInNewContext(effectiveRedaction, { redaction, redactPersonal, redactAmounts });
        const amounts = /amounts:\s*true/.test(marker);
        const when = vm.runInNewContext(marker.match(/when:\s*([^;}]+)/)?.[1] ?? "true", { modelData });
        const context = {
            when, parent: {}, amounts, labels: false, tagName: false,
            categoryName: false, groupName: false, securityName: false,
            AppModel: { effectiveRedaction: scope, redactPersonal, redactLabels, redactAmounts },
        };
        context.root = { mask: vm.runInNewContext(mask, context) };
        return vm.runInNewContext(visible, context);
    }
    assert.equal(obscured(nameMarker, redactAmounts), false);
    assert.equal(obscured(nameMarker, redactPersonal), true);
    assert.equal(obscured(amountMarker, 0), false);
    assert.equal(obscured(amountMarker, redactAmounts), true);
    assert.equal(obscured(amountMarker, redactPersonal), true);
    assert.equal(obscured(headingMarker, redactAmounts), false);
    assert.equal(obscured(headingMarker, redactPersonal), true);
    modelData.name = "";
    modelData.amount_cents = null;
    assert.equal(obscured(nameMarker, redactPersonal), false);
    assert.equal(obscured(amountMarker, redactPersonal), false);
});
