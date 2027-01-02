//! comdirect PostBox next to a FinTS login (#838): switch, due date, storage.

use jiff::civil::Date;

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

fn connection(v: &Vault, connector: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name) VALUES (?1, 'comdirect', 'x')",
        [connector],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn doc(account_ref: &str, id: &str) -> RemoteDocument {
    RemoteDocument {
        account_ref: account_ref.into(),
        booking_external_id: None,
        title: format!("Dokument {id}"),
        doc_type: "postbox".into(),
        mime_type: "application/pdf".into(),
        file_name: format!("{id}.pdf"),
        bytes: format!("%PDF-1.4 test {id}").into_bytes(),
        source_url: format!("comdirect:postbox:{id}"),
        date: "2026-11-10".into(),
        delivered: String::new(),
    }
}

fn day(s: &str) -> Date {
    Date::strptime("%Y-%m-%d", s).unwrap()
}

#[test]
fn postbox_needs_comdirect_fints_and_api_credentials() {
    let (_dir, v) = vault("girocrab-postbox-switch");
    let other = connection(&v, "fints:12345678");
    let api = connection(&v, "comdirect");
    let c = connection(&v, "fints:20041155");
    assert!(v.set_comdirect_postbox(other, true).is_err());
    assert!(v.set_comdirect_postbox(api, true).is_err());
    assert!(matches!(
        v.set_comdirect_postbox(c, true),
        Err(crate::error::CoreError::MissingSetting { .. })
    ));
    v.set_setting("comdirect.client_id".into(), "id".into())
        .unwrap();
    v.set_setting("comdirect.client_secret".into(), "secret".into())
        .unwrap();
    v.set_comdirect_postbox(c, true).unwrap();
    assert!(v.comdirect_postbox_enabled(c).unwrap());
    assert!(!v.comdirect_postbox_enabled(other).unwrap());
    // switching off forgets the last fetch: switched on again, everything is fetched
    v.set_setting(postbox_last_key(c), "2026-11-01".into())
        .unwrap();
    v.set_comdirect_postbox(c, false).unwrap();
    assert!(!v.comdirect_postbox_enabled(c).unwrap());
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
    // "Postbox jetzt abrufen" only when it is on
    assert!(
        v.clone()
            .fetch_comdirect_postbox(c, String::new(), false)
            .is_err()
    );
}

#[test]
fn reactivating_a_c24_account_fetches_everything_again() {
    let (_dir, v) = vault("girocrab-c24-reactivate");
    let c = connection(&v, "enablebanking:DE:C24");
    let _ = store_fetch(
        &v,
        ConnectorKind::FinTsGeneric,
        c,
        FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "DE02200411550123456700".into(),
                name: "Girokonto".into(),
                owner: String::new(),
                iban: "DE02200411550123456700".into(),
                account_number: "123456700".into(),
                currency: "EUR".into(),
                kind: AccountKind::Checking,
                balance_cents: 0,
                balance_date: "2026-11-17".into(),
            }],
            ..Default::default()
        },
    );
    let account: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM accounts WHERE connection_id = ?1",
            [c],
            |r| r.get(0),
        )
        .unwrap();
    v.set_setting(postbox_last_key(c), "2026-11-01".into())
        .unwrap();
    v.set_account_archived(account, true).unwrap();
    assert!(v.get_setting(postbox_last_key(c)).unwrap().is_some());
    v.set_account_archived(account, false).unwrap();
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
}

#[test]
fn switching_the_c24_account_selection_fetches_everything_again() {
    let (_dir, v) = vault("girocrab-c24-selection");
    let c = connection(&v, "c24");
    for all in [true, false] {
        v.set_setting(postbox_last_key(c), "2026-11-01".into())
            .unwrap();
        v.set_c24_all_accounts(c, all).unwrap();
        assert_eq!(v.c24_all_accounts(c).unwrap(), all);
        assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
    }
}

#[test]
fn a_newly_linked_c24_account_fetches_older_statements() {
    let (_dir, v) = vault("girocrab-c24-new-account");
    let c = connection(&v, "enablebanking:DE:C24");
    let account = |number: &str| RemoteAccount {
        external_ref: number.into(),
        name: "Girokonto".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: number.into(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 0,
        balance_date: "2026-11-17".into(),
    };
    let fetch = |numbers: &[&str]| {
        let data = FetchResult {
            accounts: numbers.iter().map(|n| account(n)).collect(),
            ..Default::default()
        };
        store_fetch(&v, ConnectorKind::EnableBanking, c, data).unwrap();
    };
    fetch(&["1"]);
    v.set_setting(postbox_last_key(c), "2026-11-01".into())
        .unwrap();
    fetch(&["1"]);
    assert!(v.get_setting(postbox_last_key(c)).unwrap().is_some());
    fetch(&["1", "2"]);
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
}

#[test]
fn a_c24_account_with_restored_access_fetches_older_statements() {
    let (_dir, v) = vault("girocrab-c24-restored");
    let c = connection(&v, "enablebanking:DE:C24");
    let account = |number: &str| RemoteAccount {
        external_ref: number.into(),
        name: "Girokonto".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: number.into(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 0,
        balance_date: "2026-11-17".into(),
    };
    let fetch = |numbers: &[&str]| {
        let data = FetchResult {
            accounts: numbers.iter().map(|n| account(n)).collect(),
            ..Default::default()
        };
        store_fetch(&v, ConnectorKind::EnableBanking, c, data).unwrap();
    };
    fetch(&["1", "2"]);
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET access_revoked = 1 WHERE external_ref = '2'",
            [],
        )
        .unwrap();
    v.set_setting(postbox_last_key(c), "2026-11-01".into())
        .unwrap();
    fetch(&["1", "2"]);
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
    let older = FetchResult {
        postbox_fetched: true,
        documents_only: true,
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::EnableBanking, c, older).unwrap();
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
}

#[test]
fn a_c24_account_restored_on_another_device_fetches_older_statements() {
    let (_dir_a, a) = vault("girocrab-c24-sync-a");
    let (_dir_b, b) = vault("girocrab-c24-sync-b");
    let c = connection(&a, "enablebanking:DE:C24");
    let data = FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: "1".into(),
            name: "Girokonto".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: "1".into(),
            currency: "EUR".into(),
            kind: AccountKind::Checking,
            balance_cents: 0,
            balance_date: "2026-11-17".into(),
        }],
        ..Default::default()
    };
    store_fetch(&a, ConnectorKind::EnableBanking, c, data).unwrap();
    let account = |v: &Vault| -> (i64, i64) {
        v.db()
            .unwrap()
            .query_row("SELECT id, connection_id FROM accounts", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap()
    };
    let merge = || {
        b.merge_other_vault(a.file_path(), vec![7u8; 32]).unwrap();
    };
    a.set_account_archived(account(&a).0, true).unwrap();
    merge();
    let key = postbox_last_key(account(&b).1);
    b.set_setting(key.clone(), "2026-11-01".into()).unwrap();
    a.set_account_archived(account(&a).0, false).unwrap();
    merge();
    assert_eq!(b.get_setting(key).unwrap(), None);
}

