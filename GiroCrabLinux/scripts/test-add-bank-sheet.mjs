// „Bank hinzufügen“ in the Linux app (#2855): the same bank by its other access modes is found
// although the names differ in case, spaces or punctuation (AddBankAssistant.swift › ways(to:in:)).
// QJSEngine has no Unicode property escapes: `/[^\p{L}\p{N}]/gu` matches nothing there, while
// Node supports them, so the key must not rely on them.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const sheet = readFileSync(new URL("../qml/AddBankSheet.qml", import.meta.url), "utf8");
const details = readFileSync(new URL("../qml/BookingDetails.qml", import.meta.url), "utf8");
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

test("other access modes of a bank are found across spelling differences (#2855)", () => {
    const key = bodyAfter("function key(s)", sheet);
    const normalized = bodyAfter("function normalized(s)", details);
    for (const body of [key, normalized]) assert.doesNotMatch(body, /\\p\{/, "QJSEngine has no \\p{…}");
    const banks = [
        { name: "ING-DiBa", mode: "Psd2" },
        { name: "ING DiBa", mode: "FinTs" },
        { name: "Südwest Bank", mode: "FinTs" },
        { name: "Südwestbank AG", mode: "Psd2" },
    ];
    const s = vm.createContext({ modeOrder: ["FinTs", "OwnApi", "Psd2"], search: () => banks });
    vm.runInContext(`var BookingDetails = { normalized(s) {${normalized}} }
        function key(s) {${key}}
        function waysTo(r) {${bodyAfter("function waysTo(r)", sheet)}}`, s);
    const ways = r => Array.from(vm.runInContext("waysTo", s)(r), x => x.name);
    assert.deepEqual(ways(banks[0]), ["ING DiBa", "ING-DiBa"]);
    assert.deepEqual(ways(banks[2]), ["Südwest Bank", "Südwestbank AG"]);
});
