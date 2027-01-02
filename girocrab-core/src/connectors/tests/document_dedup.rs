//! A fetched document whose content is already in the vault is not stored again (#4111),
//! whatever way the copy came in.

use crate::connectors::*;
use crate::documents::RemoteDocument;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

fn vault(name: &str) -> (crate::test_support::TempDir, std::sync::Arc<Vault>) {
    let dir = crate::test_support::TempDir::new(name);
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    (dir, v)
}

fn connection(v: &Vault) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name) VALUES ('ffb', 'Testbank', 'x')",
        [],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn account(external_ref: &str) -> RemoteAccount {
    RemoteAccount {
        external_ref: external_ref.into(),
        name: external_ref.into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 0,
        balance_date: "2026-12-01".into(),
    }
}

const PDF: &[u8] = b"%PDF-1.4 Kontoauszug 11/2026";

fn fetched(account_ref: &str, source: &str) -> RemoteDocument {
    RemoteDocument {
        account_ref: account_ref.into(),
        booking_external_id: None,
        title: "Kontoauszug".into(),
        doc_type: "kontoauszug".into(),
        mime_type: "application/pdf".into(),
        file_name: "auszug.pdf".into(),
        bytes: PDF.to_vec(),
        source_url: source.into(),
        date: "2026-11-30".into(),
        delivered: String::new(),
    }
}

/// The copy a file import stored, with or without an account.
fn imported(v: &Vault, account_id: Option<i64>, booking_id: Option<i64>) -> i64 {
    crate::documents::insert_doc(
        &v.db().unwrap(),
        booking_id,
        account_id,
        "Import",
        "kontoauszug",
        "application/pdf",
        "import.pdf",
        PDF,
        "import:1",
        "2026-11-30",
    )
    .unwrap()
    .unwrap()
}

fn account_id(v: &Vault, external_ref: &str) -> i64 {
    v.db()
        .unwrap()
        .query_row(
            "SELECT id FROM accounts WHERE external_ref = ?1",
            [external_ref],
            |r| r.get(0),
        )
        .unwrap()
}

/// `(source_url, account_id)` of every stored document.
fn stored(v: &Vault) -> Vec<(String, Option<i64>)> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT source_url, account_id FROM booking_documents ORDER BY id")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn an_imported_document_with_the_same_content_is_not_stored_again() {
    let (_dir, v) = vault("girocrab-dedup-import");
    let c = connection(&v);
    imported(&v, None, None);
    let data = FetchResult {
        accounts: vec![account("giro")],
        documents: vec![
            fetched("giro", "ffb:postfach:1"),
            fetched("", "ffb:postfach:2"),
        ],
        ..Default::default()
    };
    let s = store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(s.documents_imported, 0);
    // one document, and the copy without an account got the one the bank named
    assert_eq!(
        stored(&v),
        [("import:1".to_string(), Some(account_id(&v, "giro")))]
    );
}

