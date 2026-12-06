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

test("every issue kind has a reason of its own", () => {
    assert.ok(kinds.length >= 10, kinds.join(","));
    const reasons = kinds.map(issueReason);
    reasons.forEach((r, i) => assert.notEqual(r, "", kinds[i]));
    assert.equal(new Set(reasons).size, reasons.length);
});
