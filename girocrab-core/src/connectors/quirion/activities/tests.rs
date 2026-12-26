//! The wording is the bank's, every fund, number and amount is made up.

use super::*;
use crate::connectors::{
    FetchResult, RemoteAccount, RemoteHolding, RemoteTransaction, store_fetch,
};
use crate::models::{AccountKind, ConnectorKind, Holding};
use crate::vault::Vault;
use std::sync::Arc;

const WORLD: &str = "Muster(I)ETF-U.World U.ETF Reg.Shs USD dis o.N";
const OLD: &str = "Beispiel Fonds-Klima Nam.-Ant.UCI.ETF USD Dis.oN";
const NEW: &str = "Bsp.II-Klima Bear.Shs USD Dis. oN";
const WATER: &str = "Xtr.(IE) - Muster Asien Wasser Registered Shares 1C USD o.N";

struct Bank {
    _dir: crate::test_support::TempDir,
    v: Arc<Vault>,
    conn: i64,
}

fn bank() -> Bank {
    let dir = crate::test_support::TempDir::new("girocrab-quirion-activities");
    let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![8u8; 32]).unwrap();
    let conn = v
        .add_bank_connection(ConnectorKind::Quirion, String::new(), "login".into())
        .unwrap();
    Bank { _dir: dir, v, conn }
}

fn tx(date: &str, cents: i64, purpose: &str) -> RemoteTransaction {
    RemoteTransaction {
        account_ref: "liquid:1:10".into(),
        booking_date: date.into(),
        value_date: date.into(),
        amount_cents: cents,
        currency: "EUR".into(),
        purpose: purpose.into(),
        booking_text: "Umsatz".into(),
        ..Default::default()
    }
}

fn fetch(transactions: Vec<RemoteTransaction>, holdings: &[(&str, &str, f64)]) -> FetchResult {
    let account = |r: &str, kind| RemoteAccount {
        external_ref: r.into(),
        name: r.into(),
        owner: String::new(),
        iban: String::new(),
        account_number: r.into(),
        currency: "EUR".into(),
        kind,
        balance_cents: 0,
        balance_date: "2026-05-01".into(),
    };
    FetchResult {
        accounts: vec![
            account("liquid:1:10", AccountKind::Checking),
            account("depot:1:10", AccountKind::Brokerage),
            account("liquid:1:20", AccountKind::Checking),
            account("depot:1:20", AccountKind::Brokerage),
        ],
        holdings: holdings
            .iter()
            .map(|(isin, name, quantity)| RemoteHolding {
                classification: Default::default(),
                direct_crypto: false,
                account_ref: "depot:1:10".into(),
                holding: Holding {
                    isin: (*isin).into(),
                    name: (*name).into(),
                    quantity: *quantity,
                    ..Default::default()
                },
            })
            .collect(),
        holdings_fetched: vec!["depot:1:10".into()],
        transactions,
        ..Default::default()
    }
}

impl Bank {
    fn store(&self, transactions: Vec<RemoteTransaction>, holdings: &[(&str, &str, f64)]) {
        let data = fetch(transactions, holdings);
        store_fetch(&self.v, ConnectorKind::Quirion, self.conn, data).unwrap();
    }

    fn of(&self, depot: &str) -> Vec<SecurityTransaction> {
        let accounts = self.v.list_accounts().unwrap();
        let id = accounts.iter().find(|a| a.name == depot).unwrap().id;
        let mut list = self.v.list_security_transactions(id).unwrap();
        list.reverse();
        list
    }

    fn rows(&self) -> Vec<SecurityTransaction> {
        self.of("depot:1:10")
    }
}

#[test]
fn a_purpose_ending_in_on_only_matches_at_a_word_boundary() {
    assert_eq!(parse("1,5 Amazon", "", "Umsatz", -1_500), None);
    assert_eq!(parse("1,5 MusteroN", "", "Umsatz", -1_500), None);
    assert!(parse(&format!("1,5 {OLD}"), "", "Umsatz", -1_500).is_some());
    assert!(parse("1,5 Muster oN", "", "Umsatz", -1_500).is_some());
    let b = bank();
    b.store(
        vec![
            tx("2026-01-05", -1_500, "1,5 Amazon"),
            tx("2026-01-06", -2_000, &format!("2 {WORLD}")),
        ],
        &[("IE00B0000001", "Muster World", 2.0)],
    );
    let rows = b.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].direction, rows[0].value_cents), (D::Buy, 2_000));
}