#[test]
fn the_account_of_a_stored_copy_is_never_changed() {
    let (_dir, v) = vault("girocrab-dedup-keep");
    let c = connection(&v);
    let first = FetchResult {
        accounts: vec![account("giro"), account("tagesgeld")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, first).unwrap();
    let giro = account_id(&v, "giro");
    imported(&v, Some(giro), None);
    let data = FetchResult {
        documents: vec![fetched("tagesgeld", "ffb:postfach:1")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(stored(&v), [("import:1".to_string(), Some(giro))]);
}

#[test]
fn a_guessed_account_is_not_given_to_a_stored_copy() {
    let (_dir, v) = vault("girocrab-dedup-guess");
    let c = connection(&v);
    imported(&v, None, None);
    // the bank names an account the fetch does not know
    let data = FetchResult {
        accounts: vec![account("giro")],
        documents: vec![fetched("unbekannt", "ffb:postfach:1")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(stored(&v), [("import:1".to_string(), None)]);
}

/// Bookings `a` and `b` on the account `giro`; the id of a booking by its external id.
fn with_bookings(v: &Vault, c: i64) -> impl Fn(&str) -> i64 + '_ {
    let booking = |id: &str| RemoteTransaction {
        account_ref: "giro".into(),
        external_id: id.into(),
        booking_date: "2026-11-30".into(),
        value_date: "2026-11-30".into(),
        amount_cents: -10_00,
        currency: "EUR".into(),
        purpose: format!("Rechnung {id}"),
        ..Default::default()
    };
    let first = FetchResult {
        accounts: vec![account("giro")],
        transactions: vec![booking("a"), booking("b")],
        ..Default::default()
    };
    store_fetch(v, ConnectorKind::Ffb, c, first).unwrap();
    move |id| {
        v.db()
            .unwrap()
            .query_row(
                "SELECT id FROM transactions WHERE external_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
    }
}

/// A fetched document the bank files at a booking.
fn at(booking: &str, source: &str) -> RemoteDocument {
    RemoteDocument {
        booking_external_id: Some(booking.into()),
        ..fetched("giro", source)
    }
}

fn booking_of(v: &Vault, source: &str) -> Option<i64> {
    v.db()
        .unwrap()
        .query_row(
            "SELECT booking_id FROM booking_documents WHERE source_url = ?1",
            [source],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn the_same_receipt_at_another_booking_is_stored() {
    // one receipt can belong to two bookings (#2803)
    let (_dir, v) = vault("girocrab-dedup-booking");
    let c = connection(&v);
    let booking = with_bookings(&v, c);
    imported(&v, Some(account_id(&v, "giro")), Some(booking("a")));
    let data = FetchResult {
        documents: vec![at("a", "ffb:postfach:1"), at("b", "ffb:postfach:2")],
        ..Default::default()
    };
    let s = store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(s.documents_imported, 1, "only the one at booking b");
    let sources: Vec<String> = stored(&v).into_iter().map(|(s, _)| s).collect();
    assert_eq!(sources, ["import:1", "ffb:postfach:2"]);
}

#[test]
fn a_stored_copy_without_a_booking_gets_the_one_the_bank_names() {
    let (_dir, v) = vault("girocrab-dedup-link");
    let c = connection(&v);
    let booking = with_bookings(&v, c);
    imported(&v, None, None);
    let data = || FetchResult {
        documents: vec![at("b", "ffb:postfach:1")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data()).unwrap();
    assert_eq!(stored(&v).len(), 1);
    assert_eq!(booking_of(&v, "import:1"), Some(booking("b")));
    assert_eq!(
        stored(&v)[0].1,
        Some(account_id(&v, "giro")),
        "and its account"
    );
}

#[test]
fn a_copy_the_user_unlinked_stays_unlinked() {
    let (_dir, v) = vault("girocrab-dedup-unlinked");
    let c = connection(&v);
    let booking = with_bookings(&v, c);
    let id = imported(&v, Some(account_id(&v, "giro")), Some(booking("b")));
    v.link_document(id, None).unwrap();
    let data = FetchResult {
        documents: vec![at("b", "ffb:postfach:1")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(stored(&v).len(), 1);
    assert_eq!(booking_of(&v, "import:1"), None);
}

#[test]
fn a_booking_that_has_the_content_gets_no_second_copy() {
    // a second copy without a booking stays as it is when the booking already has the content
    let (_dir, v) = vault("girocrab-dedup-second-copy");
    let c = connection(&v);
    let booking = with_bookings(&v, c);
    let giro = account_id(&v, "giro");
    imported(&v, Some(giro), Some(booking("b")));
    crate::documents::insert_doc(
        &v.db().unwrap(),
        None,
        Some(giro),
        "Import",
        "kontoauszug",
        "application/pdf",
        "import.pdf",
        PDF,
        "import:2",
        "2026-11-30",
    )
    .unwrap();
    let data = FetchResult {
        documents: vec![at("b", "ffb:postfach:1")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(stored(&v).len(), 2);
    assert_eq!(booking_of(&v, "import:2"), None);
}

#[test]
fn a_copy_moved_to_another_login_gets_no_booking() {
    // like the link through the bank's name: an account of another login keeps its copy unlinked
    let (_dir, v) = vault("girocrab-dedup-other-login");
    let c = connection(&v);
    let _bookings = with_bookings(&v, c);
    let other = connection(&v);
    let data = FetchResult {
        accounts: vec![account("depot")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, other, data).unwrap();
    imported(&v, Some(account_id(&v, "depot")), None);
    let data = FetchResult {
        documents: vec![at("b", "ffb:postfach:1")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(stored(&v).len(), 1);
    assert_eq!(booking_of(&v, "import:1"), None);
}

#[test]
fn a_deleted_document_comes_back_once() {
    // #3020: the deleted copy is no longer in the vault, so its content is new again
    let (_dir, v) = vault("girocrab-dedup-deleted");
    let c = connection(&v);
    let id = imported(&v, None, None);
    v.delete_document(id).unwrap();
    let data = || FetchResult {
        accounts: vec![account("giro")],
        documents: vec![
            fetched("giro", "ffb:postfach:1"),
            fetched("giro", "ffb:postfach:2"),
        ],
        ..Default::default()
    };
    assert_eq!(
        store_fetch(&v, ConnectorKind::Ffb, c, data())
            .unwrap()
            .documents_imported,
        1
    );
    assert_eq!(
        store_fetch(&v, ConnectorKind::Ffb, c, data())
            .unwrap()
            .documents_imported,
        0
    );
    assert_eq!(stored(&v).len(), 1);
}

/// The bank's name of a copy the fetch skipped is kept (#4111): a Volkswagen Bank statement stays
/// in the list of its login and is not fetched again on every sync, until the user deletes the
/// copy (#3020).
#[test]
fn the_bank_name_of_a_skipped_copy_is_known_until_the_copy_is_deleted() {
    let (_dir, v) = vault("girocrab-dedup-name");
    let c = connection(&v);
    let copy = imported(&v, None, None);
    let data = FetchResult {
        accounts: vec![account("giro")],
        documents: vec![fetched("giro", "volkswagenbank:archive:A")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    let state = crate::secret::SecretJson::from(serde_json::json!({"documents": ["123:A"]}));
    let forgotten = |v: &Vault| {
        crate::connectors::volkswagen_bank::forget_missing(&v.db().unwrap(), &state)
            .unwrap()
            .is_some()
    };
    assert!(!forgotten(&v), "the statement is known by the bank's name");
    v.delete_document(copy).unwrap();
    assert!(forgotten(&v), "deleted: fetched once more");
}

/// The connectors that list what they know by prefix see the names too.
#[test]
fn the_known_documents_of_a_login_include_skipped_copies() {
    let (_dir, v) = vault("girocrab-dedup-listed");
    let c = connection(&v);
    imported(&v, None, None);
    let data = FetchResult {
        accounts: vec![account("giro")],
        documents: vec![fetched("giro", "ffb:postfach:7")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert!(v.ffb_stored_documents().unwrap().contains("7"));
}

/// A comdirect PostBox document known only under its further name (#4111) still gets its account
/// later: the connector receives the copy's bytes to identify the account, and a stub that names
/// the account assigns it.
#[test]
fn a_copy_known_by_its_bank_name_still_gets_its_account_later() {
    let (_dir, v) = vault("girocrab-dedup-alias-account");
    let c = connection(&v);
    imported(&v, None, None);
    let source = "comdirect:postbox:9";
    // the bank names no account yet
    let first = FetchResult {
        accounts: vec![account("giro")],
        documents: vec![fetched("", source)],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, first).unwrap();
    assert_eq!(
        v.comdirect_unassigned_bytes().unwrap().get(source),
        Some(&PDF.to_vec())
    );
    // a later fetch knows the account and sends only a stub
    let mut stub = fetched("giro", source);
    stub.bytes.clear();
    let later = FetchResult {
        documents: vec![stub],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, later).unwrap();
    assert_eq!(
        stored(&v),
        [("import:1".to_string(), Some(account_id(&v, "giro")))]
    );
}

/// The bank's name goes with the copy the fetch found at the booking the bank names, not with an
/// older copy at another booking (#2803): deleting the found copy makes the document unknown again,
/// so it comes back once (#3020).
#[test]
fn the_bank_name_goes_with_the_copy_at_the_named_booking() {
    let (_dir, v) = vault("girocrab-dedup-name-booking");
    let c = connection(&v);
    let booking = with_bookings(&v, c);
    let giro = Some(account_id(&v, "giro"));
    imported(&v, giro, Some(booking("a")));
    let b = booking("b");
    let at_b = crate::documents::insert_doc(
        &v.db().unwrap(),
        Some(b),
        giro,
        "Import",
        "kontoauszug",
        "application/pdf",
        "import.pdf",
        PDF,
        "import:2",
        "2026-11-30",
    )
    .unwrap()
    .unwrap();
    let data = FetchResult {
        documents: vec![at("b", "ffb:postfach:1")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(stored(&v).len(), 2, "the copy at b is the document");
    assert!(v.ffb_stored_documents().unwrap().contains("1"));
    v.delete_document(at_b).unwrap();
    assert!(
        !v.ffb_stored_documents().unwrap().contains("1"),
        "deleted with the copy it was found as"
    );
}

/// A Trade Republic receipt found as a stored copy links to its booking when the booking comes
/// in a later fetch, as a receipt stored under the bank's name does (#1660, #4111).
#[test]
fn a_receipt_found_as_a_copy_links_to_its_later_booking() {
    let (_dir, v) = vault("girocrab-dedup-receipt-link");
    let c = v
        .add_bank_connection(ConnectorKind::TradeRepublic, String::new(), "login".into())
        .unwrap();
    let store = |transactions: Vec<RemoteTransaction>, documents: Vec<RemoteDocument>| {
        let data = FetchResult {
            accounts: vec![account("tr:cash")],
            transactions,
            documents,
            ..Default::default()
        };
        store_fetch(&v, ConnectorKind::TradeRepublic, c, data).unwrap();
    };
    store(vec![], vec![]);
    let copy = imported(&v, Some(account_id(&v, "tr:cash")), None);
    store(vec![], vec![fetched("tr:cash", "tr:doc:1")]);
    assert_eq!(stored(&v).len(), 1, "the import is the receipt");
    let booking = RemoteTransaction {
        account_ref: "tr:cash".into(),
        external_id: "item-1".into(),
        booking_date: "2026-11-30".into(),
        value_date: "2026-11-30".into(),
        amount_cents: -10_00,
        currency: "EUR".into(),
        ..Default::default()
    };
    // the later pass sends the known receipt without its bytes
    let stub = RemoteDocument {
        booking_external_id: Some("item-1".into()),
        bytes: Vec::new(),
        ..fetched("tr:cash", "tr:doc:1")
    };
    store(vec![booking], vec![stub]);
    let linked: Option<i64> = v
        .db()
        .unwrap()
        .query_row(
            "SELECT booking_id FROM booking_documents WHERE id = ?1",
            [copy],
            |r| r.get(0),
        )
        .unwrap();
    assert!(linked.is_some(), "linked through the bank's name");
}

/// A C24 statement found as a stored copy counts as known: it is not downloaded again (#4111).
#[test]
fn a_c24_statement_found_as_a_copy_is_known() {
    let (_dir, v) = vault("girocrab-dedup-c24");
    let c = connection(&v);
    imported(&v, None, None);
    let data = FetchResult {
        accounts: vec![account("giro")],
        documents: vec![fetched("giro", "c24:statement:1:2026-11-30:auszug")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(stored(&v).len(), 1);
    assert!(
        v.c24_known_documents()
            .unwrap()
            .contains("1:2026-11-30:auszug")
    );
}

/// Linked through a further bank name, a receipt goes to no booking that has its content
/// already: one copy per booking (#4111).
#[test]
fn a_receipt_found_by_a_further_name_is_not_a_second_copy_at_its_booking() {
    let (_dir, v) = vault("girocrab-dedup-receipt-twice");
    let c = v
        .add_bank_connection(ConnectorKind::TradeRepublic, String::new(), "login".into())
        .unwrap();
    let store = |transactions: Vec<RemoteTransaction>, documents: Vec<RemoteDocument>| {
        let data = FetchResult {
            accounts: vec![account("tr:cash")],
            transactions,
            documents,
            ..Default::default()
        };
        store_fetch(&v, ConnectorKind::TradeRepublic, c, data).unwrap();
    };
    let booking = RemoteTransaction {
        account_ref: "tr:cash".into(),
        external_id: "item-1".into(),
        booking_date: "2026-11-30".into(),
        value_date: "2026-11-30".into(),
        amount_cents: -10_00,
        currency: "EUR".into(),
        ..Default::default()
    };
    store(vec![booking.clone()], vec![]);
    let cash = Some(account_id(&v, "tr:cash"));
    let booking_id: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM transactions WHERE external_id = 'item-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let loose = imported(&v, cash, None);
    crate::documents::insert_doc(
        &v.db().unwrap(),
        Some(booking_id),
        cash,
        "Import",
        "kontoauszug",
        "application/pdf",
        "import.pdf",
        PDF,
        "import:2",
        "2026-11-30",
    )
    .unwrap();
    // found without a booking: the name goes with the loose copy
    store(vec![], vec![fetched("tr:cash", "tr:doc:1")]);
    let stub = RemoteDocument {
        booking_external_id: Some("item-1".into()),
        bytes: Vec::new(),
        ..fetched("tr:cash", "tr:doc:1")
    };
    store(vec![booking], vec![stub]);
    let at_booking: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM booking_documents WHERE booking_id = ?1",
            [booking_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(at_booking, 1, "the copy there is the receipt");
    assert_eq!(booking_of_id(&v, loose), None);
}

fn booking_of_id(v: &Vault, id: i64) -> Option<i64> {
    v.db()
        .unwrap()
        .query_row(
            "SELECT booking_id FROM booking_documents WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

/// A document known by a further bank name is not stored again when a later download brings
/// other bytes (#4111).
#[test]
fn a_document_known_by_a_further_name_is_not_stored_again_with_other_bytes() {
    let (_dir, v) = vault("girocrab-dedup-other-bytes");
    imported(&v, None, None);
    let once = |bytes: &[u8]| {
        crate::documents::insert_doc_once(
            &v.db().unwrap(),
            None,
            None,
            "Abrechnung",
            "kontoauszug",
            "application/pdf",
            "abrechnung.pdf",
            bytes,
            "portal:statement:1",
            "2026-11-30",
        )
        .unwrap()
    };
    assert_eq!(once(PDF), None, "the import is the document");
    assert_eq!(once(b"%PDF-1.4 Kontoauszug 11/2026, neu erzeugt"), None);
    assert_eq!(stored(&v).len(), 1);
}
