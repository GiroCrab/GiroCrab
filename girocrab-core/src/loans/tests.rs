use super::*;

pub(super) fn setup(anchor: &str, balance: i64, ppm: Option<i64>, expr: &str) -> LoanSetup {
    LoanSetup {
        name: "Autokredit".into(),
        original_cents: Some(15_000_00),
        anchor_date: anchor.into(),
        anchor_balance_cents: balance,
        interest_rate_ppm: ppm,
        match_expr: expr.into(),
    }
}

pub(super) fn temp_vault() -> (Arc<Vault>, crate::test_support::TempDir) {
    let dir = crate::test_support::TempDir::new("girocrab-loans");
    let p = dir.join("loans.db");
    let v = Vault::open(p.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
    (v, dir)
}

use std::sync::Arc;

/// Giro account with three car-loan rates, a supermarket booking and a
/// salary; returns (giro id, [rate ids], rewe id).
pub(super) fn seed(v: &Vault) -> (i64, Vec<i64>, i64) {
    let db = v.db().unwrap();
    db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
        .unwrap();
    let g = db.last_insert_rowid();
    db.execute(
        "INSERT INTO accounts(group_id, external_ref, name, kind, iban) VALUES (?1, 'giro', 'Giro', 'checking', 'DE02120300000000202051')",
        [g],
    )
    .unwrap();
    let giro = db.last_insert_rowid();
    let mut rates = vec![];
    for (i, d) in ["2026-08-01", "2026-09-01", "2026-10-01"]
        .iter()
        .enumerate()
    {
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (?1, ?2, ?3, -30000, 'Autobank AG', 'Rate Kreditvertrag 4711')",
            params![giro, format!("r{i}"), d],
        )
        .unwrap();
        rates.push(db.last_insert_rowid());
    }
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
         VALUES (?1, 'rewe', '2026-09-15', -5000, 'REWE', 'Einkauf')",
        [giro],
    )
    .unwrap();
    let rewe = db.last_insert_rowid();
    (giro, rates, rewe)
}

pub(super) fn balance(v: &Vault, id: i64) -> (i64, String, Option<i64>) {
    let a = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == id)
        .unwrap();
    (a.balance_cents, a.balance_date, a.initial_balance_cents)
}

#[test]
fn status_without_interest_counts_payments_after_the_anchor() {
    let s = setup("2026-08-01", 8_400_00, None, "");
    let st = compute_status(
        &s,
        &[
            ("2026-08-01".into(), -300_00),
            ("2026-09-01".into(), -300_00),
            ("2026-10-01".into(), -300_00),
        ],
    );
    assert_eq!(st.remaining_cents, 7_800_00);
    assert_eq!(st.payment_count, 2);
    assert_eq!(st.before_anchor_count, 1);
    assert_eq!(st.paid_cents, 600_00);
    assert_eq!(st.principal_cents, 600_00);
    assert_eq!(st.interest_cents, 0);
    assert_eq!(st.as_of_date, "2026-10-01");
    assert_eq!(st.last_payment_cents, Some(300_00));
    assert_eq!(st.months_left, Some(26));
}

#[test]
fn status_with_interest_only_counts_principal() {
    // 6 % p.a. on 10,000.00 for 30 days = 49.32 interest
    let s = setup("2026-01-01", 10_000_00, Some(60_000), "");
    let st = compute_status(&s, &[("2026-01-31".into(), -500_00)]);
    assert_eq!(st.interest_cents, 4_932);
    assert_eq!(st.principal_cents, 500_00 - 4_932);
    assert_eq!(st.remaining_cents, 10_000_00 + 4_932 - 500_00);
    // a payment below the monthly interest never pays the loan off
    let st = compute_status(&s, &[("2026-01-31".into(), -40_00)]);
    assert_eq!(st.months_left, None);
    // no payment yet: balance is the Stand
    let st = compute_status(&s, &[]);
    assert_eq!(st.remaining_cents, 10_000_00);
    assert_eq!(st.as_of_date, "2026-01-01");
    assert_eq!(st.months_left, None);
}

#[test]
fn overpaid_loan_stops_at_zero() {
    let s = setup("2026-01-01", 100_00, None, "");
    let st = compute_status(&s, &[("2026-02-01".into(), -300_00)]);
    assert_eq!(st.remaining_cents, 0);
    assert_eq!(st.months_left, Some(0));
}

#[test]
fn incoming_payout_increases_the_debt() {
    let s = setup("2026-01-01", 1_000_00, None, "");
    let st = compute_status(&s, &[("2026-02-01".into(), 500_00)]);
    assert_eq!(st.remaining_cents, 1_500_00);
}

#[test]
fn validation() {
    let ok = setup("2026-08-01", 1, None, "");
    assert!(validate(&ok).is_ok());
    for bad in [
        LoanSetup {
            name: "  ".into(),
            ..ok.clone()
        },
        LoanSetup {
            anchor_date: "2026-13-01".into(),
            ..ok.clone()
        },
        LoanSetup {
            anchor_date: "2999-01-01".into(),
            ..ok.clone()
        },
        LoanSetup {
            anchor_balance_cents: -1,
            ..ok.clone()
        },
        LoanSetup {
            original_cents: Some(0),
            ..ok.clone()
        },
        LoanSetup {
            interest_rate_ppm: Some(300_001),
            ..ok.clone()
        },
        LoanSetup {
            match_expr: "(Autobank".into(),
            ..ok.clone()
        },
        LoanSetup {
            match_expr: "category:Auto".into(),
            ..ok.clone()
        },
    ] {
        assert!(validate(&bad).is_err(), "{bad:?}");
    }
    // a 0 % rate is stored as "no rate", the name is trimmed
    let v = validate(&LoanSetup {
        name: " Auto ".into(),
        interest_rate_ppm: Some(0),
        ..ok
    })
    .unwrap();
    assert_eq!(v.name, "Auto");
    assert_eq!(v.interest_rate_ppm, None);
}

