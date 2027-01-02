// Restoring a backup asks about everything it replaces, not only about accounts (#4049): RestoreQuestion.qml
// with BackupModel.qml. What goes and whether to ask comes from the core.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const read = name => readFileSync(new URL("../qml/" + name, import.meta.url), "utf8");
const question = read("RestoreQuestion.qml"), backup = read("BackupModel.qml");
function block(text, marker) {
    assert.ok(text.includes(marker), marker);
    const from = text.indexOf(marker);
    let end = text.indexOf("{", from) + 1;
    for (let depth = 1; depth; end++) depth += text[end] === "{" ? 1 : text[end] === "}" ? -1 : 0;
    return text.slice(from, end);
}
const NONE = { needs_confirmation: false, accounts: 0, bookings: 0, categories: 0, rules: 0, tags: 0, documents: 0, other: false, state: "s1" };
const restoredOutcome = { replaced: true, notice: "" };

/// `answers`: per core call what comes back, `{ ok }` or `{ err }`, in this order.
function sheet(answers) {
    const calls = [], done = [], later = [], late = [];
    const s = {
        pending: null, running: null, legacyKeys: null, message: "", isOpen: false, busy: false, locks: 0,
        open() { s.isOpen = true },
        close() { if (!s.isOpen) return; s.isOpen = false; vm.runInContext(block(question, "onAboutToHide: {").slice("onAboutToHide: ".length), s) },
        Qt: { callLater: f => later.push(f), locale: () => "de" },
        qsTr: t => t,
        AppModel: {
            hasOwnVault: true, isUnlocked: true, toast: "", useVault() {},
            parseCoreError: e => ({ message: e }),
            coreAsync(method, args, ok, failed) {
                calls.push([method, args]);
                const a = answers.shift();
                const reply = () => a.err ? failed(a.err) : ok(a.ok);
                if (a.late) late.push(reply); else reply();
            },
        },
    };
    s.question = s;
    vm.createContext(s);
    const functions = ["restore(path", "proceed(", "replace(", "lines(", "text(", "closedOver("].map(f => block(question, "function " + f));
    vm.runInContext(functions.join("\n") + `
        var BackupModel = {};
        (function () { ${block(backup, "function restorePreview(")} ${block(backup, "function restoreBackup(")} ${block(backup, "function restoreConfirmed(")} ${block(backup, "function finish(")}
            BackupModel.restorePreview = restorePreview; BackupModel.restoreBackup = restoreBackup; BackupModel.restoreConfirmed = restoreConfirmed })();
        function confirmed() ${block(question, "onConfirmed: {").slice("onConfirmed: ".length)}
        function locked() { ${block(question, "function onIsUnlockedChanged()")} onIsUnlockedChanged() }`, s);
    // The restore asks first whether a legacy backup carries RAH-10 keys (GCI-FD-2).
    s.AppModel.coreAsync = ((coreAsync) => (method, args, ok, failed) => {
        if (method === "legacy_rah10_confirmation_message") { ok(""); return; }
        if (method === "restore_confirmed_backup_with_legacy_rah10_confirmation") {
            calls.push([method, args]);
            const a = answers.shift();
            const reply = () => a.err ? failed(a.err) : ok(a.ok && typeof a.ok === "object" ? a.ok : { replaced: a.ok, notice: "" });
            if (a.late) late.push(reply); else reply();
            return;
        }
        coreAsync(method, args, ok, failed);
    })(s.AppModel.coreAsync);
    s.restore("/b", "pw", (ok, error) => done.push([ok, error]));
    // ConfirmDialog.qml: „Ersetzen“ closes, then confirms
    const flush = () => { while (later.length) later.shift()() };
    return { s, calls, done, answer() { late.shift()() }, cancel() { s.close(); flush() }, replace() { s.close(); s.confirmed(); flush() },
             lock() { s.AppModel.isUnlocked = false; s.locked(); flush() },
             unlock() { s.AppModel.isUnlocked = true; s.locked(); flush() } };
}
const restored = state => ["restore_confirmed_backup_with_legacy_rah10_confirmation", { backup_path: "/b", password: "pw", expected_state: state, confirm_legacy_rah10: false }];