/// The old word-boundary rule stored a trade from "1,5 Amazon" (it ends in
/// "oN"). Reconciliation must withdraw that obsolete depot row without
/// deleting the cash booking it came from.
#[test]
fn a_purpose_rejected_by_the_new_rule_withdraws_its_obsolete_activity() {
    use rusqlite::params;
    let b = bank();
    b.store(
        vec![
            tx("2026-01-05", -1_500, "1,5 Amazon"),
            tx("2026-01-06", -2_000, &format!("2 {WORLD}")),
        ],
        &[("IE00B0000001", "Muster World", 2.0)],
    );
    let (cash, _depot) = {
        let db = b.v.db().unwrap();
        let cash: i64 = db
            .query_row(
                "SELECT id FROM transactions WHERE amount_cents = -1500",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let depot: i64 = db
            .query_row(
                "SELECT id FROM accounts WHERE external_ref = 'depot:1:10'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        // the derived row an older version wrote for that booking
        db.execute(
            "INSERT INTO security_transactions(account_id, external_id, booking_date, isin, name,
                    direction, quantity, price_cents, currency, value_cents, booking_text,
                    cash_transaction_id)
             VALUES (?1, 'umsatz:2026-01-05:buy:1.5:-1500:1:Amazon', '2026-01-05', '', 'Amazon',
                    'buy', 1.5, 1000, 'EUR', 1500, 'Kauf', ?2)",
            params![depot, cash],
        )
        .unwrap();
        (cash, depot)
    };
    assert_eq!(b.rows().len(), 2);

    derive(&b.v.db().unwrap(), b.conn).unwrap();
    let rows = b.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].value_cents, 2_000);
    let cash_left: i64 =
        b.v.db()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM transactions WHERE id = ?1 AND deleted_ms IS NULL",
                [cash],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(cash_left, 1, "the cash booking stays");
    derive(&b.v.db().unwrap(), b.conn).unwrap();
    assert_eq!(b.rows().len(), 1, "withdrawing is idempotent");
}

/// A manual rename of the booking text changes the id the rule would derive,
/// but the activity already linked to that booking must stay live.
#[test]
fn editing_a_booking_name_keeps_its_linked_activity() {
    let b = bank();
    b.store(
        vec![tx("2026-01-05", -1_500, &format!("1,5 {WORLD}"))],
        &[("IE00B0000001", "Muster World", 1.5)],
    );
    let rows = b.rows();
    assert_eq!(rows.len(), 1);
    let cash = rows[0].cash_transaction_id.unwrap();
    b.v.update_transaction_text(cash, String::new(), "1,5 Neuer Name oN".into())
        .unwrap();
    derive(&b.v.db().unwrap(), b.conn).unwrap();
    assert_eq!(
        b.rows(),
        rows,
        "the linked activity stays, no second one is written"
    );
    derive(&b.v.db().unwrap(), b.conn).unwrap();
    assert_eq!(b.rows(), rows, "keeping is idempotent");
}

/// A manual edit that makes a trade purpose unparseable preserves its depot
/// activity (the user cannot get it back from the bank), while an unedited
/// purpose rejected by the stricter rule still loses its obsolete row.
#[test]
fn a_manual_text_edit_keeps_its_activity_while_an_unedited_rejection_withdraws_it() {
    use rusqlite::params;
    let b = bank();
    b.store(
        vec![
            tx("2026-01-05", -1_500, "1,5 Amazon"),
            tx("2026-01-06", -2_000, &format!("2 {WORLD}")),
        ],
        &[("IE00B0000001", "Muster World", 2.0)],
    );
    let (cash_amazon, cash_world, _depot, world_id) = {
        let db = b.v.db().unwrap();
        let cash_amazon: i64 = db
            .query_row(
                "SELECT id FROM transactions WHERE amount_cents = -1500",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let cash_world: i64 = db
            .query_row(
                "SELECT id FROM transactions WHERE amount_cents = -2000",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let (depot, world_id): (i64, String) = db
            .query_row(
                "SELECT s.account_id, s.external_id FROM security_transactions s
                   JOIN transactions t ON t.id = s.cash_transaction_id
                  WHERE t.id = ?1",
                [cash_world],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        // the derived row an older version wrote for the rejected purpose
        db.execute(
            "INSERT INTO security_transactions(account_id, external_id, booking_date, isin, name,
                    direction, quantity, price_cents, currency, value_cents, booking_text,
                    cash_transaction_id)
             VALUES (?1, 'umsatz:2026-01-05:buy:1.5:-1500:1:Amazon', '2026-01-05', '', 'Amazon',
                    'buy', 1.5, 1000, 'EUR', 1500, 'Kauf', ?2)",
            params![depot, cash_amazon],
        )
        .unwrap();
        (cash_amazon, cash_world, depot, world_id)
    };
    assert_eq!(b.rows().len(), 2);

    b.v.update_transaction_text(cash_world, String::new(), "Mein Fondskauf".into())
        .unwrap();
    derive(&b.v.db().unwrap(), b.conn).unwrap();
    let rows = b.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].external_id, world_id);
    assert_eq!(rows[0].value_cents, 2_000);
    derive(&b.v.db().unwrap(), b.conn).unwrap();
    assert_eq!(b.rows(), rows, "keeping and withdrawing are idempotent");
    {
        let db = b.v.db().unwrap();
        let cash_left: i64 = db
            .query_row(
                "SELECT count(*) FROM transactions WHERE id = ?1 AND deleted_ms IS NULL",
                [cash_amazon],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cash_left, 1, "the cash booking stays");

        // deleting the edited booking still takes its activity along
        db.execute(
            "UPDATE transactions SET deleted_ms = 1 WHERE id = ?1",
            [cash_world],
        )
        .unwrap();
    }
    derive(&b.v.db().unwrap(), b.conn).unwrap();
    assert!(b.rows().is_empty());
}