#[test]
fn rule_links_rates_and_drives_the_account_balance() {
    let (v, _dir) = temp_vault();
    let (giro, rates, rewe) = seed(&v);
    let s = setup("2026-08-01", 8_400_00, None, "Autobank");
    let preview = v.preview_manual_loan(None, s.clone(), 10).unwrap();
    assert_eq!(preview.match_count, 3);
    assert_eq!(preview.status.remaining_cents, 7_800_00);
    // The limit cuts the listed bookings (newest first), never count or status.
    let first = v.preview_manual_loan(None, s.clone(), 1).unwrap();
    assert_eq!(first.match_count, 3);
    assert_eq!(first.status, preview.status);
    let listed: Vec<i64> = first.matches.iter().map(|b| b.id).collect();
    assert_eq!(listed, [rates[2]]);
    assert_eq!(first.matches[0].counterparty, "Autobank AG");

    let loan = v.create_manual_loan(s).unwrap();
    assert_eq!(
        balance(&v, loan),
        (-7_800_00, "2026-10-01".into(), Some(15_000_00))
    );
    let acc = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == loan)
        .unwrap();
    assert_eq!(acc.kind, AccountKind::Loan);
    assert_eq!(acc.connection_id, None);
    let loans = v.list_manual_loans().unwrap();
    assert_eq!(loans.len(), 1);
    assert_eq!(loans[0].status, preview.status);
    let links = v.list_loan_links().unwrap();
    assert_eq!(links.len(), 3);
    assert!(links.iter().all(|l| l.by_rule && l.loan_account_id == loan));

    // loan view lists the Giro rates, classified as loan flow
    let page = v
        .list_transactions(BookingFilter {
            account_ids: vec![loan],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.transactions.len(), 3);
    assert!(
        page.transactions
            .iter()
            .all(|b| b.flow == crate::merchants::FlowKind::Loan)
    );
    assert_eq!(page.consumption_cents, 0);
    // the Giro view is unchanged
    let page = v
        .list_transactions(BookingFilter {
            account_ids: vec![giro],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.transactions.len(), 4);

    // unlink a rate by hand: it stays unlinked when rules run again
    v.set_booking_loan(rates[2], None).unwrap();
    v.apply_rules(false).unwrap();
    assert_eq!(balance(&v, loan).0, -8_100_00);
    assert_eq!(v.list_loan_links().unwrap().len(), 2);
    // link a non-matching booking by hand (e.g. a Sondertilgung)
    v.set_booking_loan(rewe, Some(loan)).unwrap();
    assert_eq!(balance(&v, loan).0, -8_050_00);
    // undo both
    v.set_booking_loan(rewe, None).unwrap();
    v.set_booking_loan(rates[2], Some(loan)).unwrap();
    assert_eq!(balance(&v, loan).0, -7_800_00);

    // a new import is linked automatically
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (?1, 'r3', '2026-11-01', -30000, 'Autobank AG', 'Rate')",
            [giro],
        )
        .unwrap();
        Vault::apply_rules_inner(&db, true).unwrap();
    }
    assert_eq!(balance(&v, loan).0, -7_500_00);

    // new Stand from the annual statement
    v.set_loan_anchor(loan, "2026-10-31".into(), 7_700_00)
        .unwrap();
    assert_eq!(
        balance(&v, loan),
        (-7_400_00, "2026-11-01".into(), Some(15_000_00))
    );
    let st = &v.list_manual_loans().unwrap()[0].status;
    assert_eq!(st.payment_count, 1);
    assert_eq!(st.before_anchor_count, 3);

    // changing the expression drops rule links, keeps hand-made ones
    let mut s2 = v.list_manual_loans().unwrap()[0].setup.clone();
    s2.match_expr = "Kreditvertrag".into();
    v.update_manual_loan(loan, s2.clone()).unwrap();
    let links = v.list_loan_links().unwrap();
    assert_eq!(links.len(), 3); // r3 has no "Kreditvertrag", rates[2] is manual now
    assert!(
        links
            .iter()
            .any(|l| l.transaction_id == rates[2] && !l.by_rule)
    );
    s2.match_expr = String::new();
    v.update_manual_loan(loan, s2).unwrap();
    assert_eq!(v.list_loan_links().unwrap().len(), 1);

    drop(v);
}

/// Unlinking one booking asks the loans' expressions about this one only (#2957).
#[test]
fn unlinking_a_booking_links_no_other_one() {
    let (v, _dir) = temp_vault();
    let (giro, rates, _) = seed(&v);
    let loan = v
        .create_manual_loan(setup("2026-07-31", 8_400_00, None, "Kreditvertrag"))
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (?1, 'r3', '2026-11-01', -30000, 'Autobank AG', 'Rate Kreditvertrag 4711')",
            [giro],
        )
        .unwrap();
    v.set_booking_loan(rates[2], None).unwrap();
    let links = v.list_loan_links().unwrap();
    let mut linked: Vec<i64> = links.iter().map(|l| l.transaction_id).collect();
    linked.sort_unstable();
    assert_eq!(linked, rates[..2]);
    assert_eq!(balance(&v, loan).0, -7_800_00);
}

#[test]
fn bookings_of_loan_accounts_cannot_be_linked() {
    let (v, _dir) = temp_vault();
    let (_, rates, _) = seed(&v);
    let loan = v
        .create_manual_loan(setup("2026-08-01", 1_000_00, None, ""))
        .unwrap();
    let other = v
        .create_manual_loan(setup("2026-08-01", 1_000_00, None, ""))
        .unwrap();
    let loan_tx = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents) VALUES (?1, 'x', '2026-09-01', 100)",
            [loan],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    assert!(v.set_booking_loan(loan_tx, Some(other)).is_err());
    assert!(v.set_booking_loan(rates[0], Some(9999)).is_err());
    assert!(v.set_booking_loan(9999, Some(loan)).is_err());
    // moving a booking between loans refreshes both
    v.set_booking_loan(rates[1], Some(loan)).unwrap();
    assert_eq!(balance(&v, loan).0, -700_00);
    v.set_booking_loan(rates[1], Some(other)).unwrap();
    assert_eq!(balance(&v, loan).0, -1_000_00);
    assert_eq!(balance(&v, other).0, -700_00);
    drop(v);
}

#[test]
fn deleting_the_paying_account_refreshes_the_loan() {
    let (v, _dir) = temp_vault();
    let (giro, _, _) = seed(&v);
    let loan = v
        .create_manual_loan(setup("2026-07-31", 8_400_00, None, "Autobank"))
        .unwrap();
    assert_eq!(balance(&v, loan).0, -7_500_00);
    // archiving keeps the rates (GiroCrab/GiroCrab#65)
    v.set_account_archived(giro, true).unwrap();
    assert_eq!(balance(&v, loan).0, -7_500_00);
    v.delete_account(giro).unwrap();
    assert_eq!(balance(&v, loan).0, -8_400_00);
    assert!(v.list_loan_links().unwrap().is_empty());
    // deleting the loan removes its terms
    v.set_account_archived(loan, true).unwrap();
    v.delete_account(loan).unwrap();
    assert!(v.list_manual_loans().unwrap().is_empty());
    drop(v);
}

/// However payments are deleted, they no longer count towards the loan.
#[test]
fn deleting_payments_in_the_booking_list_or_with_their_bank_refreshes_the_loan() {
    type Delete = fn(&Vault, i64, i64);
    let ways: [Delete; 3] = [
        |v, _, rate| assert_eq!(v.delete_bookings(vec![rate]).unwrap(), 1),
        |v, giro, rate| {
            // a booking of the bank: the bank may bring it back
            let sql = "INSERT INTO bank_connections(id, connector, display_name, login_name)
                       VALUES (77, 'fints:1', 'B', 'x')";
            v.db().unwrap().execute(sql, []).unwrap();
            let sql = "UPDATE accounts SET connection_id = 77 WHERE id = ?1";
            v.db().unwrap().execute(sql, [giro]).unwrap();
            assert_eq!(v.delete_bookings(vec![rate]).unwrap(), 1);
        },
        |v, giro, _| {
            let sql = "INSERT INTO bank_connections(id, connector, display_name, login_name)
                       VALUES (77, 'fints:1', 'B', 'x')";
            v.db().unwrap().execute(sql, []).unwrap();
            let sql = "UPDATE accounts SET connection_id = 77 WHERE id = ?1";
            v.db().unwrap().execute(sql, [giro]).unwrap();
            v.delete_bank_connection(77).unwrap();
        },
    ];
    for (i, delete) in ways.iter().enumerate() {
        let (v, _d) = temp_vault();
        let (giro, rates, _) = seed(&v);
        let id = v
            .create_manual_loan(setup("2026-07-31", 8_400_00, None, ""))
            .unwrap();
        v.set_booking_loan(rates[0], Some(id)).unwrap();
        assert_eq!(balance(&v, id).0, -8_100_00);
        delete(&v, giro, rates[0]);
        assert_eq!(balance(&v, id).0, -8_400_00, "way {i}");
    }
}

