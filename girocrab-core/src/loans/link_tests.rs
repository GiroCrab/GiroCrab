//! Payments linked by hand to a bank loan (#3376).

use super::*;
use crate::loans::tests::{balance, seed, setup, temp_vault};

/// A loan account delivered by a bank connection (no `loan_terms` row).
fn bank_loan(v: &Vault, currency: &str) -> i64 {
    let id = v
        .create_offline_loan("Bankdarlehen".into(), currency.into(), 20_000_00, 8_000_00)
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET external_ref = 'bank-loan', balance_date = '2026-09-01' WHERE id = ?1",
            [id],
        )
        .unwrap();
    id
}

fn linked(v: &Vault) -> Vec<(i64, i64)> {
    let mut links: Vec<(i64, i64)> = v
        .list_loan_links()
        .unwrap()
        .into_iter()
        .map(|l| (l.transaction_id, l.loan_account_id))
        .collect();
    links.sort();
    links
}

#[test]
fn a_payment_links_to_a_bank_loan_and_leaves_its_balance() {
    let (v, _dir) = temp_vault();
    let (_, rates, _) = seed(&v);
    let loan = bank_loan(&v, "EUR");
    let before = balance(&v, loan);

    v.set_booking_loan(rates[0], Some(loan)).unwrap();
    assert_eq!(linked(&v), vec![(rates[0], loan)]);
    assert_eq!(balance(&v, loan), before);
    // it stays a bank loan
    assert!(v.list_manual_loans().unwrap().is_empty());

    v.set_booking_loan(rates[0], None).unwrap();
    assert!(linked(&v).is_empty());
    assert_eq!(balance(&v, loan), before);
}

#[test]
fn moving_a_payment_to_a_bank_loan_refreshes_the_manual_loan() {
    let (v, _dir) = temp_vault();
    let (_, rates, _) = seed(&v);
    let manual = v
        .create_manual_loan(setup("2026-07-01", 8_400_00, None, "Kreditvertrag"))
        .unwrap();
    let loan = bank_loan(&v, "EUR");
    assert_eq!(balance(&v, manual).0, -7_500_00);

    v.set_booking_loan(rates[0], Some(loan)).unwrap();
    assert_eq!(balance(&v, manual).0, -7_800_00);
    assert!(linked(&v).contains(&(rates[0], loan)));
}

#[test]
fn a_bank_loan_takes_only_payments_of_its_currency_from_other_accounts() {
    let (v, _dir) = temp_vault();
    let (_, rates, _) = seed(&v);
    let foreign = bank_loan(&v, "CHF");
    assert!(v.set_booking_loan(rates[0], Some(foreign)).is_err());
    let giro: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT account_id FROM transactions WHERE id = ?1",
            [rates[0]],
            |r| r.get(0),
        )
        .unwrap();
    assert!(v.set_booking_loan(rates[0], Some(giro)).is_err());
    assert!(linked(&v).is_empty());
}

#[test]
fn a_merge_takes_over_payments_linked_to_a_bank_loan() {
    let (a, pa) = temp_vault();
    let (_, rates, _) = seed(&a);
    let loan = bank_loan(&a, "EUR");
    a.set_booking_loan(rates[0], Some(loan)).unwrap();

    let (b, _pb) = temp_vault();
    let p = pa.join("loans.db").to_string_lossy().to_string();
    b.merge_other_vault(p, vec![7u8; 32]).unwrap();

    assert_eq!(b.list_loan_links().unwrap().len(), 1);
    assert!(b.list_manual_loans().unwrap().is_empty());
}

#[test]
fn a_payment_mirrored_into_an_offline_loan_counts_once_when_also_linked() {
    let (v, _dir) = temp_vault();
    let (_, rates, _) = seed(&v);
    let loan = v
        .create_offline_loan("Privatdarlehen".into(), "EUR".into(), 20_000_00, 8_000_00)
        .unwrap();
    v.mirror_offline_loan_payment(rates[0], loan, 250_00)
        .unwrap();
    v.set_booking_loan(rates[0], Some(loan)).unwrap();
    // only the mirrored principal moves the balance
    assert_eq!(balance(&v, loan).0, -7_750_00);

    let page = v
        .list_transactions(BookingFilter {
            account_ids: vec![loan],
            limit: 50,
            ..Default::default()
        })
        .unwrap();
    // the principal in the loan account and the whole payment behind it
    let mut amounts: Vec<i64> = page.transactions.iter().map(|t| t.amount_cents).collect();
    amounts.sort();
    assert_eq!(amounts, vec![-300_00, 250_00]);
    assert_eq!((page.income_cents, page.expense_cents), (0, -300_00));
}

pub(super) fn named(v: &Vault, name: &str, balance: i64, expr: &str) -> i64 {
    let mut s = setup("2026-07-01", balance, None, expr);
    s.name = name.into();
    v.create_manual_loan(s).unwrap()
}

/// A vault with the three rates and a loan ("Alt", 8,400.00) that takes its payments by `expr`.
pub(super) fn with_loan(expr: &str) -> (std::sync::Arc<Vault>, crate::test_support::TempDir, i64) {
    let (v, p) = temp_vault();
    seed(&v);
    let alt = named(&v, "Alt", 8_400_00, expr);
    (v, p, alt)
}

/// The links of all bookings, exclusions included: booking key, loan name, source.
pub(super) fn stored_links(v: &Vault) -> Vec<(String, String, String)> {
    v.db()
        .unwrap()
        .prepare(
            "SELECT t.external_id, a.name, l.source FROM loan_links l
               JOIN transactions t ON t.id = l.transaction_id
               JOIN accounts a ON a.id = l.loan_account_id ORDER BY 1",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The three rates' links from (loan, source).
pub(super) fn rates_to(l: [(&str, &str); 3]) -> Vec<(String, String, String)> {
    (0..3)
        .map(|i| (format!("r{i}"), l[i].0.into(), l[i].1.into()))
        .collect()
}

/// The loans by name: archived, balance.
pub(super) fn loans(v: &Vault) -> Vec<(String, bool, i64)> {
    v.db()
        .unwrap()
        .prepare(
            "SELECT name, archived_unix IS NOT NULL, balance_cents FROM accounts
              WHERE kind = 'loan' AND deleted_ms IS NULL ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

pub(super) const ALT: (&str, &str) = ("Alt", "rule");

#[test]
fn a_device_first_merged_after_archiving_gets_the_payments() {
    let (a, pa, alt) = with_loan("Autobank");
    a.set_account_archived(alt, true).unwrap();
    let (b, pb) = temp_vault();
    for (into, from) in [(&b, &pa), (&b, &pa), (&a, &pb)] {
        let p = from.join("loans.db").to_string_lossy().to_string();
        into.merge_other_vault(p, vec![7u8; 32]).unwrap();
        assert_eq!(stored_links(into), rates_to([ALT; 3]));
        assert_eq!(loans(into), [("Alt".into(), true, -7_500_00)]);
    }
}
