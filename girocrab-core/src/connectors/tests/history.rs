//! Full fetch of a login (#1043): period, window and when it is done.

use super::demo_vault;
use crate::connectors::*;
use crate::dates::{days, iso, today};
use crate::error::CoreError;
use crate::models::ConnectorKind;

fn date(s: &str) -> jiff::civil::Date {
    jiff::civil::Date::strptime("%Y-%m-%d", s).unwrap()
}

#[test]
fn full_fetch_starts_accounts_with_bookings_too() {
    let newest = vec![
        ("A".to_string(), Some("2026-11-01".to_string())),
        ("B".to_string(), Some("2024-01-01".to_string())),
        ("C".to_string(), None),
    ];
    let (since, per) = since_window(date("2026-11-12"), 90, &newest, Some(365));
    assert_eq!(per["A"], "2025-11-12", "not capped at its newest booking");
    // lagging behind further than the period: the period is what was asked for
    assert_eq!(per["B"], "2025-11-12");
    assert_eq!(per["C"], "2025-11-12");
    assert_eq!(since, "2025-11-12");
    // without bookings the period counts even when it is shorter than `days`
    let (since, per) = since_window(date("2026-11-12"), 730, &newest[2..], Some(90));
    assert_eq!(
        (since.as_str(), per["C"].as_str()),
        ("2026-08-14", "2026-08-14")
    );
    // a login not synced for longer than the period still closes its gap
    let stale = [("A".to_string(), Some("2026-01-01".to_string()))];
    let (since, _) = since_window(date("2026-11-12"), 730, &stale, Some(90));
    assert_eq!(since, "2025-12-22");
}

#[test]
fn period_is_capped_per_connector() {
    assert_eq!(HistoryRange::parse("max"), HistoryRange::Maximum);
    assert_eq!(
        HistoryRange::parse(" 365 "),
        HistoryRange::Days { days: 365 }
    );
    // a value from an older version, a typo or no days at all: the earlier default
    assert_eq!(HistoryRange::parse("viel"), HistoryRange::Days { days: 90 });
    assert_eq!(HistoryRange::parse("0"), HistoryRange::Days { days: 90 });
    // FinTS: the bank's storage period cuts "Maximum" further
    assert_eq!(
        HistoryRange::Maximum.days(ConnectorKind::FinTsGeneric),
        3650
    );
    // PSD2: an explicit start date beyond 90 days needs a fresh consent
    assert_eq!(HistoryRange::Maximum.days(ConnectorKind::EnableBanking), 90);
    // the start date never reaches the bank, or a refusal is tried again
    assert_eq!(
        HistoryRange::Maximum.days(ConnectorKind::TradeRepublic),
        3650
    );
    assert_eq!(HistoryRange::Maximum.days(ConnectorKind::Comdirect), 3650);
    // three years of transaction search
    assert_eq!(HistoryRange::Maximum.days(ConnectorKind::PayPal), 1090);
    // sends the start date and has no retry
    assert_eq!(HistoryRange::Maximum.days(ConnectorKind::Ffb), 730);
    let long = HistoryRange::Days { days: 5000 };
    assert_eq!(long.days(ConnectorKind::OpelDirektbank), 730);
    let short = HistoryRange::Days { days: 30 };
    assert_eq!(short.days(ConnectorKind::FinTsGeneric), 30);
}

#[test]
fn an_account_listed_recently_starts_no_earlier_than_90_days_back() {
    let today = date("2026-12-17");
    let start =
        |since: &str, listed_on: &str| history::since_after_listing(since, listed_on, today);
    // #3342: no booking for three years, listed yesterday: what banks show without an approval
    assert_eq!(start("2023-11-01", "2026-12-16"), "2026-09-18");
    // a start within those 90 days stays as it was
    assert_eq!(start("2026-12-05", "2026-12-16"), "2026-12-05");
    // not listed for months: from shortly before that listing, so the gap is closed
    assert_eq!(start("2025-01-01", "2026-05-01"), "2026-04-21");
    assert_eq!(start("2026-06-01", "2026-05-01"), "2026-06-01");
    // day of the last listing not known (state of an older version)
    assert_eq!(start("2023-11-01", ""), "2023-11-01");
}

