// Linux behavioral tests for AppModel.copyHoldings and holdings copyAll/menu handlers:
// holdings may reach the clipboard only while privacy mode is off and the vault is open.
// Run: node --test GiroCrabLinux/scripts/test-holdings-copy.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const readQml = name => readFileSync(new URL(`../qml/${name}`, import.meta.url), "utf8");
const appModelSrc = readQml("AppModel.qml");

function bodyAfter(marker, text = appModelSrc) {
    assert.ok(text.includes(marker), `missing marker: ${marker}`);
    const start = text.indexOf("{", text.indexOf(marker));
    assert.ok(start >= 0, `missing opening brace for: ${marker}`);
    let depth = 1, end = start + 1;
    for (; depth && end < text.length; end++) {
        if (text[end] === "{") depth++;
        if (text[end] === "}") depth--;
    }
    assert.equal(depth, 0, `unbalanced braces for: ${marker}`);
    return text.slice(start + 1, end - 1);
}

function makeAppModel(initialClipboard = "sentinel") {
    let clipboard = initialClipboard;
    let copyCalls = 0;
    const exportExpr = appModelSrc.match(/readonly property bool exportAllowed:\s*(.+)/)?.[1];
    assert.ok(exportExpr, "missing exportAllowed property in AppModel.qml");

    const ctx = {
        PrivacyMode: { enabled: false },
        isUnlocked: true,
        clipboardHelper: {
            text: "",
            selected: false,
            selectAll() { this.selected = true; },
            copy() {
                copyCalls++;
                if (this.selected) clipboard = this.text;
            },
        },
    };
    Object.defineProperty(ctx, "exportAllowed", {
        enumerable: true,
        get() { return vm.runInContext(`(${exportExpr})`, ctx); },
    });
    vm.createContext(ctx);
    vm.runInContext(
        `function copyToClipboard(s) {${bodyAfter("function copyToClipboard(s)")}}\n`
        + `function copyHoldings(s) {${bodyAfter("function copyHoldings(s)")}}`,
        ctx,
    );
    return {
        model: ctx,
        get clipboard() { return clipboard; },
        get copyCalls() { return copyCalls; },
        reset(sentinel = "sentinel") { clipboard = sentinel; copyCalls = 0; },
    };
}

test("AppModel.copyHoldings allows copying when unlocked and privacy mode is off", () => {
    const env = makeAppModel("sentinel");
    assert.equal(env.model.copyHoldings("ETF\t100,00 €"), true);
    assert.equal(env.clipboard, "ETF\t100,00 €");
    assert.equal(env.copyCalls, 1);
});

test("AppModel.copyHoldings blocks copying in privacy mode and preserves clipboard sentinel", () => {
    const env = makeAppModel("sentinel");
    env.model.PrivacyMode.enabled = true;
    assert.equal(env.model.copyHoldings("ETF\t100,00 €"), false);
    assert.equal(env.clipboard, "sentinel");
    assert.equal(env.copyCalls, 0);
});

test("AppModel.copyHoldings blocks copying when vault is locked and preserves clipboard sentinel", () => {
    const env = makeAppModel("sentinel");
    env.model.isUnlocked = false;
    assert.equal(env.model.copyHoldings("ETF\t100,00 €"), false);
    assert.equal(env.clipboard, "sentinel");
    assert.equal(env.copyCalls, 0);
});

function extractOnCopyAllHandlers(qmlName) {
    const src = readQml(qmlName);
    const matches = [...src.matchAll(/^\s*onCopyAll:\s*(.+)$/gm)].map(m => m[1].trim());
    assert.ok(matches.length > 0, `no onCopyAll handler found in ${qmlName}`);
    return matches;
}

const copyAllCases = [
    {
        file: "DepotDetailView.qml",
        index: 0,
        expected: "ETF A (EUR)\nETF B (EUR)",
        setup(AppModel) {
            return {
                AppModel,
                dv: { currency: "EUR", positions: [{ holding: "ETF A" }, { holding: "ETF B" }] },
                DepotMetrics: { clipboardLine: (h, c) => `${h} (${c})` },
            };
        },
    },
    {
        file: "TangibleAccountDetailView.qml",
        index: 0,
        expected: "Gold\nImmobilie",
        setup(AppModel) {
            return {
                AppModel,
                tv: { allPositions: [{ holding: "Gold" }, { holding: "Immobilie" }] },
                DepotMetrics: { clipboardLine: h => h },
            };
        },
    },
    {
        file: "WealthView.qml",
        index: 0,
        expected: "MSCI World\nBundesanleihe",
        setup(AppModel) {
            return {
                AppModel,
                wv: {
                    securitiesPositions: [{ holding: "MSCI World" }, { holding: "Bundesanleihe" }],
                    tangibleTablePositions: [{ holding: "Oldtimer" }],
                },
                DepotMetrics: { clipboardLine: h => h },
            };
        },
    },
    {
        file: "WealthView.qml",
        index: 1,
        expected: "Oldtimer",
        setup(AppModel) {
            return {
                AppModel,
                wv: {
                    securitiesPositions: [{ holding: "MSCI World" }],
                    tangibleTablePositions: [{ holding: "Oldtimer" }],
                },
                DepotMetrics: { clipboardLine: h => h },
            };
        },
    },
];