#[test]
fn merge_takes_over_manual_loans_and_hand_made_links() {
    let (a, dir_a) = temp_vault();
    let pa = dir_a.join("loans.db");
    let (_, rates, rewe) = seed(&a);
    let loan = a
        .create_manual_loan(setup("2026-07-31", 8_400_00, Some(49_900), "Autobank"))
        .unwrap();
    a.set_booking_loan(rewe, Some(loan)).unwrap();
    a.set_booking_loan(rates[0], None).unwrap();
    let expected = a.list_manual_loans().unwrap()[0].status.clone();
    drop(a);

    let (b, _dir_b) = temp_vault();
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    let loans = b.list_manual_loans().unwrap();
    assert_eq!(loans.len(), 1);
    assert_eq!(loans[0].setup.interest_rate_ppm, Some(49_900));
    assert_eq!(loans[0].status, expected);
    let acc = b
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == loans[0].account_id)
        .unwrap();
    assert_eq!(acc.balance_cents, -expected.remaining_cents);
    // merging again changes nothing
    b.merge_other_vault(pa.to_string_lossy().to_string(), vec![7u8; 32])
        .unwrap();
    assert_eq!(b.list_manual_loans().unwrap()[0].status, expected);
    assert_eq!(b.list_manual_loans().unwrap().len(), 1);
    drop(b);
}

/// A manual loan turned into a cash account is valued by its opening balance
/// and bookings from then on; turned back, it is a loan again.
#[test]
fn loan_changed_to_cash_is_an_ordinary_account_until_changed_back() {
    let (v, _dir) = temp_vault();
    seed(&v);
    let loan = v
        .create_manual_loan(setup("2026-08-01", 8_400_00, None, "Autobank"))
        .unwrap();
    assert_eq!(balance(&v, loan).0, -7_800_00);

    v.set_account_kind(loan, AccountKind::Cash).unwrap();
    assert_eq!(balance(&v, loan).0, 0);
    assert!(v.list_manual_loans().unwrap().is_empty());
    v.set_account_opening_balance(loan, Some(100_00), String::new())
        .unwrap();
    apply_loan_rules(&v.db().unwrap()).unwrap();
    assert_eq!(balance(&v, loan).0, 100_00);

    v.set_account_kind(loan, AccountKind::Loan).unwrap();
    assert_eq!(balance(&v, loan).0, -7_800_00);
    assert_eq!(v.list_manual_loans().unwrap().len(), 1);
    drop(v);
}

#[test]
fn vault_without_loan_tables_is_migrated() {
    let (v, dir) = temp_vault();
    let p = dir.join("loans.db");
    {
        let db = v.db().unwrap();
        // a schema-8 vault from before the loan feature (schema 9 repairs it)
        db.execute_batch("DROP TABLE loan_links; DROP TABLE loan_terms; DROP TABLE sync_log; PRAGMA user_version = 8;")
            .unwrap();
        // rules still run on a vault that lacks the tables
        Vault::apply_rules_inner(&db, true).unwrap();
    }
    drop(v);
    let v = Vault::open(p.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
    assert!(v.list_manual_loans().unwrap().is_empty());
    assert!(v.list_loan_links().unwrap().is_empty());
    drop(v);
}

#[test]
fn loan_rules_preview_and_manual_links_skip_other_currencies() {
    let (v, p) = temp_vault();
    seed(&v);
    let usd = v
        .create_offline_account("Dollar".into(), AccountKind::Checking, "USD".into(), 0)
        .unwrap();
    let usd_tx = v
        .save_manual_booking(
            usd,
            None,
            crate::offline::ManualBookingSetup {
                booking_date: "2026-09-01".into(),
                amount_cents: -500_00,
                counterparty: "Autobank".into(),
                purpose: "Rate USD".into(),
                category_id: None,
                note: String::new(),
            },
        )
        .unwrap();

    // A booking with a blank currency on a USD account resolves to USD and must not link to a EUR loan.
    let blank_on_usd: i64 = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency, counterparty, purpose)
             VALUES (?1, 'blank-cur-usd', '2026-09-02', -50000, '', 'Autobank', 'Rate blank')",
            [usd],
        )
        .unwrap();
        db.last_insert_rowid()
    };

    let s = setup("2026-08-01", 8_400_00, None, "Autobank");
    let preview = v.preview_manual_loan(None, s.clone(), 20).unwrap();
    assert_eq!(preview.status.remaining_cents, 7_800_00);
    assert!(
        preview
            .matches
            .iter()
            .all(|b| b.id != usd_tx && b.id != blank_on_usd)
    );

    let loan = v.create_manual_loan(s).unwrap();
    assert_eq!(balance(&v, loan).0, -7_800_00);
    assert!(
        v.list_loan_links()
            .unwrap()
            .iter()
            .all(|l| l.transaction_id != usd_tx && l.transaction_id != blank_on_usd)
    );
    assert!(
        v.set_booking_loan(usd_tx, Some(loan)).is_err(),
        "manual cross-currency link must be rejected"
    );
    assert!(
        v.set_booking_loan(blank_on_usd, Some(loan)).is_err(),
        "blank currency on a USD account resolves to USD and must be rejected for a EUR loan"
    );

    // Pre-existing mismatched link rows (from before #2335) are ignored immediately by
    // `list_loan_links` and `link_map`, removed explicitly by `unlink_mismatched_currency_links`,
    // and also repaired (including stale balance) on vault open (`Vault::repair`).
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO loan_links(transaction_id, loan_account_id, source) VALUES (?1, ?2, 'rule')",
            rusqlite::params![usd_tx, loan],
        )
        .unwrap();
        db.execute(
            "INSERT INTO loan_links(transaction_id, loan_account_id, source) VALUES (?1, ?2, 'rule')",
            rusqlite::params![blank_on_usd, loan],
        )
        .unwrap();
        let links = link_map(&db).unwrap();
        assert!(!links.contains_key(&usd_tx));
        assert!(!links.contains_key(&blank_on_usd));
    }
    assert!(
        v.list_loan_links()
            .unwrap()
            .iter()
            .all(|l| l.transaction_id != usd_tx && l.transaction_id != blank_on_usd)
    );
    {
        let db = v.db().unwrap();
        assert_eq!(unlink_mismatched_currency_links(&db).unwrap(), 2);
        assert_eq!(unlink_mismatched_currency_links(&db).unwrap(), 0);
        let remaining: i64 = db
            .query_row(
                "SELECT count(*) FROM loan_links WHERE transaction_id IN (?1, ?2)",
                rusqlite::params![usd_tx, blank_on_usd],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining, 0, "mismatched loan link rows removed");
    }
    // Re-insert a stale mismatched link AND seed the old corrupted balance (-7_300_00) before
    // closing, to verify Vault::open repairs both the link and the stored balance atomically.
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO loan_links(transaction_id, loan_account_id, source) VALUES (?1, ?2, 'manual')",
            rusqlite::params![usd_tx, loan],
        )
        .unwrap();
        db.execute(
            "UPDATE accounts SET balance_cents = -730000 WHERE id = ?1",
            [loan],
        )
        .unwrap();
    }
    assert_eq!(balance(&v, loan).0, -7_300_00);
    drop(v);
    let v = Vault::open(
        p.join("loans.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    let remaining: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM loan_links WHERE transaction_id = ?1",
            [usd_tx],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 0, "Vault::open repairs mismatched loan links");
    assert_eq!(
        balance(&v, loan).0,
        -7_800_00,
        "Vault::open refreshes the stale loan balance after removing mismatched links"
    );
    drop(v);
}