#[test]
fn only_a_listing_from_the_accounts_own_start_records_its_day() {
    let today = date("2026-12-17");
    let ctx = |bounded: Option<&str>| ConnectContext {
        since_by_account: [("Q".to_string(), "2023-11-01".to_string())].into(),
        bounded_history_from: bounded.map(str::to_owned),
        ..Default::default()
    };
    let start = |ctx: &ConnectContext, done: bool, listed_on: &str| {
        history::listing_start(ctx, "Q", done, listed_on, today)
    };
    let at = |day: &str, records: bool| (day.to_string(), records);
    let plain = ctx(None);
    assert_eq!(start(&plain, true, "2026-12-16"), at("2026-09-18", true));
    // history never read completely: from its newest booking, as before
    assert_eq!(start(&plain, false, ""), at("2023-11-01", true));
    // a shorter period after months without a sync leaves out the gap: the day stays
    let week = ctx(Some("2026-12-10"));
    assert_eq!(start(&week, true, "2026-05-01"), at("2026-12-10", false));
    let quarter = ctx(Some("2026-09-18"));
    assert_eq!(start(&quarter, true, "2026-05-01"), at("2026-09-18", false));
    // a longer one reaches back past the account's own start
    let year = ctx(Some("2025-12-17"));
    assert_eq!(start(&year, true, "2026-12-16"), at("2025-12-17", true));
    // a switched-off account: its bookings are not stored
    let mut skipped = ctx(None);
    skipped.skipped_accounts.insert("Q".to_string());
    assert!(!start(&skipped, true, "2026-12-16").1);
}

/// #3342 after the update: the state of an older version has no listing day, and
/// the bank refuses the account's own start years back. 90 days record the day
/// (also in a full fetch, which resets `history_done`), the next sync starts there.
#[test]
fn an_account_without_a_listing_day_gets_one_from_90_days() {
    let today = date("2026-12-17");
    let ctx = |bounded: Option<&str>| ConnectContext {
        since_by_account: [("Q".to_string(), "2023-11-01".to_string())].into(),
        bounded_history_from: bounded.map(str::to_owned),
        ..Default::default()
    };
    let start = |ctx: &ConnectContext, done: bool, listed_on: &str| {
        history::listing_start(ctx, "Q", done, listed_on, today)
    };
    // without a shorter period: the start the bank refuses, as before
    assert_eq!(start(&ctx(None), true, "").0, "2023-11-01");
    let quarter = ctx(Some("2026-09-18"));
    assert_eq!(start(&quarter, true, ""), ("2026-09-18".to_string(), true));
    assert!(start(&quarter, false, "").1);
    // the next automatic sync, with the day of that listing
    assert_eq!(start(&ctx(None), true, "2026-12-17").0, "2026-09-18");
    // a shorter period than 90 days does not
    assert!(!start(&ctx(Some("2026-12-10")), true, "").1);
}

#[test]
fn an_unreadable_transactions_page_does_not_complete_the_listing() {
    use serde_json::json;
    let page = |p| enable_banking::transactions_page(p, false);
    // an unreadable body arrives as `Null`
    for bad in [serde_json::Value::Null, json!([]), json!("x")] {
        assert!(page(bad.clone()).is_err(), "{bad}");
    }
    // no list: read as empty, but it does not show that there are no bookings
    assert_eq!(page(json!({})).unwrap(), (None, None));
    assert_eq!(page(json!({"transactions": null})).unwrap(), (None, None));
    let (items, next) = page(json!({
        "transactions": [{"entry_reference": "1"}],
        "continuation_key": "k"
    }))
    .unwrap();
    assert_eq!(
        (items.map(|i| i.len()), next.as_deref()),
        (Some(1), Some("k"))
    );
    let last = page(json!({"transactions": [], "continuation_key": ""})).unwrap();
    assert_eq!(last, (Some(vec![]), None));
    // after a continuation key the bank promised more: a page without a list
    // is a failed one (the listing counts as cut off), a list of its own is fine
    let later = |p| enable_banking::transactions_page(p, true);
    assert!(later(json!({})).is_err());
    assert_eq!(
        later(json!({"transactions": []})).unwrap(),
        (Some(vec![]), None)
    );
}