for (const tc of copyAllCases) {
    test(`${tc.file} onCopyAll[#${tc.index}] enforces exportAllowed and keeps sentinel on block`, () => {
        const handler = extractOnCopyAllHandlers(tc.file)[tc.index];
        assert.ok(handler, `missing onCopyAll[${tc.index}] in ${tc.file}`);

        // Allowed
        const env = makeAppModel("sentinel");
        const scope = vm.createContext(tc.setup(env.model));
        vm.runInContext(handler, scope);
        assert.equal(env.clipboard, tc.expected);
        assert.equal(env.copyCalls, 1);

        // Privacy mode blocks
        env.reset("sentinel");
        env.model.PrivacyMode.enabled = true;
        vm.runInContext(handler, scope);
        assert.equal(env.clipboard, "sentinel");
        assert.equal(env.copyCalls, 0);

        // Locked vault blocks
        env.reset("sentinel");
        env.model.PrivacyMode.enabled = false;
        env.model.isUnlocked = false;
        vm.runInContext(handler, scope);
        assert.equal(env.clipboard, "sentinel");
        assert.equal(env.copyCalls, 0);
    });
}

test("DepotPositionsTable menu handlers enforce exportAllowed", () => {
    const src = readQml("DepotPositionsTable.qml");
    const singleItem = bodyAfter('AppMenuItem { text: qsTr("Position kopieren")', src);
    const allItem = bodyAfter('AppMenuItem { text: qsTr("Alle Positionen kopieren")', src);
    assert.match(singleItem, /enabled:\s*AppModel\.exportAllowed/);
    assert.match(allItem, /enabled:\s*AppModel\.exportAllowed/);

    const singleTrigger = singleItem.match(/onTriggered:\s*(.+)/)?.[1].trim();
    const allTrigger = allItem.match(/onTriggered:\s*(.+)/)?.[1].trim();
    assert.ok(singleTrigger && allTrigger);

    const env = makeAppModel("sentinel");
    let copyAllEmitted = 0;
    const scope = vm.createContext({
        AppModel: env.model,
        rowMenu: { position: { holding: "Apple" } },
        table: { currency: "USD", copyAll() { copyAllEmitted++; env.model.copyHoldings("ALL"); } },
        DepotMetrics: { clipboardLine: (h, c) => `${h} (${c})` },
    });

    // Allowed
    vm.runInContext(singleTrigger, scope);
    assert.equal(env.clipboard, "Apple (USD)");
    vm.runInContext(allTrigger, scope);
    assert.equal(copyAllEmitted, 1);
    assert.equal(env.clipboard, "ALL");

    // Privacy mode
    env.reset("sentinel");
    copyAllEmitted = 0;
    env.model.PrivacyMode.enabled = true;
    vm.runInContext(singleTrigger, scope);
    vm.runInContext(allTrigger, scope);
    assert.equal(copyAllEmitted, 0);
    assert.equal(env.clipboard, "sentinel");
    assert.equal(env.copyCalls, 0);

    // Locked vault
    env.reset("sentinel");
    env.model.PrivacyMode.enabled = false;
    env.model.isUnlocked = false;
    vm.runInContext(singleTrigger, scope);
    vm.runInContext(allTrigger, scope);
    assert.equal(copyAllEmitted, 0);
    assert.equal(env.clipboard, "sentinel");
    assert.equal(env.copyCalls, 0);
});

test("HoldingsCard menu handlers enforce exportAllowed", () => {
    const src = readQml("HoldingsCard.qml");
    const singleItem = bodyAfter('AppMenuItem { text: qsTr("Position kopieren")', src);
    const allItem = bodyAfter('AppMenuItem { text: qsTr("Alle Positionen kopieren")', src);
    assert.match(singleItem, /enabled:\s*AppModel\.exportAllowed/);
    assert.match(allItem, /enabled:\s*AppModel\.exportAllowed/);

    const singleTrigger = singleItem.match(/onTriggered:\s*(.+)/)?.[1].trim();
    const allTrigger = allItem.match(/onTriggered:\s*(.+)/)?.[1].trim();
    assert.ok(singleTrigger && allTrigger);

    const env = makeAppModel("sentinel");
    const scope = vm.createContext({
        AppModel: env.model,
        row: { h: "Bund" },
        hc: { holdings: ["Bund", "Aktie"], line: h => `H:${h}` },
    });

    // Allowed
    vm.runInContext(singleTrigger, scope);
    assert.equal(env.clipboard, "H:Bund");
    vm.runInContext(allTrigger, scope);
    assert.equal(env.clipboard, "H:Bund\nH:Aktie");

    // Privacy mode
    env.reset("sentinel");
    env.model.PrivacyMode.enabled = true;
    vm.runInContext(singleTrigger, scope);
    vm.runInContext(allTrigger, scope);
    assert.equal(env.clipboard, "sentinel");
    assert.equal(env.copyCalls, 0);

    // Locked vault
    env.reset("sentinel");
    env.model.PrivacyMode.enabled = false;
    env.model.isUnlocked = false;
    vm.runInContext(singleTrigger, scope);
    vm.runInContext(allTrigger, scope);
    assert.equal(env.clipboard, "sentinel");
    assert.equal(env.copyCalls, 0);
});