test("a vault with nothing of the user's is restored at once", () => {
    const { s, calls, done } = sheet([{ ok: NONE }, { ok: true }]);
    assert.equal(s.isOpen, false);
    assert.deepEqual(JSON.parse(JSON.stringify(calls)), [["restore_preview", {}], restored("s1")]);
    assert.deepEqual(done, [[true, ""]]);
});

test("rules, categories, tags or receipts alone are asked about, and only „Ersetzen“ replaces them", () => {
    for (const [kind, line] of [["rules", "Regeln: 2"], ["categories", "Kategorien: 2"], ["tags", "Tags: 2"], ["documents", "Belege: 2"]]) {
        const open = () => sheet([{ ok: { ...NONE, needs_confirmation: true, [kind]: 2 } }, { ok: true }]);
        const asked = open();
        assert.equal(asked.s.isOpen, true, kind);
        assert.ok(asked.s.message.includes("ersetzt:\n" + line + "\n\n"), asked.s.message);
        assert.doesNotMatch(asked.s.message, /Konten:|Weitere eigene Daten/);
        assert.equal(asked.calls.length, 1, "nothing replaced yet");
        asked.cancel();
        assert.equal(asked.calls.length, 1);
        assert.deepEqual(asked.done, [[false, ""]]);
        assert.equal(asked.s.pending, null, "the password is gone");

        const confirmed = open();
        confirmed.replace();
        assert.deepEqual(JSON.parse(JSON.stringify(confirmed.calls[1])), restored("s1"));
        assert.deepEqual(confirmed.done, [[true, ""]]);
    }
});

test("data changed while the question was open: nothing is replaced, it asks again with the new figures", () => {
    const asked = sheet([{ ok: { ...NONE, needs_confirmation: true, rules: 1 } }, { ok: false },
                         { ok: { ...NONE, needs_confirmation: true, rules: 2, state: "s2" } }, { ok: true }]);
    asked.replace();
    assert.equal(asked.s.isOpen, true);
    assert.deepEqual(asked.done, []);
    assert.match(asked.s.message, /^Die Daten in diesem Tresor haben sich gerade geändert\.[^]*Regeln: 2/);
    asked.replace();
    assert.deepEqual(JSON.parse(JSON.stringify(asked.calls[3])), restored("s2"));
    assert.deepEqual(asked.done, [[true, ""]]);
});

test("locking the vault or an error ends the question without replacing anything", () => {
    const locked = sheet([{ ok: { ...NONE, needs_confirmation: true, other: true } }]);
    assert.match(locked.s.message, /Weitere eigene Daten/);
    locked.lock();
    assert.equal(locked.s.isOpen, false);
    assert.equal(locked.calls.length, 1);
    assert.deepEqual(locked.done, [[false, ""]]);
    assert.deepEqual(sheet([{ err: "kaputt" }]).done, [[false, "kaputt"]]);
});

test("locked and unlocked before the core answers: the restore ends there", () => {
    for (const preview of [NONE, { ...NONE, needs_confirmation: true, tags: 1 }]) {
        const early = sheet([{ ok: preview, late: true }]);
        early.lock();
        early.unlock();
        early.answer();
        assert.equal(early.s.isOpen, false);
        assert.equal(early.calls.length, 1, "nothing replaced");
        assert.deepEqual(early.done, [[false, ""]]);
    }
});

test("both ways to restore go through the question", () => {
    for (const [file, call] of [["VaultBackupSection.qml", "restoreQuestion.restore("], ["BackupImportView.qml", "question.restore("]]) {
        assert.ok(read(file).includes(call), file);
        assert.ok(!read(file).includes("BackupModel.restoreBackup("), file);
    }
});

