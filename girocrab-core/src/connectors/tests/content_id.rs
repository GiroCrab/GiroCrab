use std::sync::Arc;

use crate::connectors::*;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

fn tx(date: &str, cents: i64, who: &str) -> RemoteTransaction {
    RemoteTransaction {
        account_ref: "ACC".into(),
        booking_date: date.into(),
        value_date: date.into(),
        amount_cents: cents,
        currency: "EUR".into(),
        counterparty: who.into(),
        purpose: "Einkauf".into(),
        ..Default::default()
    }
}

#[test]
fn content_ids_carry_the_prefix() {
    let id = tx("2026-11-01", -350, "Bäckerei").content_id(0);
    assert!(is_content_id(&id, CONTENT_ID_PREFIX), "{id}");
}

#[test]
fn ids_count_per_content_not_per_position() {
    let coffee = tx("2026-11-05", -350, "Café");
    let rent = tx("2026-11-01", -90_000, "Vermieter");
    let ids = |list: &[&RemoteTransaction]| {
        let mut c = ContentIds::default();
        list.iter().map(|t| c.next(t)).collect::<Vec<_>>()
    };
    // two identical coffees on one day stay two ids
    let a = ids(&[&coffee, &coffee, &rent]);
    assert_ne!(a[0], a[1]);
    // a moved window / new booking in front changes nothing
    let new = tx("2026-11-10", -1_000, "Kiosk");
    let b = ids(&[&new, &rent, &coffee, &coffee]);
    assert_eq!((&b[2], &b[3], &b[1]), (&a[0], &a[1], &a[2]));
}

#[test]
fn since_is_per_account_with_a_common_floor() {
    let d = |s: &str| jiff::civil::Date::strptime("%Y-%m-%d", s).unwrap();
    let newest = vec![
        ("A".to_string(), Some("2026-11-01".to_string())),
        ("B".to_string(), Some("2026-10-01".to_string())), // lagging behind
        ("C".to_string(), None),                           // no bookings (depot)
    ];
    let (since, per) = since_window(d("2026-11-12"), 90, &newest, None);
    assert_eq!(per["A"], "2026-10-22");
    assert_eq!(per["B"], "2026-09-21");
    assert_eq!(per["C"], "2026-08-14");
    // connectors fetching everything at once start at the earliest account
    assert_eq!(since, "2026-09-21");
    // whole connection not synced for long: older than `days` is kept
    let (since, per) = since_window(
        d("2026-11-12"),
        90,
        &[("A".to_string(), Some("2026-01-01".to_string()))],
        None,
    );
    assert_eq!(
        (since.as_str(), per["A"].as_str()),
        ("2025-12-22", "2025-12-22")
    );
    let (since, _) = since_window(d("2026-11-12"), 90, &[], None);
    assert_eq!(since, "2026-08-14");
}

fn setup() -> (Arc<Vault>, i64) {
    let p_dir = crate::test_support::TempDir::new("girocrab-cid");
    let p = p_dir.join("v.db");
    let v = Vault::open(p.to_string_lossy().to_string(), vec![5u8; 32]).unwrap();
    let conn = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    (v, conn)
}

fn fetch(txs: Vec<RemoteTransaction>) -> FetchResult {
    FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: "ACC".into(),
            name: "Giro".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Checking,
            balance_cents: 0,
            balance_date: "2026-11-10".into(),
        }],
        transactions: txs,
        ..Default::default()
    }
}

fn ext_ids(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT external_id FROM transactions ORDER BY id")
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn legacy_content_ids_are_adopted_not_duplicated() {
    let (v, conn) = setup();
    let coffee = tx("2026-11-05", -350, "Café");
    // stored by an older version: two identical coffees, DefaultHasher ids
    let mut old = vec![coffee.clone(), coffee.clone()];
    old[0].external_id = "h0123456789abcdef".into();
    old[1].external_id = "hfedcba9876543210".into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(old)).unwrap();
    // same bookings with the new FNV ids
    let mut ids = ContentIds::default();
    let mut new = vec![coffee.clone(), coffee.clone()];
    for t in &mut new {
        t.external_id = ids.next(t);
    }
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(new.clone())).unwrap();
    assert_eq!(s.transactions_imported, 0);
    let stored = ext_ids(&v);
    assert_eq!(stored.len(), 2);
    assert!(stored.contains(&new[0].external_id) && stored.contains(&new[1].external_id));
    // and a third, genuinely new identical coffee is still imported
    let mut ids = ContentIds::default();
    let mut three = vec![coffee.clone(), coffee.clone(), coffee];
    for t in &mut three {
        t.external_id = ids.next(t);
    }
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(three)).unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 3);
}

#[test]
fn switching_from_mt940_to_camt_does_not_duplicate_booking() {
    let (v, conn) = setup();
    let salary = tx("2026-11-05", 250_000, "SVWZ+Gehalt");
    // first delivered as MT940: content id
    let mut mt940 = salary.clone();
    mt940.external_id = ContentIds::default().next(&mt940);
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![mt940])).unwrap();
    assert_eq!(ext_ids(&v).len(), 1);
    // the same booking now comes from camt under a reference id (#1715)
    let mut camt = salary;
    camt.external_id = "camt:REF1".into();
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![camt])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    let stored = ext_ids(&v);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0], "camt:REF1");
}

/// comdirect switched from its API to FinTS (#3155): two payments of one amount to
/// one party on one day are taken over each by its own text, although the two ways
/// write the party a little differently. Both used to be stored a second time.
#[test]
fn switching_comdirect_takes_over_two_equal_payments_of_one_day() {
    let (v, conn) = setup();
    let pay = |id: &str, who: &str, purpose: &str| RemoteTransaction {
        external_id: id.into(),
        purpose: purpose.into(),
        ..tx("2026-11-05", -10_493, who)
    };
    let login = |txs| {
        let mut f = fetch(txs);
        f.accounts[0].iban = "DE10200411550123456789".into();
        f
    };
    let api = login(vec![
        pay("A/1", "ZAHLDIENST EUROPE", "1001, Ihr Einkauf"),
        pay("A/2", "ZAHLDIENST EUROPE", "2002, Ihr Einkauf"),
    ]);
    store_fetch(&v, ConnectorKind::Comdirect, conn, api).unwrap();
    v.switch_comdirect_access(conn).unwrap();
    let fints = login(vec![
        pay("camt:B/2", "Zahldienst Europe S.A.", "2002, Ihr Ei nkauf"),
        pay("camt:B/1", "Zahldienst Europe S.A.", "1001, Ihr Ei nkauf"),
    ]);
    let s = store_fetch(&v, ConnectorKind::FinTsGeneric, conn, fints).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v), ["camt:B/1", "camt:B/2"]);
}

/// Deutsche Bank: the MT940 purpose starts with the SEPA purpose code that camt
/// carries in `Purp/Cd` (#2278).
fn loan_payment(purpose: &str, code: &str, external_id: &str) -> RemoteTransaction {
    RemoteTransaction {
        purpose: purpose.into(),
        purpose_code: code.into(),
        external_id: external_id.into(),
        ..tx("2026-11-30", -120_000, "Deutsche Bank")
    }
}

#[test]
fn switching_to_camt_ignores_the_purpose_code_in_front_of_the_mt940_purpose() {
    let (v, conn) = setup();
    let mut mt940 = loan_payment("OTHR Baufinanzierung, Leistungen zum 30.11.2026", "", "");
    mt940.external_id = ContentIds::default().next(&mt940);
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![mt940])).unwrap();
    let camt = loan_payment(
        "Baufinanzierung, Leistungen zum 30.11.2026",
        "OTHR",
        "camt:REF1",
    );
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![camt])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v), ["camt:REF1"]);
}

#[test]
fn switching_to_camt_keeps_a_purpose_that_starts_with_another_code() {
    let (v, conn) = setup();
    let mut mt940 = loan_payment("OTHR Baufinanzierung, Leistungen zum 30.11.2026", "", "");
    mt940.external_id = ContentIds::default().next(&mt940);
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![mt940])).unwrap();
    // only the code the camt booking names is removed
    let camt = loan_payment(
        "Baufinanzierung, Leistungen zum 30.11.2026",
        "PENS",
        "camt:REF1",
    );
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![camt])).unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

#[test]
fn switching_to_camt_matches_when_both_purposes_start_with_the_code() {
    let (v, conn) = setup();
    let mut mt940 = loan_payment("OTHR Rechnung 42", "", "");
    mt940.external_id = ContentIds::default().next(&mt940);
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![mt940])).unwrap();
    let camt = loan_payment("OTHR Rechnung 42", "OTHR", "camt:REF1");
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![camt])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v), ["camt:REF1"]);
}

/// camt first, MT940 later as fallback (#2549): the MT940 booking is the camt row's.
fn camt_then_mt940(mt940_purposes: &[&str]) -> (Arc<Vault>, i64, u32) {
    let (v, conn) = setup();
    let camt = loan_payment(
        "EREF+Beleg 7 MREF+M1 SVWZ+Baufinanzierung, Leistungen zum 30.11.2026",
        "OTHR",
        "camt:REF1",
    );
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![camt])).unwrap();
    let mut ids = ContentIds::default();
    let mt940 = mt940_purposes
        .iter()
        .map(|p| {
            let mut t = loan_payment(p, "", "");
            t.external_id = ids.next(&t);
            t
        })
        .collect();
    let mut f = fetch(mt940);
    f.mt940_accounts = vec!["ACC".into()];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, f).unwrap();
    (v, conn, s.transactions_imported)
}

#[test]
fn mt940_after_camt_leaves_the_camt_row_alone() {
    let (v, conn, imported) = camt_then_mt940(&["OTHR Baufinanzierung, Leistungen zum 30.11.2026"]);
    assert_eq!(imported, 0);
    assert_eq!(ext_ids(&v), ["camt:REF1"]);
    let (text, code): (String, String) = v
        .db()
        .unwrap()
        .query_row("SELECT purpose, purpose_code FROM transactions", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert!(text.starts_with("EREF+Beleg 7"), "{text}");
    assert_eq!(code, "OTHR");
    // camt again: still the one row
    let camt = loan_payment(
        "EREF+Beleg 7 MREF+M1 SVWZ+Baufinanzierung, Leistungen zum 30.11.2026",
        "OTHR",
        "camt:REF1",
    );
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![camt])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v), ["camt:REF1"]);
}

#[test]
fn mt940_after_camt_keeps_a_second_identical_booking() {
    let purpose = "OTHR Baufinanzierung, Leistungen zum 30.11.2026";
    let (v, _, imported) = camt_then_mt940(&[purpose, purpose]);
    assert_eq!(imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

#[test]
fn camt_booking_without_reference_is_not_taken_for_a_stored_camt_row() {
    let (v, conn) = setup();
    let purpose = "EREF+Beleg 7 MREF+M1 SVWZ+Baufinanzierung, Leistungen zum 30.11.2026";
    let camt = loan_payment(purpose, "OTHR", "camt:REF1");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![camt])).unwrap();
    // a later camt fetch: another booking with the same content, without a bank reference
    let mut second = loan_payment(purpose, "OTHR", "");
    second.external_id = ContentIds::default().next(&second);
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![second])).unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

#[test]
fn mt940_after_camt_keeps_another_purpose() {
    let (v, _, imported) = camt_then_mt940(&["OTHR Sondertilgung 30.11.2026"]);
    assert_eq!(imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

#[test]
fn deleted_legacy_booking_stays_deleted_when_adopted() {
    let (v, conn) = setup();
    let mut old = tx("2026-11-05", -350, "Café");
    old.external_id = "h0123456789abcdef".into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![old.clone()])).unwrap();
    v.db()
        .unwrap()
        .execute("UPDATE transactions SET deleted_ms = 5", [])
        .unwrap();
    let mut new = old;
    new.external_id = ContentIds::default().next(&new);
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![new.clone()])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v), [new.external_id]);
    let deleted: Option<i64> = v
        .db()
        .unwrap()
        .query_row("SELECT deleted_ms FROM transactions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(deleted, Some(5));
}

#[test]
fn empty_external_ids_do_not_collapse() {
    let (v, conn) = setup();
    let coffee = tx("2026-11-05", -350, "Café");
    let txs = vec![coffee.clone(), coffee, tx("2026-11-06", -500, "Kiosk")];
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(txs.clone())).unwrap();
    let ids = ext_ids(&v);
    assert_eq!(ids.len(), 3);
    assert!(ids.iter().all(|i| is_content_id(i, CONTENT_ID_PREFIX)));
    // deterministic: the next sync adds nothing
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(txs)).unwrap();
    assert_eq!(s.transactions_imported, 0);
}