#[test]
fn a_refused_start_date_is_tried_again_with_90_days() {
    let back = |n: i64| iso(today() - days(n));
    let bank = |code: &str| CoreError::Bank {
        code: code.into(),
        message: "Zeitraum ungültig".into(),
    };
    assert_eq!(
        history::retry_since(&back(3650), true, bank("400")).unwrap(),
        back(90)
    );
    // the bank's own non-numeric code
    assert_eq!(
        history::retry_since(&back(365), true, bank("Error")).unwrap(),
        back(90)
    );
    // within 90 days a shorter period would not help
    assert!(matches!(
        history::retry_since(&back(30), true, bank("400")),
        Err(CoreError::Bank { .. })
    ));
    // not a refused request: the error stands (a bare 200 says nothing either)
    for err in [
        bank("200"),
        bank("429"),
        bank("401"),
        bank("503"),
        CoreError::Protocol {
            message: "list incomplete".into(),
        },
        CoreError::Authentication {
            message: "abgelaufen".into(),
        },
        CoreError::Network {
            message: "offline".into(),
        },
    ] {
        assert!(history::retry_since(&back(3650), true, err).is_err());
    }
    // an ordinary sync does not try again: the bookings between would be skipped
    assert!(matches!(
        history::retry_since(&back(3650), false, bank("400")),
        Err(CoreError::Bank { .. })
    ));
    // names the date from which on bookings were fetched, so a gap is visible
    let w = history::refused_warning("DE00ACC", "2026-08-24");
    assert!(w.starts_with("DE00ACC: "), "{w}");
    assert!(w.contains("24.08.2026") && w.contains("fehlen"), "{w}");
}

#[test]
fn a_new_login_is_marked_for_a_full_fetch() {
    let (v, path) = demo_vault();
    let first = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "one".into())
        .unwrap();
    assert_eq!(
        v.pending_full_history(first).unwrap(),
        Some(HistoryRange::Maximum),
        "default: as far back as the bank delivers"
    );
    v.set_setting("sync.days_back".into(), "365".into())
        .unwrap();
    let second = v
        .add_fints_connection(
            "12030000".into(),
            "https://fints.example.com/fints".into(),
            String::new(),
            "two".into(),
            String::new(),
        )
        .unwrap();
    assert_eq!(
        v.pending_full_history(second).unwrap(),
        Some(HistoryRange::Days { days: 365 })
    );
    // the same login added again while it exists: nothing is marked anew
    {
        let db = v.db().unwrap();
        history::finish(&db, first, ConnectorKind::Comdirect, "max").unwrap();
    }
    let again = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "one".into())
        .unwrap();
    assert_eq!(again, first);
    assert_eq!(v.pending_full_history(first).unwrap(), None);
    // deleted: forgotten; added again: a new full fetch
    v.request_full_history(first, HistoryRange::Days { days: 30 })
        .unwrap();
    v.delete_bank_connection(first).unwrap();
    assert_eq!(v.pending_full_history(first).unwrap(), None);
    assert!(matches!(
        v.request_full_history(first, HistoryRange::Maximum),
        Err(CoreError::NotFound { .. })
    ));
    let revived = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "one".into())
        .unwrap();
    assert_eq!(revived, first);
    assert_eq!(
        v.pending_full_history(first).unwrap(),
        Some(HistoryRange::Days { days: 365 })
    );
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn only_a_full_user_sync_reaches_back_and_finishes_it() {
    let (v, path) = demo_vault();
    let conn = v
        .list_bank_connections()
        .unwrap()
        .into_iter()
        .find(|c| c.connector == ConnectorKind::VolksbankKasselGoettingen)
        .unwrap();
    let giro = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Musterbank Girokonto" && a.connection_id == Some(conn.id))
        .unwrap();
    let back = |n: i64| iso(today() - days(n));
    let since = |s: &SyncSession| s.clone_context().unwrap().since;
    // an existing login goes on from its newest bookings
    let incremental = since(&v.clone().begin_sync(conn.id, "pin".into(), true).unwrap());
    assert!(incremental > back(400));
    v.request_full_history(conn.id, HistoryRange::Days { days: 400 })
        .unwrap();
    // neither an automatic sync nor one of a single account reaches back
    let quiet = v
        .clone()
        .begin_quiet_sync(conn.id, "pin".into(), true)
        .unwrap();
    assert_eq!(since(&quiet), incremental);
    // a connector may try a refused start date again only in the full fetch
    assert!(!quiet.clone_context().unwrap().full_fetch);
    let account = v
        .clone()
        .begin_account_sync(giro.id, "pin".into(), true)
        .unwrap();
    assert!(since(&account) > back(400));
    // a full sync the user started does, for every account
    let s = v.clone().begin_sync(conn.id, "pin".into(), true).unwrap();
    let ctx = s.clone_context().unwrap();
    assert_eq!(ctx.since, back(400));
    assert!(ctx.full_fetch);
    assert!(ctx.since_by_account.values().all(|d| *d <= back(400)));
    let mut step = s.start().await.unwrap();
    while !matches!(step, SyncStep::Finished { .. }) {
        step = s.poll().await.unwrap();
    }
    // stored: the login goes on incrementally
    assert_eq!(v.pending_full_history(conn.id).unwrap(), None);
    let next = since(&v.clone().begin_sync(conn.id, "pin".into(), true).unwrap());
    assert!(next > back(400));
    let _ = std::fs::remove_file(path);
}