/// #2345: individual split parts can be linked to manual loans; loan balance, status,
/// preview and `list_loan_links` count each linked part's amount (not the whole booking).
#[test]
fn split_part_loan_link_drives_balance_preview_and_status() {
    let (v, _p) = temp_vault();
    let (_, _, rewe) = seed(&v);
    // rewe is -50,00 € on 2026-09-15; split into -30,00 € and -20,00 €
    let part = |amount_cents| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: None,
        amount_cents,
        note: String::new(),
    };
    v.set_transaction_splits(rewe, vec![part(-30_00), part(-20_00)])
        .unwrap();
    let splits = v.list_transaction_splits(rewe).unwrap();
    let (p1, p2) = (splits[0].uuid.clone(), splits[1].uuid.clone());

    let loan_a = v
        .create_manual_loan(setup("2026-08-01", 1_000_00, None, ""))
        .unwrap();
    let mut s_b = setup("2026-08-01", 500_00, None, "");
    s_b.name = "Zweiter Kredit".into();
    let loan_b = v.create_manual_loan(s_b).unwrap();

    // validation errors
    assert!(
        v.set_split_part_loan(rewe, "  ".into(), Some(loan_a))
            .is_err()
    );
    assert!(
        v.set_split_part_loan(rewe, "does-not-exist".into(), Some(loan_a))
            .is_err()
    );
    assert!(
        v.set_split_part_loan(999_999, p1.clone(), Some(loan_a))
            .is_err()
    );
    assert!(
        v.set_split_part_loan(rewe, p1.clone(), Some(999_999))
            .is_err()
    );

    // link first part to loan A: only -30,00 € reduces loan A
    v.set_split_part_loan(rewe, p1.clone(), Some(loan_a))
        .unwrap();
    assert_eq!(balance(&v, loan_a).0, -970_00);
    assert_eq!(balance(&v, loan_a).1, "2026-09-15");
    let links = v.list_loan_links().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].transaction_id, rewe);
    assert_eq!(links[0].part_uuid, p1);
    assert_eq!(links[0].loan_account_id, loan_a);
    assert!(!links[0].by_rule);

    // preview includes the part link with shown_cents = -30,00 €
    let preview = v
        .preview_manual_loan(Some(loan_a), setup("2026-08-01", 1_000_00, None, ""), 50)
        .unwrap();
    assert_eq!(preview.match_count, 1);
    assert_eq!(preview.status.remaining_cents, 970_00);
    assert_eq!(preview.matches.len(), 1);
    assert_eq!(preview.matches[0].id, rewe);
    assert_eq!(preview.matches[0].shown_cents, Some(-30_00));

    // link second part of the same booking to loan B
    v.set_split_part_loan(rewe, p2.clone(), Some(loan_b))
        .unwrap();
    assert_eq!(balance(&v, loan_a).0, -970_00);
    assert_eq!(balance(&v, loan_b).0, -480_00);
    assert_eq!(v.list_loan_links().unwrap().len(), 2);

    // moving second part to loan A adds both parts (-50,00 €) to loan A and restores loan B
    v.set_split_part_loan(rewe, p2.clone(), Some(loan_a))
        .unwrap();
    assert_eq!(balance(&v, loan_a).0, -950_00);
    assert_eq!(balance(&v, loan_b).0, -500_00);

    // preview with two parts of the same booking linked to the same loan counts 1 booking,
    // combines their payment (-50,00 €), and sets shown_cents = None (matches whole booking)
    let both_preview = v
        .preview_manual_loan(Some(loan_a), setup("2026-08-01", 1_000_00, None, ""), 50)
        .unwrap();
    assert_eq!(both_preview.match_count, 1);
    assert_eq!(both_preview.matches.len(), 1);
    assert_eq!(both_preview.matches[0].shown_cents, None);
    assert_eq!(both_preview.status.payment_count, 1);
    assert_eq!(both_preview.status.remaining_cents, 950_00);

    // unlinking first part restores its -30,00 € on loan A while keeping second part (-20,00 €)
    v.set_split_part_loan(rewe, p1.clone(), None).unwrap();
    assert_eq!(balance(&v, loan_a).0, -980_00);
    let links = v.list_loan_links().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].part_uuid, p2);

    // re-linking first part works again
    v.set_split_part_loan(rewe, p1.clone(), Some(loan_a))
        .unwrap();
    assert_eq!(balance(&v, loan_a).0, -950_00);

    // changing a manual loan to Cash hides its part links and keeps unlinking safe (#2345)
    v.set_account_kind(loan_a, AccountKind::Cash).unwrap();
    assert!(v.list_loan_links().unwrap().is_empty());
    let cash_page = v
        .list_transactions(crate::models::BookingFilter {
            account_ids: vec![loan_a],
            ..Default::default()
        })
        .unwrap();
    assert!(cash_page.transactions.is_empty());
    let giro_row = v
        .list_transactions(crate::models::BookingFilter::default())
        .unwrap()
        .transactions
        .into_iter()
        .find(|t| t.id == rewe)
        .unwrap();
    assert!(
        giro_row
            .parts
            .iter()
            .all(|p| p.loan_account_id.is_none() && p.loan_account_name.is_empty())
    );
    // unlinking a part whose previous loan is now Cash must succeed without NotFound
    v.set_split_part_loan(rewe, p1, None).unwrap();

    // USD split part cannot be assigned to a EUR loan, while unlinking an existing mismatched
    // part link still succeeds (#2345, #2335)
    let usd_tx = {
        let db = v.db().unwrap();
        let g: i64 = db
            .query_row("SELECT id FROM account_groups LIMIT 1", [], |r| r.get(0))
            .unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind, currency)
             VALUES (?1, 'usd-split', 'USD-Konto', 'checking', 'USD')",
            [g],
        )
        .unwrap();
        let usd_acc = db.last_insert_rowid();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency, counterparty)
             VALUES (?1, 'usd-split-1', '2026-09-20', -4000, 'USD', 'US Shop')",
            [usd_acc],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    v.set_transaction_splits(usd_tx, vec![part(-25_00), part(-15_00)])
        .unwrap();
    let usd_p1 = v.list_transaction_splits(usd_tx).unwrap()[0].uuid.clone();
    let err = v
        .set_split_part_loan(usd_tx, usd_p1.clone(), Some(loan_b))
        .unwrap_err();
    assert!(err.to_string().contains("Währung"), "{err}");
    // pre-existing mismatched link can still be unlinked cleanly
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO loan_links(transaction_id, part_uuid, loan_account_id, source)
             VALUES (?1, ?2, ?3, 'manual')",
            params![usd_tx, &usd_p1, loan_b],
        )
        .unwrap();
    v.set_split_part_loan(usd_tx, usd_p1, None).unwrap();
}