#[test]
fn refetch_fills_empty_field_groups_and_heals_text() {
    let (v, conn) = setup();
    let row = || -> [String; 8] {
        v.db()
            .unwrap()
            .query_row(
                "SELECT counterparty, purpose, purpose_code, gvc, end_to_end_id, mandate_id, creditor_id, item_refs
                   FROM transactions",
                [],
                |r| Ok(std::array::from_fn(|i| r.get(i).unwrap())),
            )
            .unwrap()
    };
    let mut first = tx("2026-11-09", -90_000, "Caf\u{FFFD} Nord");
    first.external_id = "t1".into();
    first.gvc = "116".into();
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![first.clone()]),
    )
    .unwrap();
    // no text from the bank: the corrupted name stays rather than going blank
    let blank = RemoteTransaction {
        counterparty: String::new(),
        ..first.clone()
    };
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![blank])).unwrap();
    assert_eq!(row()[0], "Caf\u{FFFD} Nord");
    let again = RemoteTransaction {
        counterparty: "Café Nord".into(),
        purpose_code: "RINP".into(),
        gvc: "117".into(),
        end_to_end_id: "E2E-1".into(),
        mandate_id: "M-1".into(),
        creditor_id: "C-1".into(),
        item_refs: "A1".into(),
        ..first
    };
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![again])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    // healed and filled; the codes are a pair the bank sent together, so a
    // half-stored pair is left alone
    assert_eq!(
        row(),
        [
            "Café Nord",
            "Einkauf",
            "",
            "116",
            "E2E-1",
            "M-1",
            "C-1",
            "A1"
        ]
    );
}

#[test]
fn refetch_names_a_stored_booking_without_counterparty() {
    // comdirect card payments were stored without counterparty before #1135
    let (v, conn) = setup();
    let counterparty = || -> String {
        v.db()
            .unwrap()
            .query_row("SELECT counterparty FROM transactions", [], |r| r.get(0))
            .unwrap()
    };
    let mut first = tx("2026-11-14", -2_340, "");
    first.external_id = "t1".into();
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![first.clone()]),
    )
    .unwrap();
    let named = RemoteTransaction {
        counterparty: "Beispielladen GmbH".into(),
        ..first
    };
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![named.clone()]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(counterparty(), "Beispielladen GmbH");
    // a stored name is never replaced by another one
    let other = RemoteTransaction {
        counterparty: "Anderer Name".into(),
        ..named
    };
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![other])).unwrap();
    assert_eq!(counterparty(), "Beispielladen GmbH");
}

#[test]
fn refetch_fills_an_empty_booking_text() {
    // Hanseatic interest bookings were stored without any text before their
    // booking key was read
    let (v, conn) = setup();
    let text = || -> String {
        v.db()
            .unwrap()
            .query_row("SELECT booking_text FROM transactions", [], |r| r.get(0))
            .unwrap()
    };
    let mut first = tx("2026-10-30", 1_972, "");
    first.external_id = "t1".into();
    store_fetch(
        &v,
        ConnectorKind::HanseaticBank,
        conn,
        fetch(vec![first.clone()]),
    )
    .unwrap();
    let keyed = RemoteTransaction {
        booking_text: "Abschluss".into(),
        ..first
    };
    let s = store_fetch(
        &v,
        ConnectorKind::HanseaticBank,
        conn,
        fetch(vec![keyed.clone()]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(text(), "Abschluss");
    // a stored text is never replaced by another one
    let other = RemoteTransaction {
        booking_text: "Anderer Text".into(),
        ..keyed
    };
    store_fetch(&v, ConnectorKind::HanseaticBank, conn, fetch(vec![other])).unwrap();
    assert_eq!(text(), "Abschluss");
}

/// A booking imported from a MoneyMoney export into the fetched account.
fn imported_row(v: &Vault, ext: &str, t: &RemoteTransaction, note: &str) {
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                                      counterparty, purpose, note)
             SELECT id, ?1, ?2, ?2, ?3, ?4, ?5, ?6 FROM accounts",
            rusqlite::params![ext, t.booking_date, t.amount_cents, t.counterparty, t.purpose, note],
        )
        .unwrap();
}

/// `(external_id, note)` of the live bookings.
fn live(v: &Vault) -> Vec<(String, String)> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT external_id, note FROM transactions WHERE deleted_ms IS NULL ORDER BY id")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// `(external_id, currency)` of the live bookings.
fn live_currencies(v: &Vault) -> Vec<(String, String)> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT external_id, currency FROM transactions WHERE deleted_ms IS NULL ORDER BY id",
        )
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn in_usd(v: &Vault, ext: &str) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET currency = 'USD' WHERE external_id = ?1",
            [ext],
        )
        .unwrap();
}

/// The same number in another currency is another amount (#2884). `mm-1` has another
/// purpose (found by name only), `mm-2` the booking's fingerprint.
#[test]
fn new_booking_does_not_adopt_an_imported_row_in_another_currency() {
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    let mut coffee = tx("2026-11-05", -350, "Café");
    coffee.external_id = "t1".into();
    let mut kiosk = tx("2026-11-08", -1_200, "Kiosk");
    kiosk.external_id = "t2".into();
    let mut other_text = coffee.clone();
    other_text.purpose = "Frühstück".into();
    imported_row(&v, "mm-1", &other_text, "");
    imported_row(&v, "mm-2", &kiosk, "");
    let fp = crate::importers::moneymoney_import::fingerprint(
        &kiosk.booking_date,
        kiosk.amount_cents,
        "",
        &kiosk.counterparty,
        &kiosk.purpose,
    );
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET import_fp = ?1 WHERE external_id = 'mm-2'",
            [fp],
        )
        .unwrap();
    in_usd(&v, "mm-1");
    in_usd(&v, "mm-2");

    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![coffee, kiosk]),
    )
    .unwrap();

    assert_eq!(s.transactions_imported, 2);
    assert_eq!(
        live_currencies(&v),
        [
            ("mm-1".into(), "USD".into()),
            ("mm-2".into(), "USD".into()),
            ("t1".into(), "EUR".into()),
            ("t2".into(), "EUR".into()),
        ]
    );
}

#[test]
fn stored_booking_does_not_merge_into_an_imported_row_in_another_currency() {
    let (v, conn) = setup();
    let mut coffee = tx("2026-11-05", -350, "Café");
    coffee.external_id = "t1".into();
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![coffee.clone()]),
    )
    .unwrap();
    imported_row(&v, "mm-1", &coffee, "");
    in_usd(&v, "mm-1");

    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![coffee])).unwrap();

    assert_eq!(
        live_currencies(&v),
        [("t1".into(), "EUR".into()), ("mm-1".into(), "USD".into()),]
    );
}

#[test]
fn new_booking_adopts_its_imported_twin_but_a_hold_does_not() {
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    let mut coffee = tx("2026-11-05", -350, "Café");
    coffee.external_id = "t1".into();
    let mut hold = tx("2026-11-08", -1_200, "Kiosk");
    hold.external_id = "pending-hold-portal-1".into();
    imported_row(&v, "mm-1", &coffee, "Frühstück");
    imported_row(&v, "mm-2", &hold, "");
    // the same booking twice in one delivery is stored once
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![coffee.clone(), hold.clone(), coffee]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(
        live(&v),
        [
            ("t1".into(), "Frühstück".into()),
            ("mm-2".into(), String::new()),
            ("pending-hold-portal-1".into(), String::new()),
        ]
    );
}

#[test]
fn refetch_merges_an_untouched_duplicate_into_its_imported_twin() {
    let (v, conn) = setup();
    let mut coffee = tx("2026-11-05", -350, "Café");
    coffee.external_id = "t1".into();
    let mut rent = tx("2026-11-01", -90_000, "Vermieter");
    rent.external_id = "t2".into();
    let mut hold = tx("2026-11-08", -1_200, "Kiosk");
    hold.external_id = "pending-hold-portal-1".into();
    let all = vec![coffee.clone(), rent.clone(), hold.clone()];
    // stored before the export was imported: the bank rows exist next to their twins
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(all.clone())).unwrap();
    imported_row(&v, "mm-1", &coffee, "Frühstück");
    imported_row(&v, "mm-2", &rent, "");
    imported_row(&v, "mm-3", &hold, "");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET note = 'meins' WHERE external_id = 't2'",
            [],
        )
        .unwrap();
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(all)).unwrap();
    assert_eq!(s.transactions_imported, 0);
    // the untouched duplicate gives way to its twin; the edited one and the hold stay
    assert_eq!(
        live(&v),
        [
            ("t2".into(), "meins".into()),
            ("pending-hold-portal-1".into(), String::new()),
            ("t1".into(), "Frühstück".into()),
            ("mm-2".into(), String::new()),
            ("mm-3".into(), String::new()),
        ]
    );
}

#[test]
fn bank_dates_are_stored_as_real_days() {
    let (v, conn) = setup();
    let with = |booking: &str, value: &str| RemoteTransaction {
        booking_date: booking.into(),
        value_date: value.into(),
        ..tx("", -100, booking)
    };
    let txs = vec![
        with("2026-11-05T10:00:00", "2026-11-04"),
        with("2026-02-30", "2026-02-27"),
        with("../x", "2026-13-01"),
    ];
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(txs.clone())).unwrap();
    let rows: Vec<(String, String)> = {
        let db = v.db().unwrap();
        let mut st = db
            .prepare("SELECT booking_date, value_date FROM transactions ORDER BY id")
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let row = |b: &str, v: &str| (b.to_string(), v.to_string());
    assert_eq!(
        rows,
        vec![
            row("2026-11-05", "2026-11-04"),
            row("2026-02-27", "2026-02-27"),
            row(&crate::dates::today_iso(), ""),
        ]
    );
    // the content ids come from what the bank sent, so the next sync adds nothing
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(txs)).unwrap();
    assert_eq!(s.transactions_imported, 0);
}

/// ING: one `AcctSvcrRef` for the card fees of two girocards (#2343).
fn card_fee(card: &str) -> RemoteTransaction {
    RemoteTransaction {
        purpose: format!("GIROCARD {card} MONATLICHES ENTGELT GIROCARD (DEBITKARTE)"),
        external_id: "camt:REF1".into(),
        ..tx("2026-12-02", -149, "")
    }
}

#[test]
fn reference_in_two_camt_documents_keeps_both_bookings() {
    let (v, conn) = setup();
    // each document's parser saw the reference only once
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![card_fee("1111"), card_fee("2222")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 2);
    // fetched again: nothing new
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![card_fee("1111"), card_fee("2222")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v).len(), 2);
}

#[test]
fn booking_with_its_reference_in_two_documents_stays_one() {
    let (v, conn) = setup();
    // document 1 holds both fees, its parser gave the second a content id;
    // document 2 repeats the second fee under the reference
    let mut separated = card_fee("2222");
    separated.external_id = separated.content_id(0);
    let txs = vec![card_fee("1111"), separated, card_fee("2222")];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(txs.clone())).unwrap();
    assert_eq!(s.transactions_imported, 2);
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(txs)).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v).len(), 2);
}

#[test]
fn older_booking_under_the_reference_does_not_duplicate_the_stored_one() {
    let (v, conn) = setup();
    let rent = |date: &str| RemoteTransaction {
        purpose: "Miete".into(),
        ..tx(date, -90_000, "Vermieter")
    };
    // first fetch: December alone, it holds the reference
    let mut dec = rent("2026-12-01");
    dec.external_id = "camt:REF1".into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![dec])).unwrap();
    // a fetch reaching further back: the parser gives the reference to November now
    let mut nov = rent("2026-11-01");
    nov.external_id = "camt:REF1".into();
    let mut dec = rent("2026-12-01");
    dec.external_id = dec.content_id(0);
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![nov, dec])).unwrap();
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT booking_date FROM transactions ORDER BY booking_date")
        .unwrap();
    let dates: Vec<String> = st
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(dates, ["2026-11-01", "2026-12-01"]);
}

