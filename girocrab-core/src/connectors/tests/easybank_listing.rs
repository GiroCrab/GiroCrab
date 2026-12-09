//! easybank: which booking list a card keeps when the portal wants an SMS-TAN or its list does
//! not end (#2852). The portal is faked: the listings are what `bookings` would return.

use serde_json::{Value, json};

use crate::connectors::FetchResult;
use crate::connectors::easybank::{Listing, card_entry, retry_without_tan, snapshot};

/// Invented data only.
fn account(number: &str) -> Value {
    json!({"Number": number, "AccountType": "Card",
           "CurrentBalance": {"Value": -12.5, "Currency": {"Code": "EUR"}}})
}

fn booking() -> Value {
    json!({"PostingDate": "2026-11-04T00:00:00+00:00", "TransactionNature": "Debit",
           "LocalCurrencyAmount": {"Value": 9.99, "Currency": {"Code": "EUR"}},
           "Description": "Beispiel Shop"})
}

/// A sync of two cards as `fetch` runs it: card 2's list since its newest booking is `first`,
/// the window without TAN would be `retry`. Returns what is stored and whether it was asked again.
fn sync(first: Listing, retry: Listing, full_fetch: bool) -> (FetchResult, bool) {
    let retried = retry_without_tan(&first, full_fetch);
    let listing = if retried { retry } else { first };
    let cards = [
        card_entry(&account("1111"), Listing::Complete(vec![booking()])),
        card_entry(&account("2222"), listing),
    ];
    let r = snapshot(&json!({"version": 1, "cards": cards}).to_string()).unwrap();
    (r, retried)
}

fn refs(r: &FetchResult) -> Vec<&str> {
    r.accounts.iter().map(|a| a.external_ref.as_str()).collect()
}

fn bookings_of(r: &FetchResult, card: &str) -> usize {
    r.transactions
        .iter()
        .filter(|t| t.account_ref == card)
        .count()
}

#[test]
fn full_fetch_takes_the_window_without_tan_when_the_list_does_not_end() {
    let retry = Listing::Complete(vec![booking(), booking()]);
    let (r, retried) = sync(Listing::Endless, retry, true);
    assert!(retried);
    assert_eq!(refs(&r), ["card:1111", "card:2222"]);
    assert_eq!(bookings_of(&r, "card:2222"), 2);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn ordinary_sync_leaves_the_card_out_instead_of_skipping_bookings() {
    let (r, retried) = sync(Listing::Endless, Listing::Complete(vec![booking()]), false);
    assert!(!retried, "no shorter window outside the full fetch");
    assert_eq!(refs(&r), ["card:1111"]);
    assert_eq!(bookings_of(&r, "card:2222"), 0);
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
    assert!(r.warnings[0].contains("3000"), "{}", r.warnings[0]);
    assert!(!r.warnings[0].contains("2222"), "{}", r.warnings[0]);
}

#[test]
fn a_list_that_does_not_end_in_both_windows_leaves_only_that_card_out() {
    let (r, retried) = sync(Listing::Endless, Listing::Endless, true);
    assert!(retried);
    assert_eq!(refs(&r), ["card:1111"]);
    assert_eq!(bookings_of(&r, "card:1111"), 1);
    assert!(r.warnings[0].contains("3000"), "{:?}", r.warnings);
}

#[test]
fn a_tan_request_takes_the_window_without_tan_in_every_sync() {
    let (r, retried) = sync(Listing::NeedsTan, Listing::Complete(vec![booking()]), false);
    assert!(retried);
    assert_eq!(refs(&r), ["card:1111", "card:2222"]);
    assert!(r.holds_incomplete.is_empty());
    // still a TAN: the card stays, with its stored holds
    let (r, _) = sync(Listing::NeedsTan, Listing::NeedsTan, false);
    assert_eq!(refs(&r), ["card:1111", "card:2222"]);
    assert_eq!(r.holds_incomplete, ["card:2222"]);
}
