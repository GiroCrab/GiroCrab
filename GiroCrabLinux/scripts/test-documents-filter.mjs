// „Belege & Postbox“ in the Linux app filtered to a bank login (#2816): the account menu offers
// the accounts the list counts to that login, imported ones of its bank without a login too
// (`document_connection_account_ids`, #2714), and switching the login keeps such an account.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const model = readFileSync(new URL("../qml/AppModel.qml", import.meta.url), "utf8");
function bodyAfter(marker) {
    assert.ok(model.includes(marker), marker);
    const start = model.indexOf("{", model.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < model.length; end++) {
        if (model[end] === "{") depth++;
        if (model[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return model.slice(start + 1, end - 1);
}

function documentsModel() {
    // login 7 has account 1; accounts 3 and 4 were imported for the same bank, have no login and
    // are archived, only 3 holds documents
    const counted = { 7: [1, 3, 4], 8: [2] };
    const accounts = [{ id: 1, connection_id: 7, archived_unix: null }, { id: 2, connection_id: 8, archived_unix: null },
                      { id: 3, connection_id: null, archived_unix: 1 }, { id: 4, connection_id: null, archived_unix: 1 }];
    const s = vm.createContext({
        isUnlocked: true, documentsVersion: 0, qsTr: t => t,
        documentsWithoutAccount: -1, documentsConnectionFilter: null, documentsAccountFilter: null,
        accountsByID: Object.fromEntries(accounts.map(a => [a.id, a])),
        accountMenuSections: [{ id: "g", title: "G", accounts }],
        coreOrNull: (method, args) => method === "document_account_ids" ? [1, 3]
            : (assert.equal(method, "document_connection_account_ids"), counted[args.connection_id] || []),
    });
    vm.runInContext(`function sections() {${bodyAfter("readonly property var documentsAccountSections:")}}
        function accountMenuOptions(label, withoutAccount, sections) {${bodyAfter("function accountMenuOptions(label, withoutAccount, sections)")}}
        function selectDocumentsConnection(id) {${bodyAfter("function selectDocumentsConnection(id)")}}
        function documentsConnectionAccountIDs(id) {${bodyAfter("function documentsConnectionAccountIDs(id)")}}`, s);
    return s;
}
const ids = s => Array.from(vm.runInContext("sections()", s).flatMap(x => Array.from(x.accounts)), a => a.id);

test("the account menu of a bank login lists its imported accounts too (#2816)", () => {
    const s = documentsModel();
    s.documentsConnectionFilter = 7;
    // an archived one only with documents or when selected, like the macOS app
    assert.deepEqual(ids(s), [1, 3]);
    s.documentsAccountFilter = 4;
    assert.deepEqual(ids(s), [1, 3, 4]);
    s.documentsConnectionFilter = 8;
    assert.deepEqual(ids(s), [2]);
    s.isUnlocked = false;
    assert.deepEqual(ids(s), []);
});

test("switching the bank login keeps an imported account of its bank (#2816)", () => {
    const s = documentsModel();
    s.documentsAccountFilter = 3;
    vm.runInContext("selectDocumentsConnection(7)", s);
    assert.equal(s.documentsAccountFilter, 3);
    vm.runInContext("selectDocumentsConnection(8)", s);
    assert.equal(s.documentsAccountFilter, null);
    s.documentsAccountFilter = 1;
    vm.runInContext("selectDocumentsConnection(-1)", s);
    assert.equal(s.documentsAccountFilter, null);
});

test("without a bank login the menu keeps archived accounts that hold documents (#2714)", () => {
    const s = documentsModel();
    const menu = () => Array.from(vm.runInContext("accountMenuOptions(a => `Konto ${a.id}`, true, sections())", s), o => o.title);
    assert.deepEqual(menu(), ["Alle Konten", "Ohne Konto", "G", "Konto 1", "Konto 2", "Konto 3"]);
    // the one without documents only while it is selected
    s.documentsAccountFilter = 4;
    assert.deepEqual(menu(), ["Alle Konten", "Ohne Konto", "G", "Konto 1", "Konto 2", "Konto 3", "Konto 4"]);
    s.documentsAccountFilter = null;
    s.documentsConnectionFilter = -1;
    assert.deepEqual(ids(s), [1, 2, 3]);
});