#[test]
fn reference_given_back_stays_stable_and_spares_an_identical_booking() {
    let (v, conn) = setup();
    let rent = |date: &str| RemoteTransaction {
        purpose: "Miete".into(),
        ..tx(date, -90_000, "Vermieter")
    };
    let mut dec = rent("2026-12-01");
    dec.external_id = "camt:REF1".into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![dec.clone()])).unwrap();
    // reaching back: November takes the reference, December came twice
    let mut nov = rent("2026-11-01");
    nov.external_id = "camt:REF1".into();
    let (mut dec0, mut dec1) = (rent("2026-12-01"), rent("2026-12-01"));
    dec0.external_id = dec0.content_id(0);
    dec1.external_id = dec1.content_id(1);
    let back = vec![nov, dec0, dec1];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(back.clone())).unwrap();
    // November and the second December payment are new
    assert_eq!(s.transactions_imported, 2);
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(back)).unwrap();
    assert_eq!(s.transactions_imported, 0);
    // the window moves on: December alone under its reference again
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![dec])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v).len(), 3);
}

/// Two bookings of the same day and amount for different payees (#2493): the loose content check
/// fits both, so the reference goes back to the booking the stored row was paid to — the first fit
/// in fetch order would be another payee, whose booking would then take the stored row's place.
#[test]
fn reference_goes_back_to_the_stored_payee_not_the_first_fit() {
    let (v, conn) = setup();
    let fee = |date: &str, payee: &str, purpose: &str, id: &str| RemoteTransaction {
        purpose: purpose.into(),
        external_id: id.into(),
        ..tx(date, -90_000, payee)
    };
    let dec = fee("2026-12-01", "Vermieter", "Miete", "camt:REF1");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![dec])).unwrap();
    // reaching back: November takes the reference, December comes twice without one. The other
    // payee stands first and its empty purpose counts as the same text.
    let mut other = fee("2026-12-01", "Falscher", "", "");
    other.external_id = other.content_id(0);
    let mut real = fee("2026-12-01", "Vermieter", "", "");
    real.external_id = real.content_id(1);
    let back = vec![
        fee("2026-11-01", "Vermieter", "Miete", "camt:REF1"),
        other,
        real,
    ];
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(back)).unwrap();
    let db = v.db().unwrap();
    let rent_rows: i64 = db
        .query_row(
            "SELECT count(*) FROM transactions
              WHERE booking_date = '2026-12-01' AND counterparty = 'Vermieter'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rent_rows, 1, "the December rent must stay one row");
    // the vault lock is not re-entrant: the count guard goes before the next one
    drop(db);
    assert_eq!(ext_ids(&v).len(), 3);
}

fn rows_of(v: &Vault, date: &str, payee: &str) -> i64 {
    v.db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM transactions WHERE booking_date = ?1 AND counterparty = ?2",
            [date, payee],
            |r| r.get(0),
        )
        .unwrap()
}

/// #2539: without a booking of the stored payee, the fallback must not hand the reference to a
/// booking naming another payee; that booking is stored on its own.
#[test]
fn fallback_does_not_give_the_reference_to_another_payee() {
    let (v, conn) = setup();
    let rent = |date: &str, payee: &str, id: &str| RemoteTransaction {
        purpose: "Miete".into(),
        external_id: id.into(),
        ..tx(date, -90_000, payee)
    };
    let dec = rent("2026-12-01", "Vermieter", "camt:REF1");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![dec])).unwrap();
    let mut other = rent("2026-12-01", "Falscher", "");
    other.external_id = other.content_id(0);
    let back = vec![rent("2026-11-01", "Vermieter", "camt:REF1"), other];
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(back)).unwrap();
    assert_eq!(rows_of(&v, "2026-12-01", "Falscher"), 1);
    assert_eq!(rows_of(&v, "2026-12-01", "Vermieter"), 1);
    assert_eq!(ext_ids(&v).len(), 3);
}

/// #2539 with #1721: a booking that now names the ultimate party and still carries the stored
/// ordinary name as `original_counterparty` is the stored booking, not another payee's.
#[test]
fn fallback_takes_the_booking_naming_the_stored_payee_as_original_counterparty() {
    let (v, conn) = setup();
    let buy = |date: &str, payee: &str, id: &str| RemoteTransaction {
        purpose: "Einkauf".into(),
        external_id: id.into(),
        ..tx(date, -4_200, payee)
    };
    let dec = buy("2026-12-01", "Zahlungsdienstleister", "camt:REF1");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![dec])).unwrap();
    let mut dec = buy("2026-12-01", "Laden", "");
    dec.original_counterparty = "Zahlungsdienstleister".into();
    dec.external_id = dec.content_id(0);
    let back = vec![buy("2026-11-01", "Zahlungsdienstleister", "camt:REF1"), dec];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(back)).unwrap();
    // only November is new
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

/// #2539: a payee the user renamed (`text_ms`) is not the bank's name. Without a counterparty
/// IBAN the fallback still takes the bank's booking instead of storing it a second time.
#[test]
fn fallback_takes_the_booking_of_a_payee_the_user_renamed() {
    let (v, conn) = setup();
    let rent = |date: &str, id: &str| RemoteTransaction {
        purpose: "Miete".into(),
        external_id: id.into(),
        ..tx(date, -90_000, "Vermieter")
    };
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![rent("2026-12-01", "camt:REF1")]),
    )
    .unwrap();
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET counterparty = 'Wohnung', text_ms = 1
              WHERE external_id = 'camt:REF1'",
            [],
        )
        .unwrap();
    let mut dec = rent("2026-12-01", "");
    dec.external_id = dec.content_id(0);
    let back = vec![rent("2026-11-01", "camt:REF1"), dec];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(back)).unwrap();
    // only November is new; December is the renamed row, not a second payment
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

/// #2539: a payee the user renamed is not the bank's; the same counterparty IBAN still tells the
/// stored booking, so it gets its reference back instead of being stored a second time.
#[test]
fn fallback_takes_the_booking_of_a_renamed_payee_by_its_iban() {
    let (v, conn) = setup();
    let rent = |date: &str, id: &str| RemoteTransaction {
        purpose: "Miete".into(),
        counterparty_iban: "DE89370400440532013000".into(),
        external_id: id.into(),
        ..tx(date, -90_000, "Vermieter")
    };
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![rent("2026-12-01", "camt:REF1")]),
    )
    .unwrap();
    let id = v
        .db()
        .unwrap()
        .query_row("SELECT id FROM transactions", [], |r| r.get(0))
        .unwrap();
    v.update_transaction_text(id, "Wohnung".into(), "Miete".into())
        .unwrap();
    let mut dec = rent("2026-12-01", "");
    dec.external_id = dec.content_id(0);
    let back = vec![rent("2026-11-01", "camt:REF1"), dec];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(back)).unwrap();
    // only November is new
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
    assert_eq!(rows_of(&v, "2026-12-01", "Wohnung"), 1);
}

/// #2539: an earlier displaced row without a payee must not take, by its fallback, the booking
/// a later displaced row was paid to.
#[test]
fn payee_pass_runs_for_every_displaced_row_before_a_fallback() {
    let (v, conn) = setup();
    let rent = |date: &str, payee: &str, id: &str| RemoteTransaction {
        purpose: "Miete".into(),
        external_id: id.into(),
        ..tx(date, -90_000, payee)
    };
    let first = vec![
        rent("2026-12-01", "", "camt:REF1"),
        rent("2026-12-01", "Vermieter", "camt:REF2"),
    ];
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(first)).unwrap();
    // reaching back: November takes both references, December's rent comes once without one
    let mut dec = rent("2026-12-01", "Vermieter", "");
    dec.external_id = dec.content_id(0);
    let back = vec![
        rent("2026-11-01", "", "camt:REF1"),
        rent("2026-11-02", "Vermieter", "camt:REF2"),
        dec,
    ];
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(back)).unwrap();
    // the rent goes back to its own row; the row without a payee is not filled with it
    assert_eq!(rows_of(&v, "2026-12-01", "Vermieter"), 1);
    assert_eq!(ext_ids(&v).len(), 4);
}

#[test]
fn reference_comes_back_although_another_account_separated_the_same_content() {
    let (v, conn) = setup();
    let rent = |account: &str, date: &str, id: &str| RemoteTransaction {
        account_ref: account.into(),
        purpose: "Miete".into(),
        external_id: id.into(),
        ..tx(date, -90_000, "Vermieter")
    };
    let two = |txs| {
        let mut f = fetch(txs);
        let mut other = f.accounts[0].clone();
        other.external_ref = "ACC2".into();
        f.accounts.push(other);
        f
    };
    let first = vec![
        rent("ACC", "2026-10-01", "camt:RA"),
        rent("ACC2", "2026-12-01", "camt:RB"),
    ];
    store_fetch(&v, ConnectorKind::Comdirect, conn, two(first)).unwrap();
    // the first account separates December, which gets the content id the
    // second account delivers its stored December under
    let mut dec = rent("ACC2", "2026-12-01", "");
    dec.external_id = dec.content_id(0);
    let back = vec![
        rent("ACC", "2026-12-01", "camt:RA"),
        rent("ACC2", "2026-11-01", "camt:RB"),
        dec,
    ];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, two(back)).unwrap();
    assert_eq!(s.transactions_imported, 2);
    assert_eq!(ext_ids(&v).len(), 4);
}

/// #2585: identical payments under one reused reference, told apart by their
/// end-to-end reference. A later fetch that leaves the first one out must not
/// give the new payment the id stored for another.
#[test]
fn payment_left_out_by_a_later_fetch_does_not_hide_a_new_one() {
    let (v, conn) = setup();
    let fee = |e2e: &str| RemoteTransaction {
        purpose: "Entgelt".into(),
        external_id: "camt:REF1".into(),
        end_to_end_id: e2e.into(),
        ..tx("2026-12-02", -500, "Bank")
    };
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![fee("B"), fee("C")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 2);
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![fee("C"), fee("D")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 1, "D is new, C is known");
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![fee("B"), fee("C"), fee("D")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 0);
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT end_to_end_id FROM transactions ORDER BY end_to_end_id")
        .unwrap();
    let e2e: Vec<String> = st
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(e2e, ["B", "C", "D"]);
}

/// #2585 review: identical payments under two reused references, one stored
/// without the counterparty IBAN the bank names later. Matching that IBAN must
/// not give it the other payment's id: that one would be stored a second time.
#[test]
fn iban_named_later_does_not_take_the_id_of_another_payment() {
    let (v, conn) = setup();
    let booking = |r: &str, purpose: &str, e2e: &str, iban: &str| RemoteTransaction {
        purpose: purpose.into(),
        external_id: format!("camt:{r}"),
        end_to_end_id: e2e.into(),
        counterparty_iban: iban.into(),
        ..tx("2026-12-02", -500, "Bank")
    };
    let first = |p1_iban: &str| {
        fetch(vec![
            booking("R", "Miete", "X", ""),
            booking("R", "Entgelt", "", p1_iban),
            booking("S", "Miete", "Y", ""),
            booking("S", "Entgelt", "", "DE02120300000000202051"),
        ])
    };
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, first("")).unwrap();
    assert_eq!(s.transactions_imported, 4);
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        first("DE02120300000000202051"),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 0, "both fees are known");
}

#[test]
fn reference_of_a_stored_booking_keeps_the_new_one() {
    let (v, conn) = setup();
    let rent = |date: &str, cents| RemoteTransaction {
        purpose: "Miete".into(),
        external_id: "camt:REF1".into(),
        ..tx(date, cents, "Vermieter")
    };
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![rent("2026-11-01", -90_000)]),
    )
    .unwrap();
    // a later booking under the same reference, first alone, then with the stored one
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![rent("2026-12-01", -90_000)]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 1);
    let both = vec![rent("2026-11-01", -90_000), rent("2026-12-01", -90_000)];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(both)).unwrap();
    assert_eq!(s.transactions_imported, 0);
    let stored = ext_ids(&v);
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0], "camt:REF1");
}

#[test]
fn booking_delivered_again_under_its_reference_stays_one() {
    let (v, conn) = setup();
    let mut older = card_fee("1111");
    // an older version stored the purpose without the SEPA tags
    older.purpose = "MONATLICHES ENTGELT".into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![older])).unwrap();
    // the same booking now in full, and repeated on a second page together with another card
    let fetched = vec![
        card_fee("1111"),
        card_fee("2222"),
        card_fee("1111"),
        card_fee("2222"),
    ];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(fetched)).unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