#[test]
fn every_kind_of_booking_becomes_one_activity_of_its_own_portfolio() {
    let b = bank();
    let mut correction = tx("2026-06-01", 25, "");
    correction.counterparty = "Taxation correction".into();
    let all = vec![
        tx("2026-01-05", -1_000_00, &format!("10,5 {WORLD}")),
        // without the space, as the bank writes it at times
        tx("2026-02-05", 48_00, &format!("0,5{WORLD}")),
        tx("2026-03-05", 13_57, &format!("Bardividende {WORLD}")),
        tx("2026-04-05", -1_50, &format!("Steuerereignisse {WORLD}")),
        tx(
            "2026-05-05",
            -8_88,
            "Vermögensverwaltungshonorar 4711, 01.02.2017 - 28.02.2017",
        ),
        correction,
        tx("2026-06-04", 111_00, "Sparrate Muster"),
        tx("2026-06-05", 22_00, "2026 Geschenk von Oma"),
    ];
    let position = [("IE00B0000001", "Muster World", 10.0)];
    b.store(all.clone(), &position);
    let rows = b.rows();
    let got: Vec<_> = rows
        .iter()
        .map(|t| (t.direction, t.value_cents, t.isin.as_str(), t.name.as_str()))
        .collect();
    let (isin, name) = ("IE00B0000001", "Muster World");
    assert_eq!(
        got,
        [
            (D::Buy, 1_000_00, isin, name),
            (D::Sell, 48_00, isin, name),
            (D::Dividend, 13_57, isin, name),
            (D::Tax, 1_50, isin, name),
            (D::Fee, 8_88, "", "Vermögensverwaltungshonorar"),
            (D::TaxRefund, 25, "", "Steuerkorrektur"),
        ]
    );
    assert_eq!((rows[0].quantity, rows[0].price_cents), (10.5, 95_24));
    assert!(rows[2].net_only);
    assert!(rows.iter().all(|t| t.cash_transaction_id.is_some()));
    assert!(b.of("depot:1:20").is_empty());

    b.store(all, &position);
    assert_eq!(b.rows(), rows, "a second fetch changes nothing");
}

#[test]
fn a_reversed_trade_is_gone_and_one_booked_again_counts() {
    let b = bank();
    let buy = format!("1,5 {WORLD}");
    b.store(vec![tx("2026-01-05", -144_00, &buy)], &[]);
    assert_eq!(b.rows().len(), 1);
    let storno = tx("2026-02-05", 144_00, &format!("Storno {buy}"));
    b.store(vec![storno], &[]);
    assert!(b.rows().is_empty());
    b.store(
        vec![tx("2026-02-05", -144_00, &buy)],
        &[("IE00B0000001", "Muster World", 1.5)],
    );
    let rows = b.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].booking_date, "2026-02-05");
    assert_eq!(rows[0].isin, "IE00B0000001", "the reversal is no sale");
}