/// #2345: split-part loan links and unlinks merge cleanly in BOTH directions via `updated_ms`.
#[test]
fn merge_takes_over_split_part_loan_links_and_exclusions() {
    let (a, pa) = temp_vault();
    let (_, _, rewe) = seed(&a);
    let part = |amount_cents| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: None,
        amount_cents,
        note: String::new(),
    };
    a.set_transaction_splits(rewe, vec![part(-30_00), part(-20_00)])
        .unwrap();
    let splits = a.list_transaction_splits(rewe).unwrap();
    let (p1, p2) = (splits[0].uuid.clone(), splits[1].uuid.clone());
    let loan = a
        .create_manual_loan(setup("2026-08-01", 1_000_00, None, ""))
        .unwrap();
    a.set_split_part_loan(rewe, p1.clone(), Some(loan)).unwrap();
    a.set_split_part_loan(rewe, p2.clone(), Some(loan)).unwrap();
    let expected = a.list_manual_loans().unwrap()[0].status.clone();
    drop(a);

    let (b, pb) = temp_vault();
    let path_a = pa.join("loans.db").to_string_lossy().to_string();
    let path_b = pb.join("loans.db").to_string_lossy().to_string();
    b.merge_other_vault(path_a.clone(), vec![7u8; 32]).unwrap();
    assert_eq!(b.list_manual_loans().unwrap()[0].status, expected);
    assert_eq!(b.list_loan_links().unwrap().len(), 2);

    // unlink part 1 on B (`excluded`, newer `updated_ms`) and merge A into B: B's exclusion stays
    let b_rewe = b.list_loan_links().unwrap()[0].transaction_id;
    b.set_split_part_loan(b_rewe, p1.clone(), None).unwrap();
    assert_eq!(b.list_loan_links().unwrap().len(), 1);
    b.merge_other_vault(path_a.clone(), vec![7u8; 32]).unwrap();
    let links = b.list_loan_links().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].part_uuid, p2);
    assert_eq!(
        b.list_manual_loans().unwrap()[0].status.remaining_cents,
        980_00
    );
    drop(b);

    // reverse direction: A (still holding older `manual` link on p1) merges B (newer `excluded`):
    // B's unlink reaches A and restores A's loan balance to 980,00 €
    let a = Vault::open(path_a.clone(), vec![7u8; 32]).unwrap();
    a.merge_other_vault(path_b.clone(), vec![7u8; 32]).unwrap();
    let a_links = a.list_loan_links().unwrap();
    assert_eq!(a_links.len(), 1);
    assert_eq!(a_links[0].part_uuid, p2);
    assert_eq!(
        a.list_manual_loans().unwrap()[0].status.remaining_cents,
        980_00
    );

    // later explicit re-link on A (even newer `updated_ms`) propagates back to B
    a.set_split_part_loan(rewe, p1.clone(), Some(loan)).unwrap();
    assert_eq!(
        a.list_manual_loans().unwrap()[0].status.remaining_cents,
        950_00
    );
    drop(a);
    let b = Vault::open(path_b, vec![7u8; 32]).unwrap();
    b.merge_other_vault(path_a, vec![7u8; 32]).unwrap();
    assert_eq!(b.list_loan_links().unwrap().len(), 2);
    assert_eq!(
        b.list_manual_loans().unwrap()[0].status.remaining_cents,
        950_00
    );
}

/// The balance history of a manual loan follows its linked rates from the anchor day on
/// instead of repeating today's balance (#3016), in the detail chart and in aggregates.
#[test]
fn balance_history_of_a_manual_loan_follows_its_linked_rates() {
    let (v, _dir) = temp_vault();
    let today = crate::dates::today();
    let ago = |n: i64| crate::dates::iso(today - crate::dates::days(n));
    let rates: Vec<i64> = {
        let db = v.db().unwrap();
        db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
            .unwrap();
        let g = db.last_insert_rowid();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind) VALUES (?1, 'giro', 'Giro', 'checking')",
            [g],
        )
        .unwrap();
        let giro = db.last_insert_rowid();
        [20, 10]
            .into_iter()
            .enumerate()
            .map(|(i, n)| {
                db.execute(
                    "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
                     VALUES (?1, ?2, ?3, -30000, 'Autobank AG', 'Rate Kreditvertrag 4711')",
                    params![giro, format!("r{i}"), ago(n)],
                )
                .unwrap();
                db.last_insert_rowid()
            })
            .collect()
    };
    let loan = v
        .create_manual_loan(setup(&ago(30), 8_400_00, None, "Autobank"))
        .unwrap();
    let on =
        |h: &[DailyBalance], n: i64| h.iter().find(|p| p.date == ago(n)).map(|p| p.balance_cents);

    for hist in [
        v.balance_history(vec![loan], 40).unwrap(),
        v.balance_history_aggregate(vec![loan], 40).unwrap(),
    ] {
        // no value before the anchor day: the course starts there
        assert_eq!(hist.first().map(|p| p.date.clone()), Some(ago(30)));
        assert_eq!(hist.len(), 31);
        assert_eq!(on(&hist, 30), Some(-8_400_00));
        assert_eq!(on(&hist, 21), Some(-8_400_00));
        assert_eq!(on(&hist, 20), Some(-8_100_00));
        assert_eq!(on(&hist, 11), Some(-8_100_00));
        assert_eq!(on(&hist, 10), Some(-7_800_00));
        assert_eq!(on(&hist, 0), Some(-7_800_00));
    }

    // the course is computed, never stored: unlinking a rate changes it at once
    v.set_booking_loan(rates[1], None).unwrap();
    let hist = v.balance_history(vec![loan], 40).unwrap();
    assert_eq!(on(&hist, 20), Some(-8_100_00));
    assert_eq!(on(&hist, 0), Some(-8_100_00));
}

/// A manual loan that kept an own booking (kind change round trip) still starts its full
/// history at the anchor when that booking is later (#3016).
#[test]
fn full_history_of_a_manual_loan_starts_at_the_anchor_before_an_own_booking() {
    let (v, _dir) = temp_vault();
    let today = crate::dates::today();
    let ago = |n: i64| crate::dates::iso(today - crate::dates::days(n));
    let loan = v
        .create_manual_loan(setup(&ago(30), 8_400_00, None, "Autobank"))
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (?1, 'own', ?2, -1000, 'Bar', 'Eigene Buchung')",
            params![loan, ago(10)],
        )
        .unwrap();

    for hist in [
        v.balance_history(vec![loan], 0).unwrap(),
        v.balance_history_aggregate(vec![loan], 0).unwrap(),
    ] {
        assert_eq!(hist.first().map(|p| p.date.clone()), Some(ago(30)));
    }
}