#[test]
fn repeated_delivery_does_not_shift_the_ids_of_identical_bookings() {
    let (v, conn) = setup();
    let older = |r: &str| RemoteTransaction {
        external_id: format!("camt:{r}"),
        ..card_fee("0000")
    };
    let mut first = vec![older("R1"), older("R2")];
    first[0].booking_date = "2026-11-02".into();
    first[1].booking_date = "2026-10-02".into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(first)).unwrap();
    // two identical fees under both reused references, R1 repeated on a second page
    let fee = |r: &str| RemoteTransaction {
        external_id: format!("camt:{r}"),
        ..card_fee("1111")
    };
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![fee("R1"), fee("R1"), fee("R2")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 2);
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![fee("R1"), fee("R2")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v).len(), 4);
}

/// A row of a MoneyMoney database import (fingerprint set) in the fetched account.
fn moneymoney_row(v: &Vault, t: &RemoteTransaction, note: &str) {
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                                      counterparty, purpose, note, import_fp)
             SELECT id, 'mm-fp-0', ?1, ?1, ?2, ?3, ?4, ?5, 'fp' FROM accounts",
            rusqlite::params![t.booking_date, t.amount_cents, t.counterparty, t.purpose, note],
        )
        .unwrap();
}

/// A camt booking whose MoneyMoney row says `mm_day` and `mm_purpose`.
fn adopted(mm_day: &str, mm_purpose: &str) -> (Arc<Vault>, i64, RemoteTransaction) {
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    let mut bank = tx("2026-11-05", -4_990, "Stadtwerke");
    bank.external_id = "camt:REF0001".into();
    bank.purpose = "Abschlag Strom Vertrag 4711".into();
    let mut mm = bank.clone();
    mm.booking_date = mm_day.into();
    mm.purpose = mm_purpose.into();
    moneymoney_row(&v, &mm, "Notiz");
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![bank.clone()]),
    )
    .unwrap();
    assert_eq!(live(&v), [("camt:REF0001".into(), "Notiz".into())]);
    (v, conn, bank)
}

#[test]
fn adopted_moneymoney_row_of_another_day_stays_one() {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(live(&v), [("camt:REF0001".into(), "Notiz".into())]);
}

#[test]
fn adopted_moneymoney_row_with_another_purpose_stays_one() {
    let (v, conn, bank) = adopted("2026-11-05", "Abschlag Strom Vertr. 4711 November");
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(live(&v), [("camt:REF0001".into(), "Notiz".into())]);
}

/// The copy an earlier fetch stored under the content id beside the adopted row.
fn stored_copy(v: &Vault, bank: &RemoteTransaction, note: &str) -> String {
    let id = ContentIds::default().next(bank);
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                                      counterparty, purpose, note)
             SELECT id, ?1, ?2, ?2, ?3, ?4, ?5, ?6 FROM accounts",
            rusqlite::params![
                id,
                bank.booking_date,
                bank.amount_cents,
                bank.counterparty,
                bank.purpose,
                note
            ],
        )
        .unwrap();
    id
}

#[test]
fn copy_of_an_adopted_moneymoney_row_goes_with_the_next_fetch() {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "");
    assert_eq!(live(&v).len(), 2);
    for _ in 0..2 {
        store_fetch(
            &v,
            ConnectorKind::Comdirect,
            conn,
            fetch(vec![bank.clone()]),
        )
        .unwrap();
        assert_eq!(live(&v), [("camt:REF0001".into(), "Notiz".into())]);
    }
    // removed, not forgotten: the copy stays as a deleted row under its id
    assert!(ext_ids(&v).contains(&copy));
}

#[test]
fn edited_copy_of_an_adopted_moneymoney_row_stays() {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "selbst notiert");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    assert_eq!(
        live(&v),
        [
            ("camt:REF0001".into(), "Notiz".into()),
            (copy, "selbst notiert".into()),
        ]
    );
}

#[test]
fn reference_of_an_older_moneymoney_row_still_keeps_the_new_booking() {
    let (v, conn, _) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    // the bank gives the reference to a booking a month later (#2343)
    let mut later = tx("2026-12-05", -4_990, "Stadtwerke");
    later.external_id = "camt:REF0001".into();
    later.purpose = "Abschlag Strom Vertrag 4711".into();
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![later])).unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(live(&v).len(), 2);
}

#[test]
fn copy_stays_when_the_adopted_moneymoney_row_was_deleted() {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "");
    // the user removed the MoneyMoney row and kept the copy
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET deleted_ms = 1 WHERE external_id = 'camt:REF0001'",
            [],
        )
        .unwrap();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    assert_eq!(live(&v), [(copy, String::new())]);
}

/// The adopted row of [`adopted`] with the end-to-end reference an older import
/// stored: the first word of the bank's (#3571); `bank` names the whole one.
fn adopted_with_cut_e2e() -> (Arc<Vault>, i64, RemoteTransaction) {
    let (v, conn, mut bank) = adopted("2026-11-05", "Abschlag Strom Vertr. 4711 November");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = '123/456/78901'
              WHERE external_id = 'camt:REF0001'",
            [],
        )
        .unwrap();
    bank.end_to_end_id = "123/456/78901 EINKG2025".into();
    (v, conn, bank)
}

#[test]
fn adopted_moneymoney_row_with_a_cut_end_to_end_reference_stays_one() {
    let (v, conn, bank) = adopted_with_cut_e2e();
    for _ in 0..2 {
        let s = store_fetch(
            &v,
            ConnectorKind::Comdirect,
            conn,
            fetch(vec![bank.clone()]),
        )
        .unwrap();
        assert_eq!(s.transactions_imported, 0);
        assert_eq!(live(&v), [("camt:REF0001".into(), "Notiz".into())]);
    }
}

#[test]
fn copy_beside_a_cut_end_to_end_reference_goes_with_the_next_fetch() {
    let (v, conn, bank) = adopted_with_cut_e2e();
    let copy = stored_copy(&v, &bank, "");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = ?1 WHERE external_id = ?2",
            rusqlite::params![bank.end_to_end_id, copy],
        )
        .unwrap();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    assert_eq!(live(&v), [("camt:REF0001".into(), "Notiz".into())]);
}

/// The adopted row has the bank's day and text (the import only appends the references)
/// and the end-to-end reference `stored`; a copy stands beside it. The bank names the mandate
/// and `creditor`. The live rows after the next fetch, and the copy's id.
fn copy_beside_the_same_text(stored: &str, creditor: &str) -> (Vec<(String, String)>, String) {
    let whole = "123/456/78901 EINKG2025";
    let (v, conn, mut bank) = adopted(
        "2026-11-05",
        &format!("Abschlag Strom Vertrag 4711 EREF: {whole} MREF: M-1 CRED: DE98ZZZ09999999999"),
    );
    bank.end_to_end_id = whole.into();
    bank.mandate_id = "M-1".into();
    bank.creditor_id = creditor.into();
    let copy = stored_copy(&v, &bank, "");
    for (e2e, id) in [(stored, "camt:REF0001"), (whole, copy.as_str())] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET end_to_end_id = ?1 WHERE external_id = ?2",
                [e2e, id],
            )
            .unwrap();
    }
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET mandate_id = 'M-1', creditor_id = ?1 WHERE external_id = ?2",
            [creditor, copy.as_str()],
        )
        .unwrap();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    (live(&v), copy)
}

/// #4071: the repair also reaches a copy when day and text do not differ.
#[test]
fn copy_with_the_same_text_beside_a_cut_end_to_end_reference_goes() {
    // not every bank names the creditor id
    for creditor in ["DE98ZZZ09999999999", ""] {
        let (rows, _) = copy_beside_the_same_text("123/456/78901", creditor);
        assert_eq!(rows, [("camt:REF0001".into(), "Notiz".into())]);
    }
}

/// With the whole reference on the adopted row no fetch stored a copy of it: the second
/// row is a payment of its own.
#[test]
fn equal_payment_beside_a_whole_end_to_end_reference_stays() {
    let (rows, second) = copy_beside_the_same_text("123/456/78901 EINKG2025", "");
    assert_eq!(
        rows,
        [
            ("camt:REF0001".into(), "Notiz".into()),
            (second, String::new()),
        ]
    );
}

/// The adopted booking comes under its reference again but now names the ultimate party
/// (#1721); a payment without a reference shows the stored payee. The ordinary name counts
/// as well, so the adopted row (note, category) stays with its booking.
#[test]
fn cut_end_to_end_reference_stays_with_the_booking_naming_the_payee_as_original() {
    let (v, conn, mut bank) = adopted(
        "2026-11-05",
        "Abschlag Strom Vertrag 4711 EREF: 123/456/78901 EINKG2025",
    );
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = '123/456/78901'
              WHERE external_id = 'camt:REF0001'",
            [],
        )
        .unwrap();
    let mut other = bank.clone();
    other.end_to_end_id = "123/456/78901 EINKG2026".into();
    other.external_id = ContentIds::default().next(&other);
    bank.end_to_end_id = "123/456/78901 EINKG2025".into();
    bank.original_counterparty = std::mem::replace(&mut bank.counterparty, "Hausverwaltung".into());
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![bank, other.clone()]),
    )
    .unwrap();
    assert_eq!(
        live(&v),
        [
            ("camt:REF0001".into(), "Notiz".into()),
            (other.external_id, String::new()),
        ]
    );
}

/// The adopted row (payee "Stadtwerke", first word `cut` of its reference, whole one `whole`
/// in its purpose) gets its camt reference reused by `others`; the first of them was stored
/// by an earlier fetch under its content id. `(external_id, end_to_end_id)` of the live rows
/// after a fetch of `others`.
fn reused_beside_a_cut_reference(
    cut: &str,
    whole: &str,
    edited_purpose: Option<&str>,
    others: &[RemoteTransaction],
) -> Vec<(String, String)> {
    let (v, conn, _) = adopted(
        "2026-11-05",
        &format!("Abschlag Strom Vertrag 4711 EREF: {whole} MREF: M-1"),
    );
    let stored = stored_copy(&v, &others[0], "");
    for (e2e, id) in [
        (cut, "camt:REF0001"),
        (others[0].end_to_end_id.as_str(), stored.as_str()),
    ] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET end_to_end_id = ?1 WHERE external_id = ?2",
                [e2e, id],
            )
            .unwrap();
    }
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET mandate_id = 'M-1' WHERE external_id = ?1",
            [stored.as_str()],
        )
        .unwrap();
    if let Some(purpose) = edited_purpose {
        v.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET purpose = ?1, text_ms = 1 WHERE external_id = 'camt:REF0001'",
                [purpose],
            )
            .unwrap();
    }
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(others.to_vec())).unwrap();
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT external_id, end_to_end_id FROM transactions WHERE deleted_ms IS NULL ORDER BY id",
        )
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn reusing(who: &str, purpose: &str, e2e: &str) -> RemoteTransaction {
    let mut t = tx("2026-11-05", -4_990, who);
    t.external_id = "camt:REF0001".into();
    t.purpose = purpose.into();
    t.end_to_end_id = e2e.into();
    t.mandate_id = "M-1".into();
    t
}

/// The stored payment `t` is still there under its content id, and so is the adopted row.
fn keeps(rows: &[(String, String)], t: &RemoteTransaction) -> bool {
    let id = ContentIds::default().next(t);
    [id.as_str(), "camt:REF0001"]
        .iter()
        .all(|id| rows.iter().any(|(stored, _)| stored == id))
}

/// Also when it names the whole reference of the adopted row, and with or without the
/// adopted booking in the fetch.
#[test]
fn payment_to_another_payee_under_a_cut_reference_stays() {
    let text = "Abschlag Strom Vertrag 4711";
    let mut own = reusing("Stadtwerke", text, "123/456/78901 EINKG2025");
    own.external_id = ContentIds::default().next(&own);
    for theirs in ["123/456/78901 EINKG2026", "123/456/78901 EINKG2025"] {
        let other = reusing("Wasserwerk", text, theirs);
        for others in [vec![other.clone()], vec![other.clone(), own.clone()]] {
            let rows = reused_beside_a_cut_reference(
                "123/456/78901",
                "123/456/78901 EINKG2025",
                None,
                &others,
            );
            assert!(keeps(&rows, &other), "{theirs}: {rows:?}");
        }
    }
}

