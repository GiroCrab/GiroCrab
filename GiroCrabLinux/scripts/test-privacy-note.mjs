// Einstellungen › Sicherheit › Datenschutz must not promise that PINs are never kept:
// the PIN prompt offers to store them in the vault.
// Run: node --test GiroCrabLinux/scripts/test-privacy-note.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");
const toggle = "PIN im Tresor speichern";
const note = read("../qml/SecuritySettings.qml")
    .match(/qsTr\("(GiroCrab verbindet sich direkt[^"]*)"\)/)?.[1];

test("the note names the switch that stores the PIN", () => {
    assert.ok(note, "privacy note not found");
    assert.ok(read("../qml/PinSheet.qml").includes(`qsTr("${toggle}")`), "switch was renamed");
    assert.ok(note.includes(`„${toggle}“`), note);
    assert.ok(!note.includes("PINs und TANs liegen nur für einen Abruf"), note);
});

test("the English note quotes the English label of the switch", () => {
    const linux = JSON.parse(read("../i18n/en-linux.json"));
    const mac = JSON.parse(read("../../GiroCrabApp/Xcode/App/Localizable.xcstrings")).strings;
    const label = linux[toggle] ?? mac[toggle]?.localizations.en.stringUnit.value;
    assert.ok(label, "no English label");
    assert.ok(linux[note]?.includes(`“${label}”`), linux[note]);
});