#[test]
fn a_c24_window_reset_during_a_retrieval_is_not_overwritten() {
    let (_dir, v) = vault("girocrab-c24-reset-running");
    let c = connection(&v, "enablebanking:DE:C24");
    v.set_c24_all_accounts(c, true).unwrap();
    let data = |generation: Option<&str>| FetchResult {
        postbox_fetched: true,
        documents_only: true,
        c24_window_generation: generation.map(Into::into),
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::EnableBanking, c, data(None)).unwrap();
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
    store_fetch(&v, ConnectorKind::EnableBanking, c, data(Some("1"))).unwrap();
    assert!(v.get_setting(postbox_last_key(c)).unwrap().is_some());
}

#[test]
fn a_c24_account_switched_off_during_a_retrieval_gets_no_statement() {
    let (_dir, v) = vault("girocrab-c24-switched-off");
    let c = connection(&v, "enablebanking:DE:C24");
    let account = |number: &str| RemoteAccount {
        external_ref: number.into(),
        name: "Girokonto".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: number.into(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 0,
        balance_date: "2026-11-17".into(),
    };
    let data = FetchResult {
        accounts: vec![account("1"), account("2")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::EnableBanking, c, data).unwrap();
    v.clone()
        .set_connection_account_choices(c, vec!["1".into()])
        .unwrap();
    let second: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM accounts WHERE external_ref = '2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    v.set_account_archived(second, false).unwrap();
    let data = FetchResult {
        accounts: vec![account("1"), account("2")],
        documents: vec![doc("2", "off")],
        postbox_fetched: true,
        documents_only: true,
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::EnableBanking, c, data).unwrap();
    let stored: i64 = v
        .db()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM booking_documents", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, 0);
}

#[test]
fn postbox_and_statements_are_refused_while_document_retrieval_is_off() {
    let (_dir, v) = vault("girocrab-postbox-docs-off");
    let c = connection(&v, "fints:20041155");
    v.set_setting("comdirect.client_id".into(), "id".into())
        .unwrap();
    v.set_setting("comdirect.client_secret".into(), "secret".into())
        .unwrap();
    v.set_comdirect_postbox(c, true).unwrap();
    store_fetch(
        &v,
        ConnectorKind::FinTsGeneric,
        c,
        FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "DE02200411550123456700".into(),
                name: "Girokonto".into(),
                owner: String::new(),
                iban: "DE02200411550123456700".into(),
                account_number: "123456700".into(),
                currency: "EUR".into(),
                kind: AccountKind::Checking,
                balance_cents: 0,
                balance_date: "2026-11-17".into(),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let account: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM accounts WHERE connection_id = ?1",
            [c],
            |r| r.get(0),
        )
        .unwrap();
    v.set_documents_fetch(c, false).unwrap();
    // an explicit request must not run for nothing: what it brings would not be stored
    let err = v
        .clone()
        .fetch_account_statements(account, "pin".into(), true)
        .map(|_| ())
        .unwrap_err();
    assert!(err.to_string().contains("ausgeschaltet"), "{err}");
    let err = v
        .clone()
        .fetch_comdirect_postbox(c, "pin".into(), true)
        .map(|_| ())
        .unwrap_err();
    assert!(err.to_string().contains("ausgeschaltet"), "{err}");
    // a regular sync leaves the PostBox out
    let ctx_free = v.clone().begin_sync(c, "pin".into(), true);
    assert!(ctx_free.is_ok());
    v.set_documents_fetch(c, true).unwrap();
    assert!(
        v.clone()
            .fetch_comdirect_postbox(c, "pin".into(), true)
            .is_ok()
    );
    assert!(
        v.clone()
            .fetch_account_statements(account, "pin".into(), true)
            .is_ok()
    );
}

#[test]
fn volkswagen_bank_statements_can_be_requested_for_one_account() {
    let (_dir, v) = vault("vw-statements");
    let c = connection(&v, "volkswagenbank");
    store_fetch(
        &v,
        ConnectorKind::VolkswagenBank,
        c,
        FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "DE00DEMO".into(),
                name: "Tagesgeld".into(),
                owner: String::new(),
                iban: "DE00DEMO".into(),
                account_number: "123".into(),
                currency: "EUR".into(),
                kind: AccountKind::Savings,
                balance_cents: 0,
                balance_date: "2026-11-17".into(),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let account: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM accounts WHERE connection_id = ?1",
            [c],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        v.clone()
            .fetch_account_statements(account, "pin".into(), true)
            .is_ok()
    );
}

#[test]
fn postbox_is_fetched_weekly_with_a_week_of_overlap() {
    let today = day("2026-11-17");
    // never fetched: everything
    assert_eq!(
        postbox_window(None, today, PostboxMode::Due).as_deref(),
        Some("")
    );
    // fetched 3 days ago: not due, unless asked for now
    let last = Some(day("2026-11-14"));
    assert_eq!(postbox_window(last, today, PostboxMode::Due), None);
    assert_eq!(
        postbox_window(last, today, PostboxMode::Now).as_deref(),
        Some("2026-11-07")
    );
    // fetched 7 days ago: due again
    let last = Some(day("2026-11-10"));
    assert_eq!(
        postbox_window(last, today, PostboxMode::Due).as_deref(),
        Some("2026-11-03")
    );
    // an automatic sync never fetches it
    assert_eq!(postbox_window(None, today, PostboxMode::Off), None);
}

#[test]
fn documents_without_account_are_kept_and_the_fetch_date_moves_on() {
    let (_dir, v) = vault("girocrab-postbox-store");
    let c = connection(&v, "fints:20041155");
    let data = FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: "DE02200411550123456700".into(),
            name: "Girokonto".into(),
            owner: String::new(),
            iban: "DE02200411550123456700".into(),
            account_number: "123456700".into(),
            currency: "EUR".into(),
            kind: AccountKind::Checking,
            balance_cents: 0,
            balance_date: "2026-11-17".into(),
        }],
        documents: vec![doc("DE02200411550123456700", "a"), doc("", "b")],
        postbox_fetched: true,
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, data).unwrap();
    let rows: Vec<(String, Option<i64>)> = {
        let db = v.db().unwrap();
        let mut st = db
            .prepare("SELECT source_url, account_id FROM booking_documents ORDER BY source_url")
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(rows.len(), 2);
    assert!(rows[0].1.is_some(), "assigned document is on the account");
    assert_eq!(rows[1], ("comdirect:postbox:b".to_string(), None));
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), Some(today()));
    // the same documents again: nothing new, but "b" now gets the account found for
    // it, even when its download failed (no bytes); a new one without bytes is not stored
    let mut b = doc("DE02200411550123456700", "b");
    b.bytes.clear();
    let mut c_new = doc("DE02200411550123456700", "c");
    c_new.bytes.clear();
    let again = FetchResult {
        documents: vec![doc("", "a"), b, c_new],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, again).unwrap();
    let unassigned: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM booking_documents WHERE account_id IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        unassigned, 0,
        "an assigned document never loses its account"
    );
    let n: i64 = v
        .db()
        .unwrap()
        .query_row("SELECT count(*) FROM booking_documents", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 2);
}