/// Also when the longer reference only continues the one the row names.
#[test]
fn payment_with_the_same_generic_first_word_stays() {
    for (whole, theirs) in [
        ("RE 1001", "RE 1002"),
        ("RE 1001", "RE 100"),
        ("RE 100", "RE 1001"),
        ("RE 1001 XEREF: RE 1002", "RE 1002"),
        // the reference may itself look like the references the import appends
        ("RE 1001 EREF: RE 1002", "RE 1002"),
        ("RE 1001 MREF: EXTRA", "RE 1001"),
        ("RE 1001 CRED: EXTRA", "RE 1001"),
    ] {
        let other = reusing("Stadtwerke", "Abschlag Strom Vertrag 4711", theirs);
        let rows = reused_beside_a_cut_reference("RE", whole, None, std::slice::from_ref(&other));
        assert!(keeps(&rows, &other), "{whole} / {theirs}: {rows:?}");
    }
}

#[test]
fn payment_delivered_first_under_a_reference_that_came_twice_stays() {
    let text = "Abschlag Strom Vertrag 4711";
    let other = reusing("Wasserwerk", text, "123/456/78901 EINKG2026");
    let own = reusing("Stadtwerke", text, "123/456/78901 EINKG2025");
    let rows = reused_beside_a_cut_reference(
        "123/456/78901",
        "123/456/78901 EINKG2025",
        None,
        &[other.clone(), own],
    );
    assert!(keeps(&rows, &other), "{rows:?}");
}

#[test]
fn payment_beside_an_edited_row_with_a_cut_reference_stays() {
    let other = reusing("Stadtwerke", "Wartung Heizung", "RE 1002");
    let rows = reused_beside_a_cut_reference(
        "RE",
        "RE 1001",
        Some("Strom November"),
        std::slice::from_ref(&other),
    );
    assert!(keeps(&rows, &other), "{rows:?}");
}

/// The bank renamed the payee (same IBAN); a payment without a reference shows the old name.
/// The adopted row with its note stays with its booking.
#[test]
fn cut_reference_stays_with_a_renamed_payee_of_the_same_iban() {
    let (v, conn, mut bank) = adopted(
        "2026-11-05",
        "Abschlag Strom Vertrag 4711 EREF: RE 1001 MREF: M-1",
    );
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = 'RE', counterparty_iban = 'DE02120300000000202051'
              WHERE external_id = 'camt:REF0001'",
            [],
        )
        .unwrap();
    let mut other = bank.clone();
    other.external_id = ContentIds::default().next(&other);
    bank.counterparty = "Stadtwerke Energie GmbH".into();
    bank.counterparty_iban = "DE02120300000000202051".into();
    bank.end_to_end_id = "RE 1001".into();
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![bank, other.clone()]),
    )
    .unwrap();
    assert_eq!(
        live(&v),
        [
            ("camt:REF0001".into(), "Notiz".into()),
            (other.external_id, String::new()),
        ]
    );
}

/// Of two bookings without a reference the one displaying the stored payee gets the row back,
/// not one that names it only as the ordinary payee.
#[test]
fn reference_goes_back_to_the_booking_displaying_the_payee() {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let mut later = bank.clone();
    later.booking_date = "2026-12-05".into();
    later.value_date = "2026-12-05".into();
    let mut own = bank.clone();
    own.external_id = ContentIds::default().next(&own);
    let mut other = bank;
    other.original_counterparty =
        std::mem::replace(&mut other.counterparty, "Hausverwaltung".into());
    other.external_id = ContentIds::default().next(&other);
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![later, other.clone(), own]),
    )
    .unwrap();
    let rows = live(&v);
    assert!(
        rows.contains(&("camt:REF0001".into(), "Notiz".into())),
        "{rows:?}"
    );
    assert!(
        rows.contains(&(other.external_id, String::new())),
        "{rows:?}"
    );
}

#[test]
fn another_first_word_of_the_end_to_end_reference_is_another_payment() {
    let (v, conn, mut bank) = adopted_with_cut_e2e();
    bank.end_to_end_id = "123/456/78902 EINKG2025".into();
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(live(&v).len(), 2);
}

#[test]
fn reference_moving_to_another_card_keeps_both_fees() {
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    let mut mm = card_fee("1111");
    mm.booking_date = "2026-12-01".into(); // MoneyMoney a day earlier
    moneymoney_row(&v, &mm, "Notiz");
    store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![card_fee("1111")]),
    )
    .unwrap();
    assert_eq!(live(&v), [("camt:REF1".into(), "Notiz".into())]);
    // the next document gives the reference to card 2222; card 1111 comes under its content id
    let mut again = card_fee("1111");
    again.external_id = again.content_id(0);
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![card_fee("2222"), again]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 1);
    let db = v.db().unwrap();
    let rows: Vec<(String, String, String)> = db
        .prepare(
            "SELECT external_id, purpose, note FROM transactions
              WHERE deleted_ms IS NULL ORDER BY id",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(
        (rows[0].0.as_str(), rows[0].2.as_str()),
        ("camt:REF1", "Notiz")
    );
    assert!(rows[1].1.contains("2222"), "{rows:?}");
}

#[test]
fn reused_reference_with_another_end_to_end_id_keeps_the_new_booking() {
    let (v, conn, _) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = 'E2E-A' WHERE external_id = 'camt:REF0001'",
            [],
        )
        .unwrap();
    // same amount, a day later, under the same reference: another payment
    let mut other = tx("2026-11-06", -4_990, "Stadtwerke");
    other.external_id = "camt:REF0001".into();
    other.purpose = "Abschlag Gas Vertrag 4712".into();
    other.end_to_end_id = "E2E-B".into();
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![other])).unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(live(&v).len(), 2);
}

/// After `adopted` and a copy beside it, `edit` (SQL on the copy `?1`) runs, then the
/// booking is fetched again; returns the live rows.
fn copy_after(edit: &str, bank_e2e: &str) -> (Vec<(String, String)>, String) {
    let (v, conn, mut bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "");
    if !edit.is_empty() {
        let db = v.db().unwrap();
        db.execute(edit, [copy.as_str()]).unwrap();
    }
    bank.end_to_end_id = bank_e2e.into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    (live(&v), copy)
}

#[test]
fn copy_with_other_bank_references_is_another_booking() {
    let (rows, copy) = copy_after(
        "UPDATE transactions SET end_to_end_id = 'E2E-B' WHERE external_id = ?1",
        "E2E-A",
    );
    assert!(rows.iter().any(|(id, _)| id == &copy), "{rows:?}");
}

#[test]
fn copy_in_an_archived_account_stays() {
    let (rows, copy) = copy_after(
        "UPDATE accounts SET archived_unix = 1
          WHERE id = (SELECT account_id FROM transactions WHERE external_id = ?1)",
        "",
    );
    assert!(rows.iter().any(|(id, _)| id == &copy), "{rows:?}");
}

/// The tag names of the live booking `external_id`.
fn tags_of(v: &Vault, external_id: &str) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT g.name FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
               JOIN transactions t ON t.id = x.transaction_id
              WHERE t.external_id = ?1 AND t.deleted_ms IS NULL ORDER BY g.name",
        )
        .unwrap();
    st.query_map([external_id], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// A copy beside the adopted row carrying tag `name`, set by hand (`by_rule` false) or
/// stamped as a tag rule does; fetched again, returns the live rows.
fn tagged_copy(name: &str, by_rule: bool) -> (Arc<Vault>, Vec<(String, String)>) {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "");
    let copy_id: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM transactions WHERE external_id = ?1",
            [copy.as_str()],
            |r| r.get(0),
        )
        .unwrap();
    let tag = v.create_tag(name.into(), "#336699".into()).unwrap();
    if by_rule {
        // what `tag_by_rules` writes: the tag, and the stamp on the booking
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO transaction_tags(transaction_id, tag_id) VALUES (?1, ?2)",
            [copy_id, tag.id],
        )
        .unwrap();
        db.execute(
            "UPDATE transactions SET tags_ms = 1 WHERE id = ?1",
            [copy_id],
        )
        .unwrap();
    } else {
        v.set_booking_tags(copy_id, vec![tag.id]).unwrap();
    }
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    let rows = live(&v);
    (v, rows)
}

#[test]
fn copy_hands_its_own_tags_to_the_moneymoney_row() {
    let (v, rows) = tagged_copy("Urlaub", false);
    assert_eq!(rows, [("camt:REF0001".into(), "Notiz".into())]);
    assert_eq!(tags_of(&v, "camt:REF0001"), ["Urlaub"]);
}

#[test]
fn copy_with_rule_tags_is_repaired_and_keeps_them() {
    let (v, rows) = tagged_copy("Strom", true);
    assert_eq!(rows, [("camt:REF0001".into(), "Notiz".into())]);
    assert_eq!(tags_of(&v, "camt:REF0001"), ["Strom"]);
}

#[test]
fn copy_with_a_manual_loan_assignment_stays() {
    let (rows, copy) = copy_after(
        "INSERT INTO loan_links(transaction_id, loan_account_id, source)
         SELECT id, account_id, 'manual' FROM transactions WHERE external_id = ?1",
        "",
    );
    assert!(rows.iter().any(|(id, _)| id == &copy), "{rows:?}");
}

#[test]
fn copy_stays_while_the_fetch_has_an_identical_booking() {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "");
    let row_id = |v: &Vault| -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT id FROM transactions WHERE external_id = ?1",
                [copy.as_str()],
                |r| r.get(0),
            )
            .unwrap()
    };
    let id = row_id(&v);
    // a second, identical payment under its own reference: the content ids count both,
    // so the copy is not taken for the adopted booking's (it becomes the second one)
    let mut twin = bank.clone();
    twin.external_id = "camt:REF0002".into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank, twin])).unwrap();
    let live_ids: Vec<i64> = v
        .db()
        .unwrap()
        .prepare("SELECT id FROM transactions WHERE deleted_ms IS NULL")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(live_ids.contains(&id), "{:?}", live(&v));
    assert_eq!(live(&v).len(), 2);
}

/// The adopted row names end-to-end reference `stored`; the bank then delivers a booking
/// under the same reference, with `day`, `purpose` and end-to-end reference `fetched`.
fn delivered_with_e2e(
    mm_day: &str,
    day: &str,
    purpose: &str,
    stored: &str,
    fetched: &str,
) -> (SyncSummary, usize) {
    let (v, conn, _) = adopted(mm_day, "Abschlag Strom Vertrag 4711");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = ?1 WHERE external_id = 'camt:REF0001'",
            [stored],
        )
        .unwrap();
    let mut other = tx(day, -4_990, "Stadtwerke");
    other.external_id = "camt:REF0001".into();
    other.purpose = purpose.into();
    other.end_to_end_id = fetched.into();
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![other])).unwrap();
    (s, live(&v).len())
}

#[test]
fn reused_reference_with_the_same_content_and_another_end_to_end_id_keeps_both() {
    // MoneyMoney row and delivery agree in day, amount and purpose
    let (s, rows) = delivered_with_e2e(
        "2026-11-05",
        "2026-11-05",
        "Abschlag Strom Vertrag 4711",
        "E2E-A",
        "E2E-B",
    );
    assert_eq!((s.transactions_imported, rows), (1, 2));
}

#[test]
fn reused_reference_twice_beside_a_moneymoney_row_keeps_all_three() {
    // The bank gives REF0001 to two new payments of the same content; the parser gives
    // the second its content id. All three name other end-to-end references.
    let (v, conn, _) = adopted("2026-11-05", "Abschlag Strom Vertrag 4711");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = 'E2E-A' WHERE external_id = 'camt:REF0001'",
            [],
        )
        .unwrap();
    let mut first = tx("2026-11-05", -4_990, "Stadtwerke");
    first.purpose = "Abschlag Strom Vertrag 4711".into();
    first.external_id = "camt:REF0001".into();
    first.end_to_end_id = "E2E-B".into();
    let mut second = first.clone();
    second.end_to_end_id = "E2E-C".into();
    let mut ids = ContentIds::default();
    ids.next(&first);
    second.external_id = ids.next(&second);
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![first, second]),
    )
    .unwrap();
    assert_eq!((s.transactions_imported, live(&v).len()), (2, 3));
    let e2e: Vec<String> = {
        let db = v.db().unwrap();
        let mut st = db
            .prepare("SELECT end_to_end_id FROM transactions WHERE deleted_ms IS NULL ORDER BY end_to_end_id")
            .unwrap();
        st.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(e2e, ["E2E-A", "E2E-B", "E2E-C"]);
}