/// Another account whose balance is only known from a later opening date does not cut off
/// the course of a manual loan (#3016).
#[test]
fn a_later_opening_of_another_account_keeps_the_history_of_a_manual_loan() {
    let (v, _dir) = temp_vault();
    let today = crate::dates::today();
    let ago = |n: i64| crate::dates::iso(today - crate::dates::days(n));
    let loan = v
        .create_manual_loan(setup(&ago(30), 8_400_00, None, "Autobank"))
        .unwrap();
    let cash = {
        let db = v.db().unwrap();
        db.execute("INSERT INTO account_groups(name) VALUES ('Bar')", [])
            .unwrap();
        let g = db.last_insert_rowid();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind, balance_derived)
             VALUES (?1, 'cash', 'Bargeld', 'cash', 1)",
            params![g],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        db.execute(
            "INSERT INTO opening_balances(account_id, opening_date, opening_cents) VALUES (?1, ?2, 0)",
            params![id, ago(5)],
        )
        .unwrap();
        id
    };
    let on =
        |h: &[DailyBalance], n: i64| h.iter().find(|p| p.date == ago(n)).map(|p| p.balance_cents);

    for hist in [
        v.balance_history(vec![loan, cash], 40).unwrap(),
        v.balance_history_aggregate(vec![loan, cash], 40).unwrap(),
    ] {
        assert_eq!(hist.first().map(|p| p.date.clone()), Some(ago(30)));
        assert_eq!(on(&hist, 30), Some(-8_400_00));
        assert_eq!(on(&hist, 10), Some(-8_400_00));
        assert_eq!(on(&hist, 0), Some(-8_400_00));
    }
}

/// Both public setters keep their own rules, and `link_map` holds each entry's
/// link: a whole-booking link stays under `""` after the booking was split.
#[test]
fn one_link_map_keeps_whole_and_part_entries_apart() {
    let (v, _p) = temp_vault();
    let (_, rates, rewe) = seed(&v);
    let loan_a = v
        .create_manual_loan(setup("2026-08-01", 1_000_00, None, ""))
        .unwrap();

    let part = |amount_cents| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: None,
        amount_cents,
        note: String::new(),
    };
    v.set_transaction_splits(rewe, vec![part(-30_00), part(-20_00)])
        .unwrap();
    let p1 = v.list_transaction_splits(rewe).unwrap()[0].uuid.clone();
    v.set_split_part_loan(rewe, p1.clone(), Some(loan_a))
        .unwrap();

    // a split booking is refused as a whole, its unknown part is not found
    let err = v.set_booking_loan(rewe, Some(loan_a)).unwrap_err();
    assert!(matches!(err, CoreError::InvalidInput { .. }), "{err:?}");
    assert!(err.to_string().contains("Aufgeteilte Buchungen"));
    let err = v
        .set_split_part_loan(rewe, "does-not-exist".into(), Some(loan_a))
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }), "{err:?}");
    // a blank part uuid names no part, and never the whole booking
    let err = v
        .set_split_part_loan(rates[0], "  ".into(), Some(loan_a))
        .unwrap_err();
    assert!(matches!(err, CoreError::InvalidInput { .. }), "{err:?}");
    assert!(
        !v.list_loan_links()
            .unwrap()
            .iter()
            .any(|l| l.transaction_id == rates[0] && !l.by_rule)
    );

    // a whole-booking link of a booking split later (bypassing the guard) stays
    // the booking's own and is not dropped from the map
    v.set_booking_loan(rates[0], Some(loan_a)).unwrap();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transaction_splits(transaction_id, amount_cents, uuid, position)
             VALUES (?1, -150_00, 'r1', 0), (?1, -150_00, 'r2', 1)",
            [rates[0]],
        )
        .unwrap();
    let links = link_map(&v.db().unwrap()).unwrap();
    let linked = |id: i64, uuid: &str| {
        links
            .get(&id)
            .is_some_and(|l| l.contains(&(uuid.to_string(), loan_a)))
    };
    assert!(linked(rates[0], ""));
    assert!(!linked(rewe, ""));
    assert!(linked(rewe, &p1));
}

#[test]
fn removing_a_split_works_when_an_offline_loan_matches_the_booking() {
    let (v, _d) = temp_vault();
    let (_, rates, _) = seed(&v);
    let id = v
        .create_offline_loan("Hausdarlehen".into(), "EUR".into(), 200_000_00, 150_000_00)
        .unwrap();
    let part = |amount_cents| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: None,
        amount_cents,
        note: String::new(),
    };
    v.set_transaction_splits(rates[0], vec![part(-200_00), part(-100_00)])
        .unwrap();
    v.set_loan_match_expr(id, "Kreditvertrag".into()).unwrap();
    v.replace_split_with_category(rates[0], None).unwrap();
}

#[test]
fn the_preview_skips_a_payment_a_bank_loan_matches_as_well() {
    // like `match_rule::tests::a_payment_several_loans_match_stays_open` (#3662): the rates hold
    // "Kreditvertrag" and "Autobank"; saving links them to neither loan, the preview must agree
    let (v, _d) = temp_vault();
    seed(&v);
    let s = setup("2026-07-01", 8_400_00, None, "Kreditvertrag");
    let manual = v.create_manual_loan(s.clone()).unwrap();
    assert_eq!(
        v.preview_manual_loan(Some(manual), s.clone(), 10)
            .unwrap()
            .match_count,
        3
    );
    let offline = v
        .create_offline_loan("Hausdarlehen".into(), "EUR".into(), 200_000_00, 150_000_00)
        .unwrap();
    v.set_loan_match_expr(offline, "Autobank".into()).unwrap();
    let preview = v.preview_manual_loan(Some(manual), s.clone(), 10).unwrap();
    // saving re-derives the links: they stay open
    v.update_manual_loan(manual, s).unwrap();
    assert_eq!(balance(&v, manual).0, -8_400_00);
    assert_eq!(preview.match_count, 0);
    assert!(preview.matches.is_empty());
    assert_eq!(preview.status.remaining_cents, 8_400_00);
}

#[test]
fn the_preview_skips_a_payment_another_manual_loan_matches_as_well() {
    let (v, _d) = temp_vault();
    seed(&v);
    let s = setup("2026-07-01", 8_400_00, None, "Kreditvertrag");
    let first = v.create_manual_loan(s.clone()).unwrap();
    let other = setup("2026-07-01", 8_400_00, None, "Autobank");
    v.create_manual_loan(other).unwrap();
    let preview = v.preview_manual_loan(Some(first), s.clone(), 10).unwrap();
    assert_eq!(preview.match_count, 0);
    assert_eq!(preview.status.remaining_cents, 8_400_00);
    v.update_manual_loan(first, s.clone()).unwrap();
    assert_eq!(balance(&v, first).0, -8_400_00);
    // the payments are open now: a third loan would not get them either
    let preview = v.preview_manual_loan(None, s, 10).unwrap();
    assert_eq!(preview.match_count, 0);
}

