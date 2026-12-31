use std::sync::Arc;

use crate::loans::LoanSetup;
use crate::models::TransactionSplitInput;
use crate::vault::Vault;

/// Booking 1 (-1000) in the parts -400, -100, -200, -300 and money in (50) for a refund.
fn vault() -> (Arc<Vault>, Vec<String>, crate::test_support::TempDir) {
    let dir = crate::test_support::TempDir::new("split-losses");
    let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    v.db()
        .unwrap()
        .execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (900, 'G');
             INSERT INTO bank_connections(id, connector, display_name) VALUES (900, 'fints', 'Bank');
             INSERT INTO accounts(id, connection_id, group_id, external_ref, name)
             VALUES (1, 900, 900, 'x', 'Giro');
             INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents) VALUES
                (1, 1, 'a', '2026-11-01', -1000), (2, 1, 'b', '2026-11-03', 50);",
        )
        .unwrap();
    let rows = [-400, -100, -200, -300].map(|cents| row(None, cents));
    v.set_transaction_splits(1, rows.into()).unwrap();
    let uuids = v.list_transaction_splits(1).unwrap();
    (v, uuids.into_iter().map(|p| p.uuid).collect(), dir)
}

fn row(uuid: Option<&String>, amount_cents: i64) -> TransactionSplitInput {
    TransactionSplitInput {
        uuid: uuid.cloned(),
        category_id: None,
        amount_cents,
        note: String::new(),
    }
}

/// The split without the parts at `removed`, with new ones of the amounts `added`; the first
/// part takes the rest.
fn without(parts: &[String], removed: &[usize], added: &[i64]) -> Vec<TransactionSplitInput> {
    let mut rows: Vec<_> = [(1, -100), (2, -200), (3, -300)]
        .into_iter()
        .filter(|(i, _)| !removed.contains(i))
        .map(|(i, cents)| row(Some(&parts[i]), cents))
        .collect();
    rows.extend(added.iter().map(|&cents| row(None, cents)));
    let others: i64 = rows.iter().map(|r| r.amount_cents).sum();
    rows.insert(0, row(Some(&parts[0]), -1000 - others));
    rows
}

fn lost(v: &Vault, rows: &[TransactionSplitInput]) -> Vec<&'static str> {
    let lost = v.split_losses(1, rows.to_vec()).unwrap();
    [
        (lost.refunds, "refunds"),
        (lost.loans, "loans"),
        (lost.tags, "tags"),
    ]
    .into_iter()
    .filter_map(|(lost, name)| lost.then_some(name))
    .collect()
}

/// What booking 1 still has: refunds, parts of a loan, tags.
fn left(v: &Vault) -> (usize, usize, usize) {
    let links = v.refund_links(1).unwrap();
    let booking = v.list_bookings_by_ids(vec![1]).unwrap().remove(0);
    (
        links.iter().filter(|l| !l.inactive).count(),
        (booking.parts.iter())
            .filter(|p| p.loan_account_id.is_some())
            .count(),
        booking.tags.len(),
    )
}

/// Refund on the part -100, loan on -200, tag on -300. Returns the tag.
fn link(v: &Vault, parts: &[String]) -> i64 {
    v.link_refund(2, String::new(), 1, parts[1].clone())
        .unwrap();
    let loan = v
        .create_manual_loan(LoanSetup {
            name: "Autokredit".into(),
            original_cents: None,
            anchor_date: "2026-10-01".into(),
            anchor_balance_cents: 100_000,
            interest_rate_ppm: None,
            match_expr: String::new(),
        })
        .unwrap();
    v.set_split_part_loan(1, parts[2].clone(), Some(loan))
        .unwrap();
    let tag = v.create_tag("Testtag".into(), String::new()).unwrap().id;
    v.set_part_tags(1, parts[3].clone(), vec![tag]).unwrap();
    assert_eq!(left(v), (1, 1, 1));
    tag
}

#[test]
fn parts_without_links_or_tags_go_without_a_question() {
    let (v, parts, _dir) = vault();
    assert!(lost(&v, &without(&parts, &[1, 2, 3], &[])).is_empty());
    assert!(lost(&v, &[]).is_empty());
}

#[test]
fn the_question_names_what_the_save_drops() {
    let (v, parts, _dir) = vault();
    link(&v, &parts);
    assert!(lost(&v, &without(&parts, &[], &[])).is_empty());
    assert_eq!(lost(&v, &without(&parts, &[1], &[])), ["refunds"]);
    assert_eq!(lost(&v, &without(&parts, &[2], &[])), ["loans"]);
    assert_eq!(lost(&v, &without(&parts, &[3], &[])), ["tags"]);
    let first_and_new = without(&parts, &[1, 2, 3], &[-50]);
    assert_eq!(lost(&v, &first_and_new), ["refunds", "loans", "tags"]);
    // asking changes nothing
    assert_eq!(left(&v), (1, 1, 1));
    v.set_transaction_splits(1, first_and_new).unwrap();
    assert_eq!(left(&v), (0, 0, 0));
}

#[test]
fn removing_the_whole_split_keeps_the_tags() {
    let (v, parts, _dir) = vault();
    link(&v, &parts);
    assert_eq!(lost(&v, &[]), ["refunds", "loans"]);
    v.set_transaction_splits(1, vec![]).unwrap();
    assert_eq!(left(&v), (0, 0, 1));
}

#[test]
fn a_new_part_of_the_same_amount_takes_over_the_links() {
    let (v, parts, _dir) = vault();
    link(&v, &parts);
    // two of that amount: none takes over
    assert_eq!(lost(&v, &without(&parts, &[1], &[-100, -100])), ["refunds"]);
    let same = without(&parts, &[1, 2], &[-100, -200]);
    assert!(lost(&v, &same).is_empty());
    v.set_transaction_splits(1, same).unwrap();
    assert_eq!(left(&v), (1, 1, 1));
}

#[test]
fn a_tag_another_part_keeps_is_not_lost() {
    let (v, parts, _dir) = vault();
    let tag = link(&v, &parts);
    v.set_part_tags(1, parts[0].clone(), vec![tag]).unwrap();
    let rows = without(&parts, &[3], &[]);
    assert!(lost(&v, &rows).is_empty());
    v.set_transaction_splits(1, rows).unwrap();
    assert_eq!(left(&v).2, 1);
}

#[test]
fn a_part_the_booking_does_not_have_is_refused() {
    let (v, parts, _dir) = vault();
    let mut rows = without(&parts, &[1], &[]);
    rows[1].uuid = Some("unbekannt".into());
    assert!(v.split_losses(1, rows).is_err());
}