#[test]
fn reference_goes_back_past_a_twin_with_another_end_to_end_id() {
    // MoneyMoney row A (E2E-A) holds REF0001. The bank gives REF0001 to B (another payee,
    // E2E-B); C looks like A to the day and payee but names E2E-C; A's own booking comes a
    // day later under its content id with E2E-A. The reference goes back to that one.
    let (v, conn, _) = adopted("2026-11-05", "Abschlag Strom Vertrag 4711");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = 'E2E-A' WHERE external_id = 'camt:REF0001'",
            [],
        )
        .unwrap();
    let booking = |day: &str, payee: &str, e2e: &str| {
        let mut t = tx(day, -4_990, payee);
        t.purpose = "Abschlag Strom Vertrag 4711".into();
        t.end_to_end_id = e2e.into();
        t
    };
    let mut b = booking("2026-11-05", "Netzbetreiber", "E2E-B");
    b.external_id = "camt:REF0001".into();
    let mut ids = ContentIds::default();
    let mut c = booking("2026-11-05", "Stadtwerke", "E2E-C");
    c.external_id = ids.next(&c);
    let mut a = booking("2026-11-06", "Stadtwerke", "E2E-A");
    a.external_id = ids.next(&a);
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![b, c, a])).unwrap();
    assert_eq!(s.transactions_imported, 2);
    let rows: Vec<(String, String, String)> = {
        let db = v.db().unwrap();
        let mut st = db
            .prepare(
                "SELECT end_to_end_id, note, external_id LIKE 'camt:%' FROM transactions
                  WHERE deleted_ms IS NULL ORDER BY end_to_end_id",
            )
            .unwrap();
        st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, bool>(2)?.to_string()))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    };
    assert_eq!(
        rows,
        [
            ("E2E-A".into(), "Notiz".into(), "true".into()),
            ("E2E-B".into(), "".into(), "false".into()),
            ("E2E-C".into(), "".into(), "false".into()),
        ]
    );
}

/// End-to-end references of the live bookings, sorted.
fn live_e2e(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT end_to_end_id FROM transactions WHERE deleted_ms IS NULL ORDER BY end_to_end_id",
        )
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Two camt documents of one fetch each give REF0001 to a payment of the same content,
/// with end-to-end reference `E2E-B` and `E2E-C`; the first document comes again on
/// another page. Returns the bookings imported.
fn reference_in_two_documents(v: &Vault, conn: i64) -> u32 {
    let booking = |e2e: &str| {
        let mut t = tx("2026-11-05", -4_990, "Stadtwerke");
        t.purpose = "Abschlag Strom Vertrag 4711".into();
        t.external_id = "camt:REF0001".into();
        t.end_to_end_id = e2e.into();
        t
    };
    let (b, c) = (booking("E2E-B"), booking("E2E-C"));
    store_fetch(
        v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![b.clone(), c, b]),
    )
    .unwrap()
    .transactions_imported
}

#[test]
fn reference_in_two_documents_beside_a_moneymoney_row_keeps_both_payments() {
    let (v, conn, _) = adopted("2026-11-05", "Abschlag Strom Vertrag 4711");
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET end_to_end_id = 'E2E-A' WHERE external_id = 'camt:REF0001'",
            [],
        )
        .unwrap();
    assert_eq!(reference_in_two_documents(&v, conn), 2);
    assert_eq!(live_e2e(&v), ["E2E-A", "E2E-B", "E2E-C"]);
}

#[test]
fn new_reference_in_two_documents_keeps_both_payments() {
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    assert_eq!(reference_in_two_documents(&v, conn), 2);
    assert_eq!(live_e2e(&v), ["E2E-B", "E2E-C"]);
    // the next fetch finds both stored
    assert_eq!(reference_in_two_documents(&v, conn), 0);
    assert_eq!(live_e2e(&v), ["E2E-B", "E2E-C"]);
}

/// The copy is the original of a refund; `split` splits the MoneyMoney row into parts of
/// other amounts. Returns whether the copy is still live and the external id of the
/// booking the live pairing names as original.
fn copy_with_refund_pairing(split: bool) -> (bool, String) {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "");
    let id_of = |ext: &str| -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT id FROM transactions WHERE external_id = ?1",
                [ext],
                |r| r.get(0),
            )
            .unwrap()
    };
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                                      counterparty, purpose)
             SELECT id, 'refund-1', '2026-11-10', '2026-11-10', 4990, 'Stadtwerke', 'Erstattung'
               FROM accounts",
            [],
        )
        .unwrap();
    v.link_refund(
        id_of("refund-1"),
        String::new(),
        id_of(&copy),
        String::new(),
    )
    .unwrap();
    if split {
        let keep = id_of("camt:REF0001");
        let db = v.db().unwrap();
        for (cents, uuid, position) in [(-3_000, "part-1", 0), (-1_990, "part-2", 1)] {
            db.execute(
                "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position)
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![keep, cents, uuid, position],
            )
            .unwrap();
        }
    }
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    let original: String = v
        .db()
        .unwrap()
        .query_row(
            "SELECT t.external_id FROM refund_links l JOIN transactions t ON t.id = l.original_id
              WHERE l.deleted_ms IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    (live(&v).iter().any(|(id, _)| id == &copy), original)
}

#[test]
fn copy_hands_its_refund_pairing_to_the_moneymoney_row() {
    assert_eq!(
        copy_with_refund_pairing(false),
        (false, "camt:REF0001".into())
    );
}

#[test]
fn copy_stays_when_its_refund_pairing_fits_no_part_of_the_split_moneymoney_row() {
    let (copy_live, original) = copy_with_refund_pairing(true);
    assert!(copy_live);
    assert!(original.starts_with(CONTENT_ID_PREFIX), "{original}");
}

#[test]
fn reference_without_end_to_end_id_first_still_keeps_two_named_payments_apart() {
    // three documents give REF0001 to the same content: without end-to-end reference,
    // then with E2E-A, then with E2E-B. The first is a repeat of one of them; A and B
    // are two payments.
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    let booking = |e2e: &str| {
        let mut t = tx("2026-11-05", -4_990, "Stadtwerke");
        t.purpose = "Abschlag Strom Vertrag 4711".into();
        t.external_id = "camt:REF0001".into();
        t.end_to_end_id = e2e.into();
        t
    };
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![booking(""), booking("E2E-A"), booking("E2E-B")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 2);
    let e2e = live_e2e(&v);
    assert_eq!(e2e.len(), 2, "{e2e:?}");
    assert!(e2e.contains(&"E2E-B".to_string()), "{e2e:?}");
}

#[test]
fn copy_with_a_corrected_counterparty_stays() {
    let (rows, copy) = copy_after(
        "UPDATE transactions SET counterparty = 'Stadtwerke Musterstadt', text_ms = 1
          WHERE external_id = ?1",
        "",
    );
    assert!(rows.iter().any(|(id, _)| id == &copy), "{rows:?}");
}

#[test]
fn copy_stays_when_its_refund_pairing_is_with_the_moneymoney_row_itself() {
    // the MoneyMoney row is split into -49.90, +30.00 and -30.00; its +30.00 part refunds
    // the copy. Folding would put both ends on the MoneyMoney row.
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "");
    let id_of = |ext: &str| -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT id FROM transactions WHERE external_id = ?1",
                [ext],
                |r| r.get(0),
            )
            .unwrap()
    };
    let keep = id_of("camt:REF0001");
    {
        let db = v.db().unwrap();
        for (cents, uuid, position) in [
            (-4_990, "part-1", 0),
            (3_000, "part-2", 1),
            (-3_000, "part-3", 2),
        ] {
            db.execute(
                "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position)
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![keep, cents, uuid, position],
            )
            .unwrap();
        }
    }
    v.link_refund(keep, "part-2".into(), id_of(&copy), String::new())
        .unwrap();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    assert!(live(&v).iter().any(|(id, _)| id == &copy));
    let links = v.refund_links(keep).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].original_id, id_of(&copy));
    assert!(!links[0].inactive);
}

#[test]
fn end_to_end_ids_differing_in_case_are_different_payments() {
    let (s, rows) = delivered_with_e2e(
        "2026-11-04",
        "2026-11-05",
        "Abschlag Strom Vertrag 4711",
        "E2E-A",
        "e2e-a",
    );
    assert_eq!((s.transactions_imported, rows), (1, 2));
}

/// The copy carries a rule-made link to a loan; `keep_link` links the MoneyMoney row
/// to the same loan with that source. Returns whether the copy is still live after the
/// next fetch.
fn copy_with_rule_loan_link(keep_link: Option<&str>) -> bool {
    let (v, conn, bank) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    let copy = stored_copy(&v, &bank, "");
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO loan_links(transaction_id, loan_account_id, source)
             SELECT id, account_id, 'rule' FROM transactions WHERE external_id = ?1",
            [copy.as_str()],
        )
        .unwrap();
        if let Some(source) = keep_link {
            db.execute(
                "INSERT INTO loan_links(transaction_id, loan_account_id, source)
                 SELECT id, account_id, ?1 FROM transactions
                  WHERE external_id = 'camt:REF0001'",
                [source],
            )
            .unwrap();
        }
    }
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    live(&v).iter().any(|(id, _)| id == &copy)
}

#[test]
fn copy_keeps_a_rule_loan_link_the_moneymoney_row_lacks() {
    assert!(copy_with_rule_loan_link(None));
}

#[test]
fn copy_goes_when_the_moneymoney_row_has_the_same_loan() {
    assert!(!copy_with_rule_loan_link(Some("rule")));
}

#[test]
fn copy_stays_when_the_moneymoney_row_is_excluded_from_the_loan() {
    assert!(copy_with_rule_loan_link(Some("excluded")));
}

/// The text editor of the booking details on the only stored booking: another purpose, the
/// payee kept.
fn edit_purpose(v: &Vault, purpose: &str) {
    let (id, payee): (i64, String) = v
        .db()
        .unwrap()
        .query_row("SELECT id, counterparty FROM transactions", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    v.update_transaction_text(id, payee, purpose.into())
        .unwrap();
}

/// A purpose the user edited is not the bank's text (#2429): the booking the bank delivers again
/// under its reference stays one, and a later booking under the reference is still stored.
#[test]
fn edited_purpose_does_not_store_the_booking_again() {
    let (v, conn) = setup();
    let rent = |date: &str| RemoteTransaction {
        purpose: "Miete".into(),
        external_id: "camt:REF1".into(),
        ..tx(date, -90_000, "Vermieter")
    };
    let nov = || fetch(vec![rent("2026-11-01")]);
    store_fetch(&v, ConnectorKind::Comdirect, conn, nov()).unwrap();
    edit_purpose(&v, "Wohnung November");
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, nov()).unwrap();
    assert_eq!(s.transactions_imported, 0);
    let purpose: String = v
        .db()
        .unwrap()
        .query_row("SELECT purpose FROM transactions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(purpose, "Wohnung November");
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![rent("2026-12-01")]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

/// #2429 when a fetch reaching further back gives the reference to an older booking: the edited
/// booking, now delivered under its content id, still gets its reference back.
#[test]
fn edited_booking_gets_its_reference_back() {
    let (v, conn) = setup();
    let rent = |date: &str| RemoteTransaction {
        purpose: "Miete".into(),
        ..tx(date, -90_000, "Vermieter")
    };
    let mut dec = rent("2026-12-01");
    dec.external_id = "camt:REF1".into();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![dec])).unwrap();
    edit_purpose(&v, "Wohnung Dezember");
    let mut nov = rent("2026-11-01");
    nov.external_id = "camt:REF1".into();
    let mut dec = rent("2026-12-01");
    dec.external_id = dec.content_id(0);
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![nov, dec])).unwrap();
    // only November is new
    assert_eq!(s.transactions_imported, 1);
    assert_eq!(ext_ids(&v).len(), 2);
}

/// #2429: once the user edited the stored booking, its purpose no longer tells another payment
/// under the reference apart, another end-to-end reference still does. The later fetch holds
/// only the second payment.
#[test]
fn edited_booking_does_not_swallow_a_payment_with_another_end_to_end_id() {
    let (v, conn) = setup();
    let pay = |purpose: &str, e2e: &str| RemoteTransaction {
        purpose: purpose.into(),
        external_id: "camt:REF1".into(),
        end_to_end_id: e2e.into(),
        ..tx("2026-12-01", -90_000, "Vermieter")
    };
    let rent = || pay("Miete", "E2E-A");
    let costs = || pay("Nebenkosten", "E2E-B");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![rent()])).unwrap();
    edit_purpose(&v, "Wohnung Dezember");
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![costs()])).unwrap();
    assert_eq!(s.transactions_imported, 1);
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![rent(), costs()]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v).len(), 2);
}