/// BackupModel.qml on its own. `answers`: per core call `{ ok }` or `{ err }`, given by `answer()`.
function model(answers, host) {
    const calls = [], sent = [], done = [], waiting = [];
    const s = {
        busy: false, locks: 0, legacyRah10Pending: null, running: null, noticeAfterUnlock: "", qsTr: t => t,
        AppModel: {
            hasOwnVault: true, isUnlocked: true, demoActive: false, toast: "", useVault() {},
            parseCoreError: e => ({ message: e }),
            coreAsync(method, args, ok, failed) {
                calls.push(method);
                sent.push({ ...args });
                const a = answers.shift();
                waiting.push(() => "err" in a ? failed(a.err) : ok(a.ok));
            },
        },
    };
    s.backup = s;
    vm.createContext(s);
    const functions = ["restoreBackup(", "resolveLegacyRah10Pending(", "cancelLegacyRah10Pending(", "restoreConfirmed(", "finish(", "windowClosed(", "dismissLegacyRah10Pending(",
                       "showNoticeAfterUnlock(", "onIsUnlockedChanged("]
        .filter(f => backup.includes("function " + f)).map(f => block(backup, "function " + f));
    vm.runInContext(functions.join("\n"), s);
    const set = open => { s.AppModel.isUnlocked = s.AppModel.hasOwnVault = open; if (s.onIsUnlockedChanged) s.onIsUnlockedChanged() };
    s.restoreBackup("/b", "pw", "s1", null, (ok, error) => done.push([ok, error]), host);
    return { s, calls, sent, done, answer() { waiting.shift()() }, lock() { set(false) },
             // AppModel.useVault(false) once the accounts are there
             unlock() { set(true); if (s.showNoticeAfterUnlock) s.showNoticeAfterUnlock() } };
}

test("locked while the question about the keys is prepared: the restore ends, late answers are dropped", () => {
    for (const late of [{ ok: "Schlüssel?" }, { ok: "" }, { err: "kaputt" }]) {
        for (const again of [false, true]) {
            const m = model([late, { ok: { replaced: true, notice: "" } }]);
            m.lock();
            if (again) m.unlock();
            m.answer();
            assert.equal(m.s.legacyRah10Pending, null, "the password is gone");
            assert.equal(m.s.busy, false);
            assert.deepEqual(m.done, [[false, ""]]);
            assert.deepEqual(m.calls, ["legacy_rah10_confirmation_message"], "nothing replaced");
        }
    }
});

test("locked while the question about the keys is open: it is cancelled, a late choice does nothing", () => {
    const m = model([{ ok: "Schlüssel?" }, { ok: { replaced: true, notice: "" } }]);
    m.answer();
    assert.equal(m.s.legacyRah10Pending.prompt, "Schlüssel?");
    m.lock();
    assert.equal(m.s.legacyRah10Pending, null);
    assert.equal(m.s.busy, false);
    assert.deepEqual(m.done, [[false, ""]]);
    m.s.resolveLegacyRah10Pending(true);
    assert.equal(m.calls.length, 1);
});

test("both answers to the question about the keys reach the core, and the restore ends", () => {
    for (const confirm of [true, false]) {
        const m = model([{ ok: "Schlüssel?" }, { ok: { replaced: true, notice: "" } }]);
        m.answer();
        assert.equal(m.s.busy, true, "no other restore while the question is open");
        m.s.resolveLegacyRah10Pending(confirm);
        assert.equal(m.s.legacyRah10Pending, null);
        assert.equal(m.calls[1], "restore_confirmed_backup_with_legacy_rah10_confirmation");
        assert.deepEqual(m.sent[1], { backup_path: "/b", password: "pw", expected_state: "s1", confirm_legacy_rah10: confirm });
        assert.deepEqual(m.done, []);
        m.answer();
        assert.deepEqual(m.done, [[true, ""]]);
        assert.equal(m.s.busy, false);
    }
});

test("a restore that ends while the vault is locked tells about skipped keys after unlocking, once", () => {
    const m = model([{ ok: "" }, { ok: { replaced: true, notice: "Schlüssel fehlen" } }]);
    m.answer();
    m.lock();
    m.answer();
    assert.deepEqual(m.done, [[true, ""]]);
    assert.doesNotMatch(m.s.AppModel.toast, /Schlüssel fehlen/, "not on the lock screen");
    m.s.AppModel.toast = "";
    m.s.AppModel.demoActive = true;
    m.unlock();
    assert.equal(m.s.AppModel.toast, "", "not over the demo");
    m.s.AppModel.demoActive = false;
    m.unlock();
    assert.match(m.s.AppModel.toast, /Schlüssel fehlen/);
    m.s.AppModel.toast = "";
    m.unlock();
    assert.equal(m.s.AppModel.toast, "");
});