#[test]
fn the_isin_comes_from_the_units_of_a_merged_fund_and_from_the_same_words() {
    let b = bank();
    let all = vec![
        tx("2026-01-05", -800_00, &format!("80 {OLD}")),
        tx("2026-01-07", 11_00, &format!("Bardividende {OLD}")),
        // the units came over from the old fund without a booking
        tx("2026-02-05", 99_00, &format!("9,75 {NEW}")),
        // a trade is missing: the units do not add up, the name does
        tx("2026-02-06", -33_00, &format!("3 {WATER}")),
    ];
    let positions = [
        ("IE00B0000002", "Beispiel Klima UCITS ETF (D)", 70.25),
        ("IE00B0000003", "X Muster Asien Wasser UCITS ETF", 17.5),
    ];
    b.store(all, &positions);
    let isins: Vec<_> = b.rows().into_iter().map(|t| t.isin).collect();
    let (merged, water) = ("IE00B0000002", "IE00B0000003");
    assert_eq!(isins, [merged, merged, merged, water]);

    // sold later: what was found stays
    b.store(vec![tx("2026-03-05", 700_00, &format!("70,25 {NEW}"))], &[]);
    let rows = b.rows();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[4].isin, merged);
}

const KLIMA: &str = "Muster Klima U.ETF Registered Shares o.N";
const WASSER: &str = "Muster Wasser U.ETF Registered Shares o.N";
const BOTH: [(&str, &str, f64); 2] = [
    ("IE00B0000004", "Muster Klima UCITS ETF", 15.0),
    ("IE00B0000005", "Muster Wasser UCITS ETF", 10.0),
];

/// ISIN per activity, oldest first.
fn found(b: &Bank) -> Vec<String> {
    b.rows().into_iter().map(|t| t.isin).collect()
}

#[test]
fn units_never_swap_two_funds_their_names_tell_apart() {
    let b = bank();
    // of both funds a part is missing: the units of each speak for the other one
    let part = vec![
        tx("2026-01-05", -101_00, &format!("10 {KLIMA}")),
        tx("2026-01-08", -151_00, &format!("15 {WASSER}")),
    ];
    b.store(part, &BOTH);
    assert_eq!(found(&b), ["", ""]);
    // with the rest name and units agree
    let rest = vec![
        tx("2026-01-09", -50_00, &format!("5 {KLIMA}")),
        tx("2026-01-10", 50_00, &format!("5 {WASSER}")),
    ];
    b.store(rest, &BOTH);
    let (klima, wasser) = (BOTH[0].0, BOTH[1].0);
    assert_eq!(found(&b), [klima, wasser, klima, wasser]);
}

#[test]
fn an_isin_found_through_units_gives_way_to_a_name() {
    let b = bank();
    // the only position whose units fit, under a name that says nothing
    let buy = tx("2026-01-05", -101_00, &format!("10 {WORLD}"));
    let position = [("IE00B0000005", "Muster Wasser UCITS ETF", 10.0)];
    b.store(vec![buy], &position);
    assert_eq!(found(&b), ["IE00B0000005"]);
    b.store(
        vec![tx("2026-01-09", -40_00, &format!("4 {WASSER}"))],
        &[("IE00B0000005", "Muster Wasser UCITS ETF", 11.0)],
    );
    assert_eq!(found(&b), ["", "IE00B0000005"]);
}

#[test]
fn a_fund_with_an_isin_of_its_own_keeps_it_after_a_merger() {
    let b = bank();
    let buy = tx("2026-01-05", -800_00, &format!("80 {OLD}"));
    b.store(vec![buy], &[("LU0000000001", "Alt", 80.0)]);
    let sale = tx("2026-02-05", 99_00, &format!("9,75 {NEW}"));
    b.store(vec![sale], &[("IE00B0000002", "Neu", 70.25)]);
    assert_eq!(found(&b), ["LU0000000001", "IE00B0000002"]);
}

#[test]
fn a_reversal_takes_back_the_latest_booking_and_alone_says_nothing_about_units() {
    let b = bank();
    let buy = format!("5 {WORLD}");
    b.store(
        vec![
            tx("2026-01-05", -50_00, &buy),
            tx("2026-01-12", -50_00, &buy),
            tx("2026-01-15", 50_00, &format!("Storno {buy}")),
            // what it takes back is older than the stored bookings
            tx("2026-01-16", 21_00, &format!("Storno 2 {WORLD}")),
        ],
        &[("IE00B0000001", "Eins", 5.0)],
    );
    let rows = b.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].booking_date.as_str(), rows[0].isin.as_str()),
        ("2026-01-05", "IE00B0000001")
    );
}

#[test]
fn an_ambiguous_position_gets_no_isin() {
    let b = bank();
    b.store(
        vec![tx("2026-01-05", -50_00, &format!("5 {WORLD}"))],
        &[("IE00B0000001", "Eins", 5.0), ("IE00B0000002", "Zwei", 5.0)],
    );
    let rows = b.rows();
    assert_eq!((rows[0].isin.as_str(), rows[0].name.as_str()), ("", WORLD));
}