/// #2429 with an adopted MoneyMoney row: its edited purpose no longer rules out another payee's
/// booking of its day, so the reference goes back to the booking that fits the row best (its
/// payee, a day later), not to the first booking of the day.
#[test]
fn edited_moneymoney_row_gets_its_reference_back_from_its_payee() {
    let (v, conn, _) = adopted("2026-11-04", "Abschlag Strom Vertrag 4711");
    edit_purpose(&v, "Haushalt Energie");
    let booking = |day: &str, payee: &str| RemoteTransaction {
        purpose: "Abschlag Strom Vertrag 4711".into(),
        ..tx(day, -4_990, payee)
    };
    // reaching back: October takes the reference, another payee's booking of the MoneyMoney
    // row's day comes first
    let mut october = booking("2026-10-05", "Stadtwerke");
    october.external_id = "camt:REF0001".into();
    let mut ids = ContentIds::default();
    let mut other = booking("2026-11-04", "Netzbetreiber");
    other.external_id = ids.next(&other);
    let mut own = booking("2026-11-05", "Stadtwerke");
    own.external_id = ids.next(&own);
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![october, other, own]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 2);
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT counterparty, count(*) FROM transactions
              WHERE deleted_ms IS NULL GROUP BY counterparty ORDER BY counterparty",
        )
        .unwrap();
    let payees: Vec<(String, i64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        payees,
        [("Netzbetreiber".into(), 1), ("Stadtwerke".into(), 2)]
    );
}

fn salary(who: &str) -> RemoteTransaction {
    RemoteTransaction {
        purpose: "Gehalt 11/2026".into(),
        ..tx("2026-11-05", 250_000, who)
    }
}

fn store_mt940(v: &Vault, conn: i64, rows: &[RemoteTransaction]) {
    let mut ids = ContentIds::default();
    let rows = rows
        .iter()
        .cloned()
        .map(|mut t| {
            t.external_id = ids.next(&t);
            t
        })
        .collect();
    store_fetch(v, ConnectorKind::Comdirect, conn, fetch(rows)).unwrap();
}

fn edit_text(v: &Vault, payee: &str, purpose: &str) {
    let id: i64 = v
        .db()
        .unwrap()
        .query_row("SELECT id FROM transactions ORDER BY id LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    v.update_transaction_text(id, payee.into(), purpose.into())
        .unwrap();
}

fn camt(refs: &[&str]) -> FetchResult {
    fetch(
        refs.iter()
            .map(|r| RemoteTransaction {
                external_id: format!("camt:{r}"),
                ..salary("Arbeitgeber")
            })
            .collect(),
    )
}

/// #2622: A switch MT940 → camt pairs a row whose purpose the user edited.
#[test]
fn switching_to_camt_pairs_row_with_edited_purpose() {
    let (v, conn) = setup();
    store_mt940(&v, conn, &[salary("Arbeitgeber")]);
    edit_text(&v, "Arbeitgeber", "Lohn November");
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, camt(&["REF1"])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v), ["camt:REF1"]);
}

/// #2622: Same for an edited counterparty (purpose unchanged).
#[test]
fn switching_to_camt_pairs_row_with_edited_counterparty() {
    let (v, conn) = setup();
    store_mt940(&v, conn, &[salary("Arbeitgeber")]);
    edit_text(&v, "Mein Job", "Gehalt 11/2026");
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, camt(&["REF1"])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(ext_ids(&v), ["camt:REF1"]);
}

/// #2622: Two equal bookings on one day, one edited: both pair one to one.
#[test]
fn switching_to_camt_pairs_two_equal_rows_one_edited() {
    let (v, conn) = setup();
    store_mt940(&v, conn, &[salary("Arbeitgeber"), salary("Arbeitgeber")]);
    edit_text(&v, "Mein Job", "Lohn November");
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, camt(&["REF1", "REF2"])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    let mut ids = ext_ids(&v);
    ids.sort();
    assert_eq!(ids, ["camt:REF1", "camt:REF2"]);
}

/// An entry of an ING camt document on 18 Nov: the bank gives one reference to
/// a whole statement period (#445), so only the first entry keeps it as id.
fn period_entry(value_day: u8, end_to_end_id: &str) -> String {
    format!(
        "<Ntry><Amt Ccy=\"EUR\">7.50</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts><Cd>BOOK</Cd></Sts>\
         <BookgDt><Dt>2026-11-18</Dt></BookgDt><ValDt><Dt>2026-11-{value_day}</Dt></ValDt>\
         <AcctSvcrRef>PERIODE-11</AcctSvcrRef><NtryDtls><TxDtls>\
         <Refs><EndToEndId>{end_to_end_id}</EndToEndId></Refs>\
         <RltdPties><Cdtr><Nm>Muster Verein</Nm></Cdtr></RltdPties>\
         <RmtInf><Ustrd>Beitrag</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>"
    )
}

/// Stores the entries of one camt document, as a fetch does.
fn fetch_period(entries: &[(u8, &str)]) -> Arc<Vault> {
    let (v, conn) = setup();
    let entries: String = entries.iter().map(|(d, r)| period_entry(*d, r)).collect();
    let xml =
        format!("<Document><BkToCstmrAcctRpt><Rpt>{entries}</Rpt></BkToCstmrAcctRpt></Document>");
    let (txs, _) = crate::connectors::fints::camt::parse(&xml, "ACC");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(txs)).unwrap();
    v
}

/// (value date, end-to-end id, note) of the live rows, sorted.
fn live_bookings(v: &Vault) -> Vec<(String, String, String)> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT value_date, end_to_end_id, note FROM transactions
              WHERE deleted_ms IS NULL ORDER BY 1, 2, 3",
        )
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Identical bookings of one camt document are no MT940 copies of each other
/// (#2404): the switch repair (schema step 50, #2114) leaves every one of
/// them, though all but the first carry a content id as MT940 rows do. The
/// parser counts them over all value dates, and per end-to-end id.
#[test]
fn identical_camt_bookings_survive_the_switch_repair() {
    let np = "NOTPROVIDED";
    let cases: [&[(u8, &str)]; 8] = [
        &[(18, np), (18, np), (18, np)],
        &[(18, "E-1"), (18, "E-1")],
        &[(18, "E-A"), (18, "E-B")],
        &[(18, "LOS-A"), (18, "LOS-A"), (18, "LOS-B")],
        &[(18, "LOS-A"), (18, np), (18, np)],
        &[(18, "E-A"), (17, np), (18, np)],
        &[(18, np), (17, np), (18, np)],
        &[(18, np); 65],
    ];
    for entries in cases {
        let v = fetch_period(entries);
        merge_switched_duplicates(&v.db().unwrap()).unwrap();
        let mut expected: Vec<(String, String, String)> = entries
            .iter()
            .map(|(d, r)| {
                let r = if *r == np { "" } else { r };
                (format!("2026-11-{d}"), r.to_string(), String::new())
            })
            .collect();
        expected.sort();
        assert_eq!(live_bookings(&v), expected, "{entries:?}");
    }
}

/// Bookings A and B of one camt document under one reference, and an MT940
/// copy of A an older version stored (#2404). The copy goes; B, whose content
/// id sorts before the copy's, stays with its note.
#[test]
fn mt940_copy_goes_and_a_booking_with_its_own_reference_stays() {
    let v = fetch_period(&[(18, "E-A"), (18, "E-B")]);
    let (copy, _) = crate::connectors::fints::mt940::parse(
        ":20:X\r\n:25:52090000/1\r\n:61:2611181118DR7,50NDDTNONREF\r\n\
         :86:105?00LASTSCHRIFT?20SVWZ+Beitrag?32Muster Verein\r\n:62F:C261118EUR0,00\r\n-\r\n",
        "ACC",
        "EUR",
    );
    let db = v.db().unwrap();
    let b: String = db
        .query_row(
            "SELECT external_id FROM transactions WHERE end_to_end_id = 'E-B'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(b < copy[0].external_id, "B is found first");
    db.execute_batch(&format!(
        "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
             amount_cents, counterparty, purpose)
         SELECT account_id, '{}', booking_date, value_date, amount_cents, counterparty, 'Beitrag'
           FROM transactions WHERE end_to_end_id = 'E-A';
         UPDATE transactions SET note = 'Beleg B' WHERE end_to_end_id = 'E-B';",
        copy[0].external_id
    ))
    .unwrap();
    merge_switched_duplicates(&db).unwrap();
    drop(db);
    let day = "2026-11-18".to_string();
    assert_eq!(
        live_bookings(&v),
        [
            (day.clone(), "E-A".into(), String::new()),
            (day, "E-B".into(), "Beleg B".into())
        ]
    );
}

/// Two real, identical bookings stored via camt (two bank references), then
/// both again via MT940 (#2549): each MT940 booking pairs with one camt row,
/// so neither is lost nor stored twice.
fn two_camt_then_mt940(mt940_count: usize) -> (Arc<Vault>, u32) {
    let (v, conn) = setup();
    let purpose = "EREF+Beleg 7 MREF+M1 SVWZ+Baufinanzierung, Leistungen zum 30.11.2026";
    let camt = ["camt:REF1", "camt:REF2"].map(|id| loan_payment(purpose, "OTHR", id));
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(camt.to_vec())).unwrap();
    let mut ids = ContentIds::default();
    let mt940 = (0..mt940_count)
        .map(|_| {
            let mut t = loan_payment("OTHR Baufinanzierung, Leistungen zum 30.11.2026", "", "");
            t.external_id = ids.next(&t);
            t
        })
        .collect();
    let mut f = fetch(mt940);
    f.mt940_accounts = vec!["ACC".into()];
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, f).unwrap();
    (v, s.transactions_imported)
}

#[test]
fn mt940_after_camt_keeps_two_identical_bookings_two_rows() {
    let (v, imported) = two_camt_then_mt940(2);
    assert_eq!(imported, 0);
    assert_eq!(ext_ids(&v), ["camt:REF1", "camt:REF2"]);
}

#[test]
fn mt940_after_camt_adds_a_third_identical_booking() {
    let (v, imported) = two_camt_then_mt940(3);
    assert_eq!(imported, 1);
    assert_eq!(ext_ids(&v).len(), 3);
}

fn live_rows(v: &Vault) -> Vec<(i64, String)> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT id, note FROM transactions WHERE deleted_ms IS NULL ORDER BY id")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Stores one fetched booking and returns it with its row id.
fn fetched_coffee(v: &Vault, conn: i64) -> (RemoteTransaction, i64) {
    let mut coffee = tx("2026-11-05", -350, "Café");
    coffee.external_id = ContentIds::default().next(&coffee);
    store_fetch(
        v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![coffee.clone()]),
    )
    .unwrap();
    let id = v
        .db()
        .unwrap()
        .query_row("SELECT id FROM transactions", [], |r| r.get(0))
        .unwrap();
    (coffee, id)
}

/// #2502: a bank booking deleted by hand comes back, with what the user had
/// set on it, when the bank delivers it again.
#[test]
fn deleted_bank_booking_comes_back_with_the_next_fetch() {
    let (v, conn) = setup();
    let (coffee, id) = fetched_coffee(&v, conn);
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET note = 'Termin' WHERE id = ?1",
            [id],
        )
        .unwrap();
    assert_eq!(v.delete_bookings(vec![id]).unwrap(), 1);
    assert!(live_rows(&v).is_empty());
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![coffee])).unwrap();
    assert_eq!(live_rows(&v), vec![(id, "Termin".to_string())]);
}

/// #2502: a deleted booking that came from an import (here a MoneyMoney row a
/// fetch had taken over, so it carries the bank's id) stays deleted.
#[test]
fn deleted_imported_booking_is_not_fetched_again() {
    let (v, conn) = setup();
    let (coffee, id) = fetched_coffee(&v, conn);
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET import_fp = 'fp' WHERE id = ?1",
            [id],
        )
        .unwrap();
    assert_eq!(v.delete_bookings(vec![id]).unwrap(), 1);
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![coffee])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert!(live_rows(&v).is_empty());
}