/// #3155: comdirect's API delivers no credit cards, FinTS does. The first FinTS
/// fetch has to reach back for them, not only to the giro's newest bookings.
#[test]
fn switching_comdirect_to_fints_fetches_the_whole_period_again() {
    let (v, path) = demo_vault();
    let id = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "one".into())
        .unwrap();
    let back = |n: i64| iso(today() - days(n));
    let card_start = || {
        let s = v.clone().begin_sync(id, "pin".into(), true).unwrap();
        s.clone_context().unwrap().since_for("card").to_string()
    };
    // the first fetch over the API is done: giro account with a recent booking
    v.cancel_full_history(id).unwrap();
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban)
             SELECT ?1, MIN(id), 'A1B2C3', 'Girokonto', 'DE10200411550123456789' FROM account_groups",
            [id],
        )
        .unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
             VALUES (?1, 'rest-1', ?2, -100)",
            rusqlite::params![db.last_insert_rowid(), back(2)],
        )
        .unwrap();
    }
    assert_eq!(card_start(), back(12));

    v.switch_comdirect_access(id).unwrap();
    assert_eq!(
        v.pending_full_history(id).unwrap(),
        Some(HistoryRange::Maximum)
    );
    assert_eq!(card_start(), back(3650));

    // back to the API: nothing is marked
    v.cancel_full_history(id).unwrap();
    v.switch_comdirect_access(id).unwrap();
    assert_eq!(v.pending_full_history(id).unwrap(), None);

    // a period the user already asked for stays
    let chosen = HistoryRange::Days { days: 90 };
    v.request_full_history(id, chosen).unwrap();
    v.switch_comdirect_access(id).unwrap();
    assert_eq!(v.pending_full_history(id).unwrap(), Some(chosen));
    // ... also when an API sync that read it ends after the switch (#3252)
    {
        let db = v.db().unwrap();
        let read = history::pending(&db, id).unwrap().unwrap();
        history::finish(&db, id, ConnectorKind::Comdirect, &read).unwrap();
    }
    assert_eq!(v.pending_full_history(id).unwrap(), Some(chosen));
    let _ = std::fs::remove_file(path);
}