#[test]
fn a_fund_without_a_trade_is_found_by_its_words() {
    let b = bank();
    let text = "Bardividende Muster Wasser U.ETF Registered Shares o.N";
    let paid = tx("2026-03-05", 13_57, text);
    b.store(
        vec![paid],
        &[("IE00B0000001", "Muster Wasser UCITS ETF", 10.0)],
    );
    assert_eq!(found(&b), ["IE00B0000001"]);
}

/// The second of two equal bookings takes the place of the first.
#[test]
fn deleting_one_of_two_equal_bookings_leaves_one_activity() {
    let b = bank();
    let buy = |id: &str| RemoteTransaction {
        external_id: id.into(),
        ..tx("2026-01-05", -1_000_00, &format!("10,5 {WORLD}"))
    };
    b.store(vec![buy("a"), buy("b")], &[]);
    assert_eq!(b.rows().len(), 2);
    let sql = "UPDATE transactions SET deleted_ms = 1 WHERE external_id = 'a'";
    b.v.db().unwrap().execute(sql, []).unwrap();
    b.store(vec![], &[]);
    assert_eq!(b.rows().len(), 1);
    b.store(vec![], &[]);
    assert_eq!(b.rows().len(), 1);
}

#[test]
fn a_deleted_booking_takes_its_activity_along() {
    let b = bank();
    b.store(vec![tx("2026-01-05", -50_00, &format!("5 {WORLD}"))], &[]);
    b.v.db()
        .unwrap()
        .execute("UPDATE transactions SET deleted_ms = 1", [])
        .unwrap();
    derive(&b.v.db().unwrap(), b.conn).unwrap();
    assert!(b.rows().is_empty());
}

/// Every row with its stamps, so a silent rewrite shows as well.
fn stamps(v: &Vault) -> Vec<(String, String, i64, Option<i64>)> {
    v.db()
        .unwrap()
        .prepare(
            "SELECT external_id, isin, changed_ms, deleted_ms FROM security_transactions ORDER BY id",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Opens the vault again as a version without these rules left it: the bookings alone.
fn update(b: Bank) -> Bank {
    b.v.db()
        .unwrap()
        .execute_batch(
            "DELETE FROM security_transactions; DELETE FROM settings WHERE key = 'activities.version'",
        )
        .unwrap();
    reopen(b)
}

fn reopen(b: Bank) -> Bank {
    let Bank { _dir, v, conn } = b;
    drop(v);
    let v = Vault::open(_dir.join("v.db").to_string_lossy().into(), vec![8u8; 32]).unwrap();
    Bank { _dir, v, conn }
}

fn bought_and_sold() -> Vec<RemoteTransaction> {
    vec![
        tx("2026-01-05", -500_00, &format!("5 {WORLD}")),
        tx("2026-02-05", 111_00, &format!("1 {WORLD}")),
        // twice the same line on one day
        tx("2026-03-05", 11_00, &format!("Bardividende {WORLD}")),
        tx("2026-03-05", 11_00, &format!("Bardividende {WORLD}")),
    ]
}

const POSITION: [(&str, &str, f64); 1] = [("IE00B0000001", "Muster World", 4.0)];

#[test]
fn bookings_an_earlier_version_stored_count_when_the_vault_opens() {
    let b = bank();
    b.store(bought_and_sold(), &POSITION);
    let b = update(b);
    let first = stamps(&b.v);
    assert_eq!(first.len(), 4);
    assert!(first.iter().all(|r| r.1 == "IE00B0000001"));
    let b = reopen(b);
    assert_eq!(stamps(&b.v), first, "opening again changes nothing");
    b.store(vec![], &POSITION);
    assert_eq!(stamps(&b.v), first, "nor does the next fetch");
}

#[test]
fn two_devices_that_read_their_old_bookings_keep_one_row_per_booking() {
    let merge = |from: &Bank, into: &Bank| {
        let path: String = from._dir.join("copy.db").to_string_lossy().into();
        let _ = std::fs::remove_file(&path);
        from.v.write_snapshot(path.clone()).unwrap();
        into.v.merge_other_vault(path, vec![8u8; 32]).unwrap();
    };
    let (a, b) = (bank(), bank());
    a.store(bought_and_sold(), &POSITION);
    merge(&a, &b);
    let (a, b) = (update(a), update(b));
    for _ in 0..2 {
        merge(&a, &b);
        merge(&b, &a);
    }
    let (on_a, on_b) = (stamps(&a.v), stamps(&b.v));
    assert_eq!((on_a.len(), on_b.len()), (4, 4));
    let (a, b) = (reopen(a), reopen(b));
    merge(&a, &b);
    merge(&b, &a);
    assert_eq!((stamps(&a.v), stamps(&b.v)), (on_a, on_b));
}