test("showing the own vault brings the waiting notice", () => {
    const use = block(read("AppModel.qml"), "function useVault(demo)");
    const open = use.indexOf('vaultState = "open"'), notice = use.indexOf("BackupModel.showNoticeAfterUnlock()");
    assert.ok(open >= 0 && notice >= 0, `open ${open}, notice ${notice}`);
    assert.ok(open < notice);
});

/// Which of the dialogs opens: `mine` of LegacyKeyQuestion.qml for the window's own one and the one in Main.qml.
function asks(m, question, fallback) {
    const expression = read("LegacyKeyQuestion.qml").match(/property bool mine: (.+)/)[1];
    return vm.runInNewContext(expression, { pending: m.s.legacyRah10Pending, question, fallback });
}

test("only the window that restores asks about the keys, not a second open one (#4419)", () => {
    const settings = {}, assistant = {};
    const m = model([{ ok: "Schlüssel?" }], settings);
    assert.equal(asks(m, settings, false), false, "nothing to ask yet");
    m.answer();
    assert.deepEqual([asks(m, settings, false), asks(m, assistant, false), asks(m, {}, true)], [true, false, false]);
    for (const file of ["VaultBackupSection.qml", "BackupImportView.qml"]) {
        assert.match(read(file), /LegacyKeyQuestion \{ id: legacyKeyQuestion \}/, file);
        assert.match(read(file), /RestoreQuestion \{ id: \w+; legacyKeys: legacyKeyQuestion \}/, file);
        assert.doesNotMatch(read(file), /legacyRah10/i, file);
    }
    assert.match(question, /\}, legacyKeys\)/);
    assert.match(read("Main.qml"), /LegacyKeyQuestion \{ fallback: true \}/);
});

test("the window closes while the question is open: cancelled, and the next restore can start (#4419)", () => {
    const settings = {};
    const m = model([{ ok: "Schlüssel?" }], settings);
    m.answer();
    m.s.windowClosed({});
    assert.equal(m.s.busy, true, "another window does not matter");
    m.s.windowClosed(settings);
    assert.equal(m.s.legacyRah10Pending, null);
    assert.equal(m.s.busy, false);
    assert.deepEqual(m.calls, ["legacy_rah10_confirmation_message"], "nothing replaced");
    assert.deepEqual(m.done, [], "no one is left to tell");
});

test("the window closes before the question comes: the main window asks, and says how it ended (#4419)", () => {
    for (const [end, toast] of [[{ ok: { replaced: true, notice: "" } }, /wiederhergestellt/], [{ err: "kaputt" }, /kaputt/], [{ ok: { replaced: false } }, /haben sich gerade geändert/]]) {
        const settings = {};
        const m = model([{ ok: "Schlüssel?" }, end], settings);
        m.s.windowClosed(settings);
        assert.equal(m.s.busy, true);
        m.answer();
        assert.deepEqual([asks(m, settings, false), asks(m, {}, true)], [false, true]);
        m.s.resolveLegacyRah10Pending(false);
        m.answer();
        assert.equal(m.s.busy, false);
        assert.match(m.s.AppModel.toast, toast);
        assert.deepEqual(m.done, []);
    }
});

test("a dialog that closes after its answer cancels nothing", () => {
    const m = model([{ ok: "Schlüssel?" }, { ok: { replaced: true, notice: "" } }]);
    m.answer();
    const asked = m.s.legacyRah10Pending;
    m.s.resolveLegacyRah10Pending(true);
    m.s.dismissLegacyRah10Pending(asked);
    assert.equal(m.s.busy, true, "the restore runs on");
    m.answer();
    assert.deepEqual(m.done, [[true, ""]]);
});