#[test]
fn enable_banking_preserves_a_bounded_history_for_manual_and_quiet_syncs() {
    let (vault, path) = demo_vault();
    let id = vault
        .add_enable_banking_connection("DKB".into(), "DE".into(), "DKB".into(), "demo".into())
        .unwrap();
    vault
        .request_full_history(id, HistoryRange::Days { days: 30 })
        .unwrap();
    let floor = iso(today() - days(30));
    let manual = vault.clone().begin_sync(id, String::new(), true).unwrap();
    let quiet = vault
        .clone()
        .begin_quiet_sync(id, String::new(), true)
        .unwrap();
    assert_eq!(
        manual
            .clone_context()
            .unwrap()
            .bounded_history_from
            .as_deref(),
        Some(floor.as_str())
    );
    assert_eq!(
        quiet
            .clone_context()
            .unwrap()
            .bounded_history_from
            .as_deref(),
        Some(floor.as_str())
    );
    vault
        .request_full_history(id, HistoryRange::Maximum)
        .unwrap();
    let maximum = vault.clone().begin_sync(id, String::new(), true).unwrap();
    assert!(
        maximum
            .clone_context()
            .unwrap()
            .bounded_history_from
            .is_none()
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_full_fetch_asks_enable_banking_for_the_longest_history_again() {
    use crate::secret::SecretJson;
    use serde_json::{Value, json};
    let legacy = json!(["uid", "Giro", "DE00", "EUR"]);
    let state = SecretJson::encode(&json!({"session_id": "s", "accounts": [
        {"uid": "u1", "history_done": true},
        {"uid": "u2", "history_done": false},
        legacy,
    ]}))
    .unwrap();
    let reset: Value = history::state_for_full_fetch(state)
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(reset["accounts"][0]["history_done"], false);
    assert_eq!(reset["accounts"][1]["history_done"], false);
    assert_eq!(
        (&reset["session_id"], &reset["accounts"][2]),
        (&json!("s"), &legacy)
    );
    // nothing to ask again: the state stays as it is, an empty one too
    let other = json!({"system_id": "x", "accounts": [{"uid": "u", "history_done": false}]});
    let out = history::state_for_full_fetch(SecretJson::encode(&other).unwrap()).unwrap();
    assert_eq!(out.decode::<Value>().unwrap(), other);
    let empty = history::state_for_full_fetch(SecretJson::default()).unwrap();
    assert!(empty.is_empty());
}

#[test]
fn a_pending_full_fetch_can_be_called_off() {
    let (v, path) = demo_vault();
    let id = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "one".into())
        .unwrap();
    assert!(v.pending_full_history(id).unwrap().is_some());
    v.cancel_full_history(id).unwrap();
    assert_eq!(v.pending_full_history(id).unwrap(), None);
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_listed_period_grows_only_without_a_gap() {
    let day = |d: &str| crate::dates::parse_iso(d).unwrap();
    let first = history::ListedPeriod::after_listing(None, "2026-01-01", day("2026-06-01"));
    // not synced for months: from shortly before the last listing, not only 90 days back
    assert_eq!(
        first.next_start("2026-01-01", day("2026-12-01")),
        "2026-05-22"
    );
    // a listing that joins on keeps the earlier start
    let joined =
        history::ListedPeriod::after_listing(Some(&first), "2026-05-22", day("2026-12-01"));
    assert_eq!(
        joined.next_start("2026-01-01", day("2026-12-02")),
        "2026-09-03"
    );
    // one that leaves a gap does not
    let gap = history::ListedPeriod::after_listing(Some(&first), "2026-07-01", day("2026-12-01"));
    assert_eq!(
        gap.next_start("2026-01-01", day("2026-12-02")),
        "2026-01-01"
    );
}

#[tokio::test]
async fn bitcoin_de_full_history_stays_pending_while_incomplete_and_clears_when_done() {
    struct Stub(bool);
    #[async_trait::async_trait]
    impl BankConnector for Stub {
        async fn begin(&mut self, _ctx: &ConnectContext) -> CoreResult<Phase> {
            Ok(Phase::Ready)
        }
        async fn respond(
            &mut self,
            _ctx: &ConnectContext,
            _r: ChallengeResponse,
        ) -> CoreResult<Phase> {
            Ok(Phase::Ready)
        }
        async fn fetch(&mut self, _ctx: &ConnectContext) -> CoreResult<FetchResult> {
            Ok(FetchResult {
                history_incomplete: self.0,
                ..Default::default()
            })
        }
    }

    let path = crate::test_support::thread_temp_path("bitcoinde-full-history.db");
    let v = Vault::open(path.to_string_lossy().into(), vec![5u8; 32]).unwrap();
    let id = v
        .add_bank_connection(ConnectorKind::BitcoinDe, "Bitcoin.de".into(), "key".into())
        .unwrap();
    v.request_full_history(id, HistoryRange::Maximum).unwrap();

    let ctx = ConnectContext {
        connection_id: id,
        since: "2020-01-01".into(),
        ..Default::default()
    };
    let s1 = SyncSession::new(
        v.clone(),
        ConnectorKind::BitcoinDe,
        Box::new(Stub(true)),
        ctx.clone(),
        Some("max".into()),
    );
    let step1 = s1.start().await.unwrap();
    assert!(matches!(step1, SyncStep::Finished { summary } if summary.history_incomplete));
    assert_eq!(
        v.pending_full_history(id).unwrap(),
        Some(HistoryRange::Maximum),
        "pending full history must stay queued while Bitcoin.de reports history_incomplete"
    );

    let s2 = SyncSession::new(
        v.clone(),
        ConnectorKind::BitcoinDe,
        Box::new(Stub(false)),
        ctx,
        Some("max".into()),
    );
    let step2 = s2.start().await.unwrap();
    assert!(matches!(step2, SyncStep::Finished { summary } if !summary.history_incomplete));
    assert_eq!(v.pending_full_history(id).unwrap(), None);
    let _ = std::fs::remove_file(path);
}

#[test]
fn bitcoin_de_request_and_cancel_full_history_clear_ledger_cursors_and_keep_nonce_and_tracked() {
    let path = crate::test_support::thread_temp_path("bitcoinde-cursor-reset.db");
    let v = Vault::open(path.to_string_lossy().into(), vec![6u8; 32]).unwrap();
    let id = v
        .add_bank_connection(ConnectorKind::BitcoinDe, "Bitcoin.de".into(), "key".into())
        .unwrap();
    let seed = serde_json::json!({
        "last_nonce": 42_000,
        "tracked_currencies": ["btc", "eth"],
        "ledger_cursors": {
            "btc": { "datetime_start": "2025-01-01T00:00:00+00:00", "next_page": 51 }
        }
    })
    .to_string();
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET state_json = ?1 WHERE id = ?2",
            rusqlite::params![seed, id],
        )
        .unwrap();

    v.request_full_history(id, HistoryRange::Days { days: 365 })
        .unwrap();
    let raw: String = v
        .db()
        .unwrap()
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    let after_req: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(after_req["last_nonce"], 42_000);
    assert_eq!(
        after_req["tracked_currencies"],
        serde_json::json!(["btc", "eth"])
    );
    assert!(after_req.get("ledger_cursors").is_none());

    // Re-seed cursors, then cancel_full_history must clear them too.
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET state_json = ?1 WHERE id = ?2",
            rusqlite::params![seed, id],
        )
        .unwrap();
    v.cancel_full_history(id).unwrap();
    assert_eq!(v.pending_full_history(id).unwrap(), None);
    let raw: String = v
        .db()
        .unwrap()
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    let after_cancel: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(after_cancel["last_nonce"], 42_000);
    assert_eq!(
        after_cancel["tracked_currencies"],
        serde_json::json!(["btc", "eth"])
    );
    assert!(after_cancel.get("ledger_cursors").is_none());
    let _ = std::fs::remove_file(path);
}