/// #2502: the comeback reaches another device: the iCloud merge lets the
/// fetch that brought the booking back win over the earlier deletion.
#[test]
fn comeback_of_a_deleted_bank_booking_survives_the_merge() {
    let dir = crate::test_support::TempDir::new("girocrab-cid-merge");
    let open = |name: &str| {
        let path = dir.join(name).to_string_lossy().into_owned();
        let v = Vault::open(path.clone(), vec![5u8; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
            .unwrap();
        (v, conn, path)
    };
    let (a, a_conn, a_path) = open("a.db");
    let (b, b_conn, b_path) = open("b.db");
    let (coffee, id) = fetched_coffee(&a, a_conn);
    store_fetch(
        &b,
        ConnectorKind::Comdirect,
        b_conn,
        fetch(vec![coffee.clone()]),
    )
    .unwrap();
    a.delete_bookings(vec![id]).unwrap();
    b.merge_other_vault(a_path.clone(), vec![5u8; 32]).unwrap();
    assert!(live_rows(&b).is_empty());

    store_fetch(&b, ConnectorKind::Comdirect, b_conn, fetch(vec![coffee])).unwrap();
    a.merge_other_vault(b_path, vec![5u8; 32]).unwrap();
    b.merge_other_vault(a_path, vec![5u8; 32]).unwrap();
    assert_eq!(live_rows(&a).len(), 1);
    assert_eq!(live_rows(&b).len(), 1);
}

/// Names of the live rows with this amount, in storage order.
fn names_of(v: &Vault, cents: i64) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT counterparty FROM transactions
              WHERE amount_cents = ?1 AND deleted_ms IS NULL ORDER BY id",
        )
        .unwrap();
    st.query_map([cents], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// #2009: the bank first names a clearing house as the payee and the merchant on a later
/// delivery of the same booking.
fn clearing_then_merchant(id: &str, original: &str) -> (RemoteTransaction, RemoteTransaction) {
    let day = |who: &str| RemoteTransaction {
        external_id: id.into(),
        purpose: "Kartenzahlung".into(),
        ..tx("2026-12-01", -1_299, who)
    };
    let first = day("Landesbank Hessen-Thueringen");
    let mut later = day("SP Wundermix GmbH");
    later.original_counterparty = original.into();
    (first, later)
}

#[test]
fn camt_booking_named_again_by_its_ultimate_party_takes_the_new_name() {
    let (v, conn) = setup();
    let (first, later) = clearing_then_merchant("camt:REF1", "Landesbank Hessen-Thueringen");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![first])).unwrap();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![later])).unwrap();
    assert_eq!(names_of(&v, -1_299), ["SP Wundermix GmbH"]);
}

#[test]
fn camt_booking_whose_payee_name_the_bank_corrected_takes_the_new_name() {
    let (v, conn) = setup();
    let (first, later) = clearing_then_merchant("camt:REF1", "");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![first])).unwrap();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![later])).unwrap();
    assert_eq!(names_of(&v, -1_299), ["SP Wundermix GmbH"]);
}

/// A name the user edited is not the bank's: a corrected bank name does not replace it.
#[test]
fn camt_booking_whose_payee_name_the_user_edited_keeps_it() {
    let (v, conn) = setup();
    let (first, later) = clearing_then_merchant("camt:REF1", "");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![first])).unwrap();
    let id = v
        .db()
        .unwrap()
        .query_row("SELECT id FROM transactions", [], |r| r.get(0))
        .unwrap();
    v.update_transaction_text(id, "Mein Name".into(), "Kartenzahlung".into())
        .unwrap();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![later])).unwrap();
    assert_eq!(names_of(&v, -1_299), ["Mein Name"]);
}

/// Stripe without the right to read payments stores its own name as the payer; once the key
/// may read them, the payer's name replaces it, unless the user edited the name.
#[test]
fn stripe_booking_stored_without_the_payer_takes_the_name_once_it_is_readable() {
    let named = |who: &str| RemoteTransaction {
        external_id: "stripe:txn_1".into(),
        original_counterparty: if who == "Stripe" { "" } else { "Stripe" }.into(),
        ..tx("2026-12-01", 5_000, who)
    };
    let (v, conn) = setup();
    store_fetch(
        &v,
        ConnectorKind::Stripe,
        conn,
        fetch(vec![named("Stripe")]),
    )
    .unwrap();
    store_fetch(
        &v,
        ConnectorKind::Stripe,
        conn,
        fetch(vec![named("Erika Muster")]),
    )
    .unwrap();
    assert_eq!(names_of(&v, 5_000), ["Erika Muster"]);
    // without the right again, the name stays
    store_fetch(
        &v,
        ConnectorKind::Stripe,
        conn,
        fetch(vec![named("Stripe")]),
    )
    .unwrap();
    assert_eq!(names_of(&v, 5_000), ["Erika Muster"]);

    let (v, conn) = setup();
    store_fetch(
        &v,
        ConnectorKind::Stripe,
        conn,
        fetch(vec![named("Stripe")]),
    )
    .unwrap();
    let id = v
        .db()
        .unwrap()
        .query_row("SELECT id FROM transactions", [], |r| r.get(0))
        .unwrap();
    v.update_transaction_text(id, "Mein Name".into(), "Einkauf".into())
        .unwrap();
    store_fetch(
        &v,
        ConnectorKind::Stripe,
        conn,
        fetch(vec![named("Erika Muster")]),
    )
    .unwrap();
    assert_eq!(names_of(&v, 5_000), ["Mein Name"]);
}

/// A booking with a content id is another row when its name differs: it is not renamed.
#[test]
fn content_id_booking_with_another_name_stays_a_second_row() {
    let (v, conn) = setup();
    let (mut first, mut later) = clearing_then_merchant("", "");
    first.external_id = first.content_id(0);
    later.external_id = later.content_id(0);
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![first])).unwrap();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![later])).unwrap();
    assert_eq!(names_of(&v, -1_299).len(), 2);
}

/// A booking an import created (MoneyMoney `import_fp`) keeps the name the import gave it:
/// the bank's booking takes the row over by that name, and a later correction of the bank's
/// name does not replace what may be the user's own wording from the import.
#[test]
fn camt_booking_that_took_over_an_imported_row_keeps_the_imported_name() {
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    {
        let db = v.db().unwrap();
        let account: i64 = db
            .query_row("SELECT id FROM accounts LIMIT 1", [], |r| r.get(0))
            .unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                 amount_cents, currency, counterparty, purpose, import_fp)
             VALUES (?1, 'mm-1', '2026-12-01', '2026-12-01', -1299, 'EUR',
                 'Landesbank Hessen-Thueringen', 'Kartenzahlung', 'fp1')",
            [account],
        )
        .unwrap();
    }
    let (first, later) = clearing_then_merchant("camt:REF1", "");
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![first])).unwrap();
    assert_eq!(
        ext_ids(&v),
        ["camt:REF1"],
        "the bank's booking took the row over"
    );
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![later])).unwrap();
    assert_eq!(names_of(&v, -1_299), ["Landesbank Hessen-Thueringen"]);
}

/// A name the bank replaced does not come back with a later delivery (another camt view, an
/// older period), else merchant, rules and category would jump with every sync.
#[test]
fn camt_booking_does_not_return_to_a_payee_name_the_bank_replaced() {
    for original in ["", "Landesbank Hessen-Thueringen"] {
        let (v, conn) = setup();
        let (first, later) = clearing_then_merchant("camt:REF1", original);
        for delivery in [&first, &later, &first, &later, &later, &first] {
            store_fetch(
                &v,
                ConnectorKind::Comdirect,
                conn,
                fetch(vec![delivery.clone()]),
            )
            .unwrap();
        }
        assert_eq!(
            names_of(&v, -1_299),
            ["SP Wundermix GmbH"],
            "original counterparty {original:?}"
        );
        // a name the booking never had still is a correction
        let mut third = later.clone();
        third.counterparty = "SP Wundermix Muenchen".into();
        store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![third])).unwrap();
        assert_eq!(names_of(&v, -1_299), ["SP Wundermix Muenchen"]);
    }
}

/// A delivery with a damaged name (`U+FFFD`) does not replace a clean one: the repair of
/// damaged names would else bring the old name back and the two would alternate.
#[test]
fn camt_booking_keeps_its_name_when_a_damaged_one_arrives() {
    let (v, conn) = setup();
    let (first, mut damaged) = clearing_then_merchant("camt:REF1", "");
    damaged.counterparty = "Musterh\u{FFFD}ndler GmbH".into();
    for delivery in [&first, &damaged, &first, &damaged] {
        store_fetch(
            &v,
            ConnectorKind::Comdirect,
            conn,
            fetch(vec![delivery.clone()]),
        )
        .unwrap();
        assert_eq!(names_of(&v, -1_299), ["Landesbank Hessen-Thueringen"]);
    }
}

/// SQLite reuses a row id after the row was deleted: another booking with that id does not
/// inherit the names the deleted one replaced.
#[test]
fn camt_booking_reusing_a_deleted_row_id_has_no_replaced_names() {
    let (v, conn) = setup();
    let (first, later) = clearing_then_merchant("camt:REF1", "");
    for delivery in [first.clone(), later.clone()] {
        store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![delivery])).unwrap();
    }
    v.db()
        .unwrap()
        .execute("DELETE FROM transactions", [])
        .unwrap();
    // the new booking starts with the merchant and is corrected to the other name
    let (mut other, mut corrected) = (later, first);
    other.external_id = "camt:REF2".into();
    corrected.external_id = "camt:REF2".into();
    for delivery in [other, corrected] {
        store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![delivery])).unwrap();
    }
    assert_eq!(names_of(&v, -1_299), ["Landesbank Hessen-Thueringen"]);
}

/// Two MoneyMoney rows of one payee, amount and day that differ in text, and the two
/// camt bookings of them: the end-to-end references pair them (#3571).
#[test]
fn equal_payments_of_one_day_adopt_their_moneymoney_rows_by_end_to_end_reference() {
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    for (n, month, e2e) in [(1, "Januar", "E-1"), (2, "Februar", "E-2")] {
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                                          amount_cents, counterparty, purpose, note,
                                          import_fp, end_to_end_id)
                 SELECT id, ?1, '2026-12-01', '2026-12-01', -2500, 'Sportverein',
                        ?2, ?3, ?1, ?4 FROM accounts",
                rusqlite::params![
                    format!("mm-fp-{n}"),
                    format!("Beitrag {month} EREF: {e2e}"),
                    month,
                    e2e
                ],
            )
            .unwrap();
    }
    let bank = |r: &str, month: &str, e2e: &str| RemoteTransaction {
        external_id: format!("camt:{r}"),
        purpose: format!("EREF+{e2e} SVWZ+Beitrag {month} Mitgliedsnummer 42"),
        end_to_end_id: e2e.into(),
        ..tx("2026-12-01", -2500, "Sportverein")
    };
    // the bank lists the February payment first
    let s = store_fetch(
        &v,
        ConnectorKind::Comdirect,
        conn,
        fetch(vec![
            bank("R2", "Februar", "E-2"),
            bank("R1", "Januar", "E-1"),
        ]),
    )
    .unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(
        live(&v),
        [
            ("camt:R1".into(), "Januar".into()),
            ("camt:R2".into(), "Februar".into()),
        ]
    );
}

/// Two MoneyMoney rows with one fingerprint, told apart only by their end-to-end
/// references: the bank booking takes the row naming its own (#3571).
#[test]
fn fingerprint_twins_adopt_the_row_with_the_end_to_end_reference() {
    let (v, conn) = setup();
    store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![])).unwrap();
    let fp = crate::importers::moneymoney_import::fingerprint(
        "2026-12-01",
        -2500,
        "",
        "Sportverein",
        "Beitrag",
    );
    for (n, note, e2e) in [(1, "Januar", "E-1"), (2, "Februar", "E-2")] {
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                                          amount_cents, counterparty, purpose, note,
                                          import_fp, end_to_end_id)
                 SELECT id, ?1, '2026-12-01', '2026-12-01', -2500, 'Sportverein',
                        'Beitrag', ?2, ?3, ?4 FROM accounts",
                rusqlite::params![format!("mm-fp-{n}"), note, fp, e2e],
            )
            .unwrap();
    }
    let bank = RemoteTransaction {
        external_id: "camt:R2".into(),
        purpose: "Beitrag".into(),
        end_to_end_id: "E-2".into(),
        ..tx("2026-12-01", -2500, "Sportverein")
    };
    let s = store_fetch(&v, ConnectorKind::Comdirect, conn, fetch(vec![bank])).unwrap();
    assert_eq!(s.transactions_imported, 0);
    assert_eq!(
        live(&v),
        [
            ("mm-fp-1".into(), "Januar".into()),
            ("camt:R2".into(), "Februar".into()),
        ]
    );
}