#[test]
fn an_archived_loan_keeps_its_payments_until_saved_while_active() {
    let (v, _d) = temp_vault();
    let (_, rates, rewe) = seed(&v);
    let mut s = setup("2026-07-01", 8_400_00, None, "Autobank");
    let loan = v.create_manual_loan(s.clone()).unwrap();
    v.set_booking_loan(rewe, Some(loan)).unwrap();
    v.set_account_archived(loan, true).unwrap();
    let count = || v.list_loan_links().unwrap().len();
    // renamed, then with an expression that no longer matches the rates
    s.name = "Alter Kredit".into();
    for expr in ["Autobank", "Hausbank"] {
        s.match_expr = expr.into();
        let preview = v.preview_manual_loan(Some(loan), s.clone(), 10).unwrap();
        assert_eq!(preview.match_count, 4);
        assert_eq!(preview.status.remaining_cents, 7_450_00);
        v.update_manual_loan(loan, s.clone()).unwrap();
        assert_eq!(count(), 4);
        assert_eq!(balance(&v, loan).0, -7_450_00);
    }
    v.set_loan_anchor(loan, "2026-08-15".into(), 8_000_00)
        .unwrap();
    assert_eq!(balance(&v, loan).0, -7_350_00);

    // active again, the links stay until the next save
    v.set_account_archived(loan, false).unwrap();
    v.apply_rules(false).unwrap();
    assert_eq!(count(), 4);
    v.update_manual_loan(loan, s).unwrap();
    assert_eq!(count(), 1);
    assert_eq!(balance(&v, loan).0, -8_350_00);

    // a bank or offline loan alike
    let offline = v
        .create_offline_loan("Hausdarlehen".into(), "EUR".into(), 200_000_00, 150_000_00)
        .unwrap();
    v.set_loan_match_expr(offline, "Autobank".into()).unwrap();
    v.set_account_archived(offline, true).unwrap();
    v.set_loan_match_expr(offline, "Hausbank".into()).unwrap();
    assert_eq!(count(), 1 + rates.len());
    v.set_account_archived(offline, false).unwrap();
    v.set_loan_match_expr(offline, "Hausbank".into()).unwrap();
    assert_eq!(count(), 1);
}

/// #4049: a loan or refund link added to a part changes the state an open edit is based on.
#[test]
fn links_of_a_part_belong_to_the_state_of_its_split() {
    let (v, _p) = temp_vault();
    let (_, _, rewe) = seed(&v);
    let part = |amount_cents| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: None,
        amount_cents,
        note: String::new(),
    };
    v.set_transaction_splits(rewe, vec![part(-30_00), part(-20_00)])
        .unwrap();
    let uuid = v.list_transaction_splits(rewe).unwrap()[0].uuid.clone();
    let loan = v
        .create_manual_loan(setup("2026-08-01", 1_000_00, None, ""))
        .unwrap();
    let state = || v.split_editor_state(rewe).unwrap().split_state;

    let unlinked = state();
    v.set_split_part_loan(rewe, uuid.clone(), Some(loan))
        .unwrap();
    let with_loan = state();
    assert_ne!(with_loan, unlinked);

    v.db()
        .unwrap()
        .execute(
            "INSERT INTO refund_links(refund_id, original_id, original_part, refund_cents,
                                      original_cents, created_ms, changed_ms)
             SELECT id, ?1, ?2, 100, -3000, 1, 1 FROM transactions WHERE id != ?1 LIMIT 1",
            rusqlite::params![rewe, uuid],
        )
        .unwrap();
    let with_refund = state();
    assert_ne!(with_refund, with_loan);

    // unlinked and linked again: the same link, but later in the order of allocation
    v.db()
        .unwrap()
        .execute("UPDATE refund_links SET created_ms = 2, changed_ms = 2", [])
        .unwrap();
    assert_ne!(state(), with_refund);
}

/// #4049: what counts as a change of a loan since it was created, each on a loan of its own.
#[test]
fn a_changed_loan_is_not_deleted_as_unchanged() {
    let (v, _dir) = temp_vault();
    let (_, _, rewe) = seed(&v);
    let sql = |sql: &str, id: i64| {
        v.db().unwrap().execute(sql, [id]).unwrap();
    };
    let changes: Vec<(&str, Box<dyn Fn(i64) + '_>)> = vec![
        (
            "note",
            Box::new(|id| v.set_account_note(id, "Vertrag".into()).unwrap()),
        ),
        (
            "stand",
            Box::new(|id| v.set_loan_anchor(id, "2026-09-02".into(), 1).unwrap()),
        ),
        (
            "conditions",
            Box::new(|id| {
                let mut c = v.loan_conditions(id).unwrap();
                c.payment_cents = Some(300_00);
                v.set_loan_conditions(id, c).unwrap();
            }),
        ),
        (
            "link",
            Box::new(|id| v.set_booking_loan(rewe, Some(id)).unwrap()),
        ),
        (
            "symbol",
            Box::new(|id| v.set_account_symbol(id, "car".into()).unwrap()),
        ),
        (
            "archived",
            Box::new(|id| v.set_account_archived(id, true).unwrap()),
        ),
        (
            "extra repayment",
            Box::new(|id| v.set_loan_extra_payments(id, vec![extra()]).unwrap()),
        ),
        (
            "booking",
            Box::new(|id| {
                sql(
                    "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
                     VALUES (?1, 'eigene', '2026-10-01', -1)",
                    id,
                )
            }),
        ),
        (
            "document",
            Box::new(|id| {
                sql(
                    "INSERT INTO booking_documents(account_id, pdf_bytes) VALUES (?1, X'00')",
                    id,
                )
            }),
        ),
        (
            "new booking its expression links",
            Box::new(|id| {
                sql(
                    "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty)
                     SELECT account_id, 'r' || ?1, '2026-11-01', -30000, 'Autobank AG'
                       FROM transactions WHERE external_id = 'rewe'",
                    id,
                );
                apply_loan_rules(&v.db().unwrap()).unwrap();
            }),
        ),
    ];
    for (what, change) in changes {
        let id = v
            .create_manual_loan(setup("2026-08-01", 8_400_00, None, "name:Autobank"))
            .unwrap();
        let state = v.loan_state(id).unwrap();
        change(id);
        assert!(!v.delete_unchanged_loan(id, state).unwrap(), "{what}");
        assert_eq!(balance(&v, id).2, Some(15_000_00), "{what}: loan is there");
        v.set_account_archived(id, true).unwrap();
        v.delete_account(id).unwrap();
    }
}

fn extra() -> crate::loans::plan::LoanExtraPayment {
    crate::loans::plan::LoanExtraPayment {
        date: "2026-09-01".into(),
        amount_cents: 500_00,
    }
}