#[test]
fn documents_can_be_moved_to_another_account_or_none() {
    let (_dir, v) = vault("girocrab-postbox-move");
    let c = connection(&v, "fints:20041155");
    let acc = |r: &str, kind| RemoteAccount {
        external_ref: r.into(),
        name: r.into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind,
        balance_cents: 0,
        balance_date: "2026-11-17".into(),
    };
    let data = FetchResult {
        accounts: vec![
            acc("giro", AccountKind::Checking),
            acc("depot", AccountKind::Brokerage),
        ],
        documents: vec![doc("giro", "x")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, data).unwrap();
    let (doc_id, depot): (i64, i64) = {
        let db = v.db().unwrap();
        (
            db.query_row("SELECT id FROM booking_documents", [], |r| r.get(0))
                .unwrap(),
            db.query_row(
                "SELECT id FROM accounts WHERE external_ref = 'depot'",
                [],
                |r| r.get(0),
            )
            .unwrap(),
        )
    };
    let account_of = || -> Option<i64> {
        v.db()
            .unwrap()
            .query_row(
                "SELECT account_id FROM booking_documents WHERE id = ?1",
                [doc_id],
                |r| r.get(0),
            )
            .unwrap()
    };
    v.set_document_account(doc_id, Some(depot)).unwrap();
    assert_eq!(account_of(), Some(depot));
    v.set_document_account(doc_id, None).unwrap();
    assert_eq!(account_of(), None);
    assert!(v.set_document_account(doc_id, Some(9999)).is_err());
    assert!(v.set_document_account(9999, Some(depot)).is_err());
}

/// Rule 6 of the document connectors (#4112): a document gets an account only
/// when the bank names one this login has; otherwise it is kept without one.
#[test]
fn a_document_of_an_unknown_account_stays_without_one() {
    let (_dir, v) = vault("girocrab-postbox-unknown-ref");
    let c = connection(&v, "fints:20041155");
    let acc = |r: &str, kind| RemoteAccount {
        external_ref: r.into(),
        name: r.into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind,
        balance_cents: 0,
        balance_date: "2026-11-17".into(),
    };
    let first = FetchResult {
        accounts: vec![
            acc("giro", AccountKind::Checking),
            acc("depot", AccountKind::Brokerage),
        ],
        documents: vec![doc("giro", "own"), doc("tagesgeld", "other")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, first).unwrap();
    // a fetch without accounts (documents only) still keeps its documents
    let docs_only = FetchResult {
        documents: vec![doc("giro", "later"), doc("tagesgeld", "lone")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, docs_only).unwrap();
    let account_of = |id: &str| -> Option<String> {
        v.db()
            .unwrap()
            .query_row(
                "SELECT a.external_ref FROM booking_documents d
                   LEFT JOIN accounts a ON a.id = d.account_id WHERE d.source_url = ?1",
                [format!("comdirect:postbox:{id}")],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(account_of("own").as_deref(), Some("giro"));
    assert_eq!(
        account_of("other"),
        None,
        "not another account of the fetch"
    );
    assert_eq!(account_of("later").as_deref(), Some("giro"));
    assert_eq!(account_of("lone"), None, "kept, not dropped");

    // the user's choice stays when the bank names the document's account again
    let (doc_id, depot): (i64, i64) = {
        let db = v.db().unwrap();
        (
            db.query_row(
                "SELECT id FROM booking_documents WHERE source_url = 'comdirect:postbox:own'",
                [],
                |r| r.get(0),
            )
            .unwrap(),
            db.query_row(
                "SELECT id FROM accounts WHERE external_ref = 'depot'",
                [],
                |r| r.get(0),
            )
            .unwrap(),
        )
    };
    v.set_document_account(doc_id, Some(depot)).unwrap();
    let again = FetchResult {
        documents: vec![doc("giro", "own")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, again).unwrap();
    assert_eq!(account_of("own").as_deref(), Some("depot"));
}

/// Consorsbank Online-Archiv (#1024): same switch, no API credentials; documents
/// stored before (fetched or imported under the bank's file name) are known.
#[test]
fn consorsbank_archive_switch_and_known_documents() {
    let (_dir, v) = vault("girocrab-consorsbank-archive");
    let c = connection(&v, "fints:76030080");
    let other = connection(&v, "fints:12345678");
    v.set_comdirect_postbox(c, true).unwrap();
    assert!(v.comdirect_postbox_enabled(c).unwrap());
    assert!(v.set_comdirect_postbox(other, true).is_err());
    // switching off works the same way and forgets the last fetch
    v.set_setting(postbox_last_key(c), "2026-11-01".into())
        .unwrap();
    v.set_comdirect_postbox(c, false).unwrap();
    assert!(!v.comdirect_postbox_enabled(c).unwrap());
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
    assert!(
        v.clone()
            .fetch_comdirect_postbox(c, String::new(), false)
            .is_err()
    );
    v.set_comdirect_postbox(c, true).unwrap();
    let account = |iban: &str| RemoteAccount {
        external_ref: iban.into(),
        name: "Verrechnungskonto".into(),
        owner: String::new(),
        iban: iban.into(),
        account_number: iban[12..].into(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 0,
        balance_date: "2026-11-17".into(),
    };
    let mut imported = doc("DE00760300800111111111", "imported");
    imported.file_name = "KAUF_111111111_dat20261102_id1111111111.pdf".into();
    imported.source_url = "moneymoney:1:abcdef".into();
    let mut fetched = doc("", "fetched");
    fetched.source_url = "consorsbank:archive:2222222222".into();
    let data = FetchResult {
        accounts: vec![account("DE00760300800111111111")],
        documents: vec![imported, fetched],
        postbox_fetched: true,
        ..Default::default()
    };
    let summary = store_fetch(&v, ConnectorKind::FinTsGeneric, c, data).unwrap();
    assert_eq!(
        summary.postbox_documents,
        Some(1),
        "only archive documents are counted"
    );
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), Some(today()));
    // a document with a bank file name at another login is not this login's
    let mut foreign = doc("DE00123456780333333333", "foreign");
    foreign.file_name = "KONTOAUSZUG_x_id3333333333.pdf".into();
    let data = FetchResult {
        accounts: vec![account("DE00123456780333333333")],
        documents: vec![foreign],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, other, data).unwrap();
    let mut known: Vec<String> = v
        .consorsbank_known_documents(c)
        .unwrap()
        .into_iter()
        .collect();
    known.sort();
    assert_eq!(known, ["1111111111", "2222222222"]);
}

#[test]
fn ffb_postfach_documents_in_the_vault_are_known_by_id() {
    let (_dir, v) = vault("girocrab-ffb-stored");
    let c = connection(&v, "ffb");
    let depot = RemoteAccount {
        external_ref: "ffb:depot:1000001".into(),
        name: "FFB Depot".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: "1000001".into(),
        currency: "EUR".into(),
        kind: AccountKind::Brokerage,
        balance_cents: 0,
        balance_date: "2026-12-01".into(),
    };
    let ffb_doc = |source: &str| RemoteDocument {
        source_url: source.into(),
        ..doc("ffb:depot:1000001", source)
    };
    let data = FetchResult {
        accounts: vec![depot],
        documents: vec![
            ffb_doc("ffb:postfach:900000001"),
            ffb_doc("ffb:postfach:900000002"),
            // other sources with a similar start are not Postfach documents
            ffb_doc("ffb:postfachx:900000003"),
            ffb_doc("comdirect:postbox:900000004"),
        ],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    let mut stored: Vec<String> = v.ffb_stored_documents().unwrap().into_iter().collect();
    stored.sort();
    assert_eq!(stored, ["900000001", "900000002"]);
    // an imported PDF without a Postfach id counts by its date
    let newest = |c| v.newest_document_dates(c).unwrap();
    assert_eq!(newest(c)["ffb:depot:1000001"], "2026-11-10");
    let imported = RemoteDocument {
        source_url: "moneymoney:1:abcdef".into(),
        date: "2026-11-20".into(),
        ..doc("ffb:depot:1000001", "imported")
    };
    let data = FetchResult {
        documents: vec![imported],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Ffb, c, data).unwrap();
    assert_eq!(newest(c)["ffb:depot:1000001"], "2026-11-20");
    // documents of another login do not count
    let other = connection(&v, "ffb");
    assert!(newest(other).is_empty());
}

#[test]
fn ing_postbox_switches_without_api_credentials() {
    let (_dir, v) = vault("girocrab-postbox-ing");
    let ing = connection(&v, "fints:50010517");
    v.set_comdirect_postbox(ing, true).unwrap();
    assert!(v.comdirect_postbox_enabled(ing).unwrap());
    v.set_comdirect_postbox(ing, false).unwrap();
    assert!(!v.comdirect_postbox_enabled(ing).unwrap());
}

#[test]
fn ing_known_documents_come_from_the_source_url() {
    let (_dir, v) = vault("girocrab-postbox-ing-known");
    let mut d = doc("", "x");
    d.source_url = format!("{}abc123", crate::connectors::ing_postbox::SOURCE_PREFIX);
    let mut other = doc("", "y");
    other.source_url = "comdirect:postbox:y".into();
    {
        let db = v.db().unwrap();
        for d in [&d, &other] {
            db.execute(
                "INSERT INTO booking_documents(title, doc_type, mime_type, file_name, pdf_bytes, source_url, doc_date)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![d.title, d.doc_type, d.mime_type, d.file_name, d.bytes, d.source_url, d.date],
            )
            .unwrap();
        }
    }
    let known = v.ing_known_documents().unwrap();
    assert_eq!(known.len(), 1);
    assert!(known.contains("abc123"));
}

#[test]
fn a_document_that_never_downloads_does_not_keep_the_postbox_due() {
    let (_dir, v) = vault("girocrab-postbox-tries");
    let c = connection(&v, "fints:50010517");
    v.set_comdirect_postbox(c, true).unwrap();
    let sync = |failed: &[&str]| {
        let data = FetchResult {
            postbox_fetched: failed.is_empty(),
            postbox_failed: failed.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let s = store_fetch(&v, ConnectorKind::FinTsGeneric, c, data).unwrap();
        assert_eq!(s.postbox_documents, Some(0), "the PostBox was read");
        v.get_setting(postbox_last_key(c)).unwrap().is_some()
    };
    assert!(!sync(&["ing:postbox:a"]));
    assert!(!sync(&["ing:postbox:a"]));
    // another one fails for the first time: it gets its own tries
    assert!(!sync(&["ing:postbox:a", "ing:postbox:b"]));
    assert!(!sync(&["ing:postbox:a", "ing:postbox:b"]));
    assert!(sync(&["ing:postbox:a", "ing:postbox:b"]), "given up");
    v.set_comdirect_postbox(c, false).unwrap();
    assert!(!sync(&["ing:postbox:a"]), "switching off forgets the tries");
    assert!(sync(&[]));
    assert!(
        !v.get_setting(postbox_last_key(c))
            .unwrap()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_stored_document_is_not_waited_for() {
    let (_dir, v) = vault("girocrab-postbox-stored");
    let c = connection(&v, "fints:20041155");
    let first = FetchResult {
        documents: vec![doc("", "a")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, first).unwrap();
    let again = FetchResult {
        postbox_failed: vec![doc("", "a").source_url],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, again).unwrap();
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), Some(today()));
}

#[test]
fn stored_comdirect_documents_are_known_by_the_key_the_wrapper_asks_for() {
    let (_dir, v) = vault("girocrab-postbox-comdirect-known");
    let c = connection(&v, "fints:20041155");
    let stored = doc("", "a");
    let mut other = doc("", "b");
    other.source_url = "ing:postbox:b".into();
    let data = FetchResult {
        documents: vec![stored.clone(), other.clone()],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, data).unwrap();
    let source = crate::connectors::comdirect::ComdirectConnector::new().with_postbox_known(
        v.comdirect_known_documents().unwrap(),
        v.comdirect_unassigned_bytes().unwrap(),
    );
    assert!(source.knows_postbox(&stored.source_url));
    assert_eq!(
        source.postbox_bytes(&stored.source_url),
        Some(&stored.bytes[..])
    );
    assert!(!source.knows_postbox(&other.source_url));
}

#[test]
fn a_partial_listing_stays_due_when_a_download_is_given_up() {
    let (_dir, v) = vault("girocrab-postbox-partial");
    let c = connection(&v, "fints:50010517");
    for _ in 0..4 {
        let data = FetchResult {
            postbox_partial: true,
            postbox_failed: vec!["ing:postbox:x".into()],
            ..Default::default()
        };
        store_fetch(&v, ConnectorKind::FinTsGeneric, c, data).unwrap();
        assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
    }
}

#[test]
fn a_partial_listing_keeps_the_tries_of_documents_it_left_out() {
    let (_dir, v) = vault("girocrab-postbox-partial-tries");
    let c = connection(&v, "fints:50010517");
    let sync = |partial: bool, failed: &[&str]| {
        let data = FetchResult {
            postbox_partial: partial,
            postbox_failed: failed.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        store_fetch(&v, ConnectorKind::FinTsGeneric, c, data).unwrap();
        v.get_setting(postbox_last_key(c)).unwrap()
    };
    assert_eq!(sync(false, &["ing:postbox:a"]), None);
    assert_eq!(sync(false, &["ing:postbox:a"]), None);
    // the box of the document cannot be read this time
    assert_eq!(sync(true, &[]), None);
    assert_eq!(sync(false, &["ing:postbox:a"]), Some(today()), "third try");
}

#[test]
fn documents_switched_off_during_the_sync_keep_the_postbox_due() {
    let (_dir, v) = vault("girocrab-postbox-off-meanwhile");
    let c = connection(&v, "fints:50010517");
    v.set_documents_fetch(c, false).unwrap();
    let mut d = doc("", "a");
    d.source_url = "ing:postbox:a".into();
    let data = FetchResult {
        documents: vec![d],
        postbox_fetched: true,
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, data).unwrap();
    assert!(v.ing_known_documents().unwrap().is_empty());
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
}

#[test]
fn scalable_postbox_switches_and_cost_info_reopens_window() {
    let (_dir, v) = vault("girocrab-postbox-scalable-switch");
    let c = connection(&v, crate::connectors::scalable_postbox::SCALABLE_KEY);

    assert!(!v.comdirect_postbox_enabled(c).unwrap());
    v.set_comdirect_postbox(c, true).unwrap();
    assert!(v.comdirect_postbox_enabled(c).unwrap());

    assert!(!v.scalable_cost_info_enabled(c).unwrap());
    v.set_setting(postbox_last_key(c), "2026-12-20".into())
        .unwrap();
    v.set_scalable_cost_info(c, true).unwrap();
    assert!(v.scalable_cost_info_enabled(c).unwrap());
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);

    v.set_scalable_cost_info(c, false).unwrap();
    assert!(!v.scalable_cost_info_enabled(c).unwrap());

    assert!(!v.has_scalable_web_session(c).unwrap());
    assert!(v.set_scalable_web_session(c, "bad".into()).is_err());
    // Non-Scalable connections are rejected
    let other = connection(&v, "fints:50010517");
    assert!(
        v.set_scalable_web_session(other, "session=abc".into())
            .is_err()
    );

    v.set_scalable_web_session(c, "session=abc123".into())
        .unwrap();
    assert!(v.has_scalable_web_session(c).unwrap());
    // Stored as secret (`is_secret = 1`), so `get_setting` does not expose it as a plain setting
    let is_secret: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT is_secret FROM settings WHERE key = ?1",
            [format!("scalable.postbox.session.{c}")],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(is_secret, 1);

    // Stored session stays available regardless of age until Scalable rejects it or it is cleared
    let older = jiff::Timestamp::now().as_second() - 24 * 60 * 60;
    v.db()
        .unwrap()
        .execute(
            "UPDATE settings SET value = ?1 WHERE key = ?2",
            rusqlite::params![
                serde_json::json!({"cookies": "session=older", "saved_unix": older}).to_string(),
                format!("scalable.postbox.session.{c}")
            ],
        )
        .unwrap();
    assert!(v.has_scalable_web_session(c).unwrap());

    // Corrupt or invalid stored payload is purged immediately
    v.db()
        .unwrap()
        .execute(
            "UPDATE settings SET value = ?1 WHERE key = ?2",
            rusqlite::params![
                serde_json::json!({"cookies": "invalid", "saved_unix": older}).to_string(),
                format!("scalable.postbox.session.{c}")
            ],
        )
        .unwrap();
    assert!(!v.has_scalable_web_session(c).unwrap());
    let remaining: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM settings WHERE key = ?1",
            [format!("scalable.postbox.session.{c}")],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 0);

    // Auth failure during postbox sync clears the stored session immediately
    v.set_scalable_web_session(c, "session=revoked".into())
        .unwrap();
    assert!(v.has_scalable_web_session(c).unwrap());
    let used = scalable_session_fingerprint(&v.db().unwrap(), c).unwrap();
    store_fetch(
        &v,
        ConnectorKind::ScalableCapital,
        c,
        FetchResult {
            postbox_auth_failed: true,
            scalable_session: used,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!v.has_scalable_web_session(c).unwrap());

    v.set_scalable_web_session(c, "session=xyz".into()).unwrap();
    v.set_comdirect_postbox(c, false).unwrap();
    assert!(!v.comdirect_postbox_enabled(c).unwrap());
    assert!(!v.has_scalable_web_session(c).unwrap());

    // Removing the connection cleans up session and cost_info settings
    v.set_scalable_cost_info(c, true).unwrap();
    v.set_scalable_web_session(c, "session=del".into()).unwrap();
    v.delete_bank_connection(c).unwrap();
    let leftovers: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM settings WHERE key IN (?1, ?2)",
            rusqlite::params![
                format!("scalable.postbox.session.{c}"),
                format!("scalable.postbox.cost_info.{c}")
            ],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(leftovers, 0);
}

#[test]
fn scalable_postbox_now_without_cookies_asks_for_browser_and_unarchive_reopens_window() {
    let (_dir, v) = vault("scalable-now-unarchive");
    let c = connection(&v, "scalable");
    v.set_comdirect_postbox(c, true).unwrap();

    // PostboxMode::Now without stored cookies returns BrowserLoginRequired instead of skipping
    let err = v
        .clone()
        .fetch_comdirect_postbox(c, String::new(), false)
        .err()
        .expect("missing web cookies should ask for browser login");
    assert!(matches!(err, CoreError::BrowserLoginRequired { .. }));

    // Reactivating an archived Scalable account clears the saved cutoff so skipped PDFs return
    store_fetch(
        &v,
        ConnectorKind::ScalableCapital,
        c,
        FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "sc:overnight:ov1".into(),
                name: "Tagesgeld".into(),
                owner: String::new(),
                iban: String::new(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Savings,
                balance_cents: 0,
                balance_date: "2026-12-20".into(),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let account_id = v.list_accounts().unwrap()[0].id;
    v.set_account_archived(account_id, true).unwrap();
    v.set_setting(postbox_last_key(c), "2026-12-20".into())
        .unwrap();
    v.set_account_archived(account_id, false).unwrap();
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
}

fn scalable_account(external_ref: &str) -> FetchResult {
    FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: external_ref.into(),
            name: "Tagesgeld".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Savings,
            balance_cents: 0,
            balance_date: "2026-12-20".into(),
        }],
        ..Default::default()
    }
}

/// What a Scalable retrieval that began with the window at `generation` reports.
fn finished_scalable_retrieval(v: &Vault, c: i64, generation: Option<&str>) {
    let data = FetchResult {
        postbox_fetched: true,
        documents_only: true,
        c24_window_generation: generation.map(Into::into),
        ..Default::default()
    };
    store_fetch(v, ConnectorKind::ScalableCapital, c, data).unwrap();
}

#[test]
fn cost_info_switched_on_during_a_retrieval_keeps_the_window_open() {
    let (_dir, v) = vault("scalable-cost-info-running");
    let c = connection(&v, crate::connectors::scalable_postbox::SCALABLE_KEY);
    // the retrieval began before the switch
    v.set_scalable_cost_info(c, true).unwrap();
    finished_scalable_retrieval(&v, c, None);
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
    // one that began after it moves the window
    finished_scalable_retrieval(&v, c, Some("1"));
    assert!(v.get_setting(postbox_last_key(c)).unwrap().is_some());
}

#[test]
fn a_scalable_account_restored_during_a_retrieval_keeps_the_window_open() {
    let (_dir, v) = vault("scalable-restore-running");
    let c = connection(&v, crate::connectors::scalable_postbox::SCALABLE_KEY);
    store_fetch(
        &v,
        ConnectorKind::ScalableCapital,
        c,
        scalable_account("sc:overnight:ov1"),
    )
    .unwrap();
    let account_id = v.list_accounts().unwrap()[0].id;
    v.set_account_archived(account_id, true).unwrap();
    v.set_account_archived(account_id, false).unwrap();
    finished_scalable_retrieval(&v, c, None);
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
}

#[test]
fn a_scalable_account_restored_by_its_folded_twin_fetches_older_documents() {
    let (_dir, v) = vault("scalable-restore-twin");
    let c = connection(&v, crate::connectors::scalable_postbox::SCALABLE_KEY);
    store_fetch(
        &v,
        ConnectorKind::ScalableCapital,
        c,
        scalable_account("sc:overnight:ov1"),
    )
    .unwrap();
    let other = connection(&v, "enablebanking:DE:X");
    store_fetch(
        &v,
        ConnectorKind::EnableBanking,
        other,
        scalable_account("twin"),
    )
    .unwrap();
    let id_of = |connection_id: i64| -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT id FROM accounts WHERE connection_id = ?1",
                [connection_id],
                |r| r.get(0),
            )
            .unwrap()
    };
    let (bank, twin) = (id_of(c), id_of(other));
    v.set_account_archived(bank, true).unwrap();
    v.set_setting(postbox_last_key(c), "2026-12-20".into())
        .unwrap();
    // the twin is restored later than the bank account was archived
    let db = v.db().unwrap();
    db.execute(
        "UPDATE accounts SET archived_unix = NULL,
                archived_ms = (SELECT archived_ms FROM accounts WHERE id = ?2) + 1000
          WHERE id = ?1",
        [twin, bank],
    )
    .unwrap();
    crate::user_groups::pass_archive_on(&db, twin, bank).unwrap();
    drop(db);
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
    // and a retrieval that began before does not bring the cutoff back
    finished_scalable_retrieval(&v, c, None);
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
}

#[test]
fn a_newly_linked_scalable_account_reopens_the_window() {
    let (_dir, v) = vault("scalable-relinked");
    let c = connection(&v, crate::connectors::scalable_postbox::SCALABLE_KEY);
    let kind = ConnectorKind::ScalableCapital;
    store_fetch(&v, kind, c, scalable_account("sc:overnight:ov1")).unwrap();
    v.set_setting(postbox_last_key(c), "2026-12-20".into())
        .unwrap();
    // the same accounts: the window stays
    store_fetch(&v, kind, c, scalable_account("sc:overnight:ov1")).unwrap();
    assert!(v.get_setting(postbox_last_key(c)).unwrap().is_some());
    // another account joins (e.g. a deleted one selected again): its older documents come
    let mut both = scalable_account("sc:overnight:ov1");
    both.accounts
        .extend(scalable_account("sc:fixedterm:ft1").accounts);
    store_fetch(&v, kind, c, both).unwrap();
    assert_eq!(v.get_setting(postbox_last_key(c)).unwrap(), None);
}

#[test]
fn a_rejected_scalable_session_does_not_delete_a_newer_one() {
    let (_dir, v) = vault("scalable-session-replaced");
    let c = connection(&v, crate::connectors::scalable_postbox::SCALABLE_KEY);
    v.set_scalable_web_session(c, "session=old".into()).unwrap();
    let used = scalable_session_fingerprint(&v.db().unwrap(), c).unwrap();
    assert!(used.is_some());
    // the browser login saves a new session while the fetch with the old one runs
    v.set_scalable_web_session(c, "session=new".into()).unwrap();
    let rejected = FetchResult {
        postbox_auth_failed: true,
        scalable_session: used,
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::ScalableCapital, c, rejected.clone()).unwrap();
    assert!(v.has_scalable_web_session(c).unwrap());
    // the session the fetch used is deleted
    let used = scalable_session_fingerprint(&v.db().unwrap(), c).unwrap();
    let rejected = FetchResult {
        scalable_session: used,
        ..rejected
    };
    store_fetch(&v, ConnectorKind::ScalableCapital, c, rejected).unwrap();
    assert!(!v.has_scalable_web_session(c).unwrap());
}

#[test]
fn scalable_second_fetch_links_known_receipt_to_new_cash_booking() {
    let (_dir, v) = vault("girocrab-postbox-scalable-late-link");
    let c = connection(&v, crate::connectors::scalable_postbox::SCALABLE_KEY);

    let cash_acc = RemoteAccount {
        external_ref: "sc:cash:p1".into(),
        name: "Verrechnungskonto".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 100_00,
        balance_date: "2026-12-20".into(),
    };
    let depot_acc = RemoteAccount {
        external_ref: "sc:depot:p1".into(),
        name: "Depot".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: AccountKind::Brokerage,
        balance_cents: 500_00,
        balance_date: "2026-12-20".into(),
    };
    let mut receipt = doc("sc:depot:p1", "trade_late");
    receipt.source_url = format!(
        "{}trade_late",
        crate::connectors::scalable_postbox::SOURCE_PREFIX
    );
    receipt.doc_type = "abrechnung".into();
    receipt.booking_external_id = Some("sc:ORDER_LATE".into());

    // First fetch: receipt arrives before its cash booking exists
    store_fetch(
        &v,
        ConnectorKind::ScalableCapital,
        c,
        FetchResult {
            accounts: vec![cash_acc.clone(), depot_acc.clone()],
            documents: vec![receipt.clone()],
            postbox_fetched: true,
            ..Default::default()
        },
    )
    .unwrap();
    let linked_before: Option<i64> = v
        .db()
        .unwrap()
        .query_row(
            "SELECT booking_id FROM booking_documents WHERE source_url = ?1",
            [&receipt.source_url],
            |r| r.get(0),
        )
        .unwrap();
    assert!(linked_before.is_none());

    // Second fetch: cash booking arrives; stub (without PDF bytes) links the stored receipt
    let mut stub = receipt.clone();
    stub.bytes.clear();
    let cash_tx = RemoteTransaction {
        account_ref: "sc:cash:p1".into(),
        external_id: "sc:ORDER_LATE".into(),
        booking_date: "2026-12-20".into(),
        value_date: "2026-12-20".into(),
        amount_cents: -120_00,
        currency: "EUR".into(),
        counterparty: "Beispiel ETF".into(),
        counterparty_iban: String::new(),
        purpose: "Kauf".into(),
        booking_text: "Wertpapierkauf".into(),
        end_to_end_id: String::new(),
        mandate_id: String::new(),
        creditor_id: String::new(),
        ..Default::default()
    };
    store_fetch(
        &v,
        ConnectorKind::ScalableCapital,
        c,
        FetchResult {
            accounts: vec![cash_acc, depot_acc],
            transactions: vec![cash_tx],
            documents: vec![stub],
            postbox_fetched: true,
            ..Default::default()
        },
    )
    .unwrap();
    let linked_after: Option<i64> = v
        .db()
        .unwrap()
        .query_row(
            "SELECT booking_id FROM booking_documents WHERE source_url = ?1",
            [&receipt.source_url],
            |r| r.get(0),
        )
        .unwrap();
    assert!(linked_after.is_some());
}

#[test]
fn scalable_known_documents_and_depot_to_cash_booking_link() {
    let (_dir, v) = vault("girocrab-postbox-scalable-link");
    let c = connection(&v, crate::connectors::scalable_postbox::SCALABLE_KEY);

    let cash_acc = RemoteAccount {
        external_ref: "sc:cash:p1".into(),
        name: "Verrechnungskonto".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 100_00,
        balance_date: "2026-12-20".into(),
    };
    let depot_acc = RemoteAccount {
        external_ref: "sc:depot:p1".into(),
        name: "Depot".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: AccountKind::Brokerage,
        balance_cents: 500_00,
        balance_date: "2026-12-20".into(),
    };
    let cash_tx = RemoteTransaction {
        account_ref: "sc:cash:p1".into(),
        external_id: "sc:ORDER_42".into(),
        booking_date: "2026-12-20".into(),
        value_date: "2026-12-20".into(),
        amount_cents: -250_00,
        currency: "EUR".into(),
        counterparty: "Beispiel ETF".into(),
        counterparty_iban: String::new(),
        purpose: "Kauf".into(),
        booking_text: "Wertpapierkauf".into(),
        end_to_end_id: String::new(),
        mandate_id: String::new(),
        creditor_id: String::new(),
        ..Default::default()
    };
    let mut receipt = doc("sc:depot:p1", "trade_42");
    receipt.source_url = format!(
        "{}trade_42",
        crate::connectors::scalable_postbox::SOURCE_PREFIX
    );
    receipt.doc_type = "abrechnung".into();
    receipt.booking_external_id = Some("sc:ORDER_42".into());

    let data = FetchResult {
        accounts: vec![cash_acc, depot_acc],
        transactions: vec![cash_tx],
        documents: vec![receipt],
        postbox_fetched: true,
        ..Default::default()
    };
    let sum = store_fetch(&v, ConnectorKind::ScalableCapital, c, data).unwrap();
    assert_eq!(sum.postbox_documents, Some(1));
    assert!(v.scalable_known_documents().unwrap().contains("trade_42"));

    let (doc_id, acc_ref, tx_ext): (i64, String, String) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT d.id, a.external_ref, t.external_id
               FROM booking_documents d
               JOIN accounts a ON a.id = d.account_id
               JOIN transactions t ON t.id = d.booking_id
              WHERE d.source_url = ?1",
            [format!(
                "{}trade_42",
                crate::connectors::scalable_postbox::SOURCE_PREFIX
            )],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(acc_ref, "sc:depot:p1");
    assert_eq!(tx_ext, "sc:ORDER_42");

    // Rule 7 (#3020): deleting the document removes it from `scalable_known_documents`.
    v.delete_document(doc_id).unwrap();
    assert!(!v.scalable_known_documents().unwrap().contains("trade_42"));
}
