import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// „Alle Konten“ und „Ohne Kategorie“ folgen dem Archiv-Schalter der Seitenleiste (#2317, #3378;
// AppModel+Loading.swift › shownAccountScope): AppModel.qml › shownAccountScope.
const source = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function extract(name) {
    const start = source.indexOf(`function ${name}(`);
    assert.ok(start >= 0, name);
    let depth = 0;
    for (let i = source.indexOf("{", start); i < source.length; i++) {
        if (source[i] === "{") depth++;
        else if (source[i] === "}" && --depth === 0) return source.slice(start, i + 1);
    }
    throw new Error(name);
}
const ctx = {};
vm.createContext(ctx);
vm.runInContext(extract("shownAccountScope"), ctx);
const scope = (...a) => JSON.parse(JSON.stringify(ctx.shownAccountScope(...a)));

const giro = { id: 1, archived_unix: null };
const tagesgeld = { id: 2, archived_unix: null };
const alteKarte = { id: 3, archived_unix: 1700000000 };
const accounts = [giro, tagesgeld, alteKarte];

test("archive hidden, no account chosen: only the active accounts, archived bookings excluded", () => {
    assert.deepEqual(scope([], false, accounts), { ids: [1, 2], exclude: true });
});

test("archive shown (the default): all accounts, as before", () => {
    assert.deepEqual(scope([], true, accounts), { ids: [], exclude: false });
});

test("chosen accounts stay as chosen, also an archived one", () => {
    assert.deepEqual(scope([3], false, accounts), { ids: [3], exclude: false });
    assert.deepEqual(scope([1, 3], false, accounts), { ids: [1, 3], exclude: false });
});

test("nothing archived, or everything archived: all accounts", () => {
    assert.deepEqual(scope([], false, [giro, tagesgeld]), { ids: [], exclude: false });
    assert.deepEqual(scope([], false, [alteKarte]), { ids: [], exclude: false });
});