/// #4049: its own links, a sync that brings nothing new and changes taken back are no change.
#[test]
fn an_untouched_loan_is_deleted_with_its_links() {
    let (v, dir) = temp_vault();
    let (_, rates, rewe) = seed(&v);
    let first = setup("2026-08-01", 8_400_00, None, "name:Autobank");
    let id = v.create_manual_loan(first.clone()).unwrap();
    let state = v.loan_state(id).unwrap();

    let mut other = first.clone();
    other.name = "Umbenannt".into();
    other.interest_rate_ppm = Some(49_900);
    v.update_manual_loan(id, other).unwrap();
    assert_ne!(v.loan_state(id).unwrap(), state);
    v.update_manual_loan(id, first).unwrap();
    v.set_booking_loan(rewe, Some(id)).unwrap();
    v.set_booking_loan(rewe, None).unwrap();
    v.set_loan_extra_payments(id, vec![extra()]).unwrap();
    v.set_loan_extra_payments(id, vec![]).unwrap();
    // a rule's link taken away and given back by undo is one made by hand
    v.set_booking_loan(rates[0], None).unwrap();
    v.set_booking_loan(rates[0], Some(id)).unwrap();
    let (device, other_dir) = temp_vault();
    let merge = |into: &Vault, from: &crate::test_support::TempDir| {
        let p = from.join("loans.db").to_string_lossy().to_string();
        into.merge_other_vault(p, vec![7u8; 32]).unwrap();
    };
    merge(&device, &dir);
    merge(&v, &other_dir);

    assert_eq!(v.loan_state(id).unwrap(), state);
    assert!(v.delete_unchanged_loan(id, state.clone()).unwrap());
    assert!(v.list_manual_loans().unwrap().is_empty());
    assert!(v.list_loan_links().unwrap().is_empty());
    // the deletion reaches the other device; a loan that is gone is reported as such
    merge(&device, &dir);
    assert!(device.list_manual_loans().unwrap().is_empty());
    assert!(matches!(
        v.delete_unchanged_loan(id, state),
        Err(CoreError::NotFound { .. })
    ));
}

/// #4049: undoing a change of a loan leaves what another device changed meanwhile, on both devices.
#[test]
fn undoing_a_loan_change_keeps_what_a_sync_brought() {
    let before = setup("2026-08-01", 8_400_00, None, "Autobank");
    let mut rate = before.clone();
    rate.interest_rate_ppm = Some(49_900);
    let mut renamed = before.clone();
    renamed.name = " Kredit Mac ".into();
    let mut no_amount = before.clone();
    no_amount.original_cents = None;
    // the change on the Mac; whether its undo goes through after the iPhone changed name and amount
    for (after, undone) in [(rate, true), (renamed, false), (no_amount, false)] {
        let ((mac, mac_dir), (phone, phone_dir)) = (temp_vault(), temp_vault());
        let merge = |into: &Vault, from: &crate::test_support::TempDir| {
            std::thread::sleep(std::time::Duration::from_millis(3));
            let p = from.join("loans.db").to_string_lossy().to_string();
            into.merge_other_vault(p, vec![7u8; 32]).unwrap();
        };
        let loan = |v: &Vault| v.list_manual_loans().unwrap().remove(0);
        let id = mac.create_manual_loan(before.clone()).unwrap();
        mac.update_manual_loan(id, after.clone()).unwrap();
        merge(&phone, &mac_dir);
        let there = loan(&phone).account_id;
        phone.rename_account(there, "Kredit iPhone".into()).unwrap();
        phone
            .set_account_initial_balance(there, Some(16_000_00))
            .unwrap();
        merge(&mac, &phone_dir);
        let synced = loan(&mac).setup;

        let done = mac.undo_loan_change(id, before.clone(), after).unwrap();
        assert_eq!(done, undone);
        merge(&phone, &mac_dir);
        for v in [&mac, &phone] {
            let now = loan(v).setup;
            assert_eq!(now.name, "Kredit iPhone");
            assert_eq!(now.original_cents, Some(16_000_00));
        }
        let mut expected = synced;
        if undone {
            expected.interest_rate_ppm = None;
        }
        assert_eq!(loan(&mac).setup, expected);
    }
}

/// Without a change in between undo and redo restore every value, also a cleared amount. A newer Stand blocks both.
#[test]
fn undo_and_redo_of_a_loan_change_restore_every_value() {
    let (v, _dir) = temp_vault();
    seed(&v);
    let first = setup("2026-08-01", 8_400_00, None, "Autobank");
    let id = v.create_manual_loan(first.clone()).unwrap();
    let mut other = setup("2026-09-01", 0, Some(49_900), " Kreditvertrag ");
    other.name = "Umbenannt".into();
    other.original_cents = None;
    v.update_manual_loan(id, other.clone()).unwrap();
    let state = v.loan_state(id).unwrap();
    let undo = |before: &LoanSetup, after: &LoanSetup| {
        v.undo_loan_change(id, before.clone(), after.clone())
            .unwrap()
    };
    assert!(undo(&first, &other));
    assert_eq!(v.list_manual_loans().unwrap()[0].setup, first);
    assert!(!undo(&first, &other), "already taken back");
    assert!(undo(&other, &first));
    assert_eq!(v.loan_state(id).unwrap(), state);

    // a new Stand set since stays, and with it everything else
    v.set_loan_anchor(id, "2026-10-01".into(), 7_000_00)
        .unwrap();
    let newer = v.list_manual_loans().unwrap().remove(0).setup;
    assert!(!undo(&first, &other));
    assert_eq!(v.list_manual_loans().unwrap()[0].setup, newer);
}

/// Undoing a new date must not join the old one with a balance set since (rates in between would count twice).
#[test]
fn undoing_a_new_stand_date_leaves_a_newer_balance_with_its_date() {
    let (v, _dir) = temp_vault();
    seed(&v);
    let first = setup("2026-08-01", 8_400_00, None, "Autobank");
    let id = v.create_manual_loan(first.clone()).unwrap();
    let mut later = first.clone();
    later.anchor_date = "2026-09-01".into();
    v.update_manual_loan(id, later.clone()).unwrap();
    v.set_loan_anchor(id, "2026-09-01".into(), 7_000_00)
        .unwrap();
    let state = v.loan_state(id).unwrap();
    assert!(!v.undo_loan_change(id, first, later).unwrap());
    assert_eq!(v.loan_state(id).unwrap(), state);
}

/// A loan without an original amount has none again after undo, whatever Stand was set since.
#[test]
fn undoing_an_original_amount_does_not_put_a_newer_stand_in_its_place() {
    let (v, _dir) = temp_vault();
    seed(&v);
    let mut first = setup("2026-08-01", 0, None, "");
    first.original_cents = None;
    let id = v.create_manual_loan(first.clone()).unwrap();
    let mut entered = first.clone();
    entered.original_cents = Some(15_000_00);
    v.update_manual_loan(id, entered.clone()).unwrap();
    v.set_loan_anchor(id, "2026-09-01".into(), 7_000_00)
        .unwrap();
    for (before, after) in [(&first, &entered), (&entered, &first)] {
        assert!(
            v.undo_loan_change(id, before.clone(), after.clone())
                .unwrap()
        );
        let now = v.list_manual_loans().unwrap().remove(0).setup;
        assert_eq!(now.original_cents, before.original_cents);
        assert_eq!(now.anchor_balance_cents, 7_000_00);
    }
}
