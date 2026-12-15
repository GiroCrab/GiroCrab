//! Uberspace accounting pages and how the pages of all Asteroids become one
//! fetch result (#3029). Invented pages in the shape of the dashboard; no
//! real data. The parser-only checks stay in `connectors/uberspace.rs`.

use crate::connectors::RemoteTransaction;
use crate::connectors::uberspace::{Accounting, assemble, booking_text_of, parse_accounting};
use crate::models::AccountKind;

const ACCOUNTING: &str = r#"<div id="content">
  <p>Guthaben: <span id="total">1.012,34&nbsp;&euro;</span></p>
  <table id="transactions"><thead><tr><th>Datum</th><th>Text</th><th>Betrag</th></tr></thead>
  <tbody>
    <tr><td>01.11.2026</td><td>Monatsbeitrag <b>isabell</b></td><td class="neg">&minus;5,00 €</td></tr>
    <tr><td>01.11.2026</td><td>Monatsbeitrag <b>isabell</b></td><td class="neg">-5,00 €</td></tr>
    <tr><td>15.10.2026</td><td>Überweisung Erika Mustermann</td><td>60,00 €</td></tr>
    <tr><td>01.10.2026</td><td>Monatsbeitrag</td><td>-5,00 €</td></tr>
    <tr><td></td><td>Summe</td><td>45,00 €</td></tr>
  </tbody></table></div>"#;

#[test]
fn reads_balance_and_bookings_with_signs_and_stable_ids() {
    let (acc, tx) = parse_accounting(ACCOUNTING, "isabell", "2000-01-01")
        .unwrap()
        .unwrap();
    assert_eq!(acc.external_ref, "uberspace:isabell");
    assert_eq!(acc.balance_cents, 101_234);
    assert_eq!(acc.kind, AccountKind::PaymentService);
    assert_eq!(tx.len(), 4, "sum row without date is skipped");
    assert_eq!(tx[0].booking_date, "2026-11-01");
    assert_eq!(tx[0].amount_cents, -500);
    assert_eq!(tx[0].purpose, "Monatsbeitrag isabell");
    assert_eq!(tx[0].counterparty, "Uberspace");
    assert_eq!(tx[2].amount_cents, 6000);
    assert_eq!(tx[2].counterparty, "");
    // Two identical charges on the same day stay two bookings.
    assert_ne!(tx[0].external_id, tx[1].external_id);
    // Same page again → same ids (de-duplication across syncs).
    let (_, again) = parse_accounting(ACCOUNTING, "isabell", "2000-01-01")
        .unwrap()
        .unwrap();
    let ids = |v: &[RemoteTransaction]| v.iter().map(|t| t.external_id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&tx), ids(&again));
}

#[test]
fn receipt_links_are_not_part_of_the_booking() {
    let page = ACCOUNTING.replace(
        "<td>Überweisung Erika Mustermann</td>",
        r#"<td>Einzahlung | <a href="/receipt/42">Quittung</a></td>"#,
    );
    let (_, tx) = parse_accounting(&page, "isabell", "2000-01-01")
        .unwrap()
        .unwrap();
    assert_eq!(tx[2].purpose, "Einzahlung");
    assert_eq!(tx[2].amount_cents, 6000);
    assert_eq!(
        booking_text_of(r#"<a href="/q">Quittung</a> · Einzahlung"#),
        "Einzahlung"
    );
    assert_eq!(
        booking_text_of("Monatsbeitrag <b>isabell</b>"),
        "Monatsbeitrag isabell"
    );
}

#[test]
fn since_filters_without_changing_ids() {
    let (_, all) = parse_accounting(ACCOUNTING, "isabell", "2000-01-01")
        .unwrap()
        .unwrap();
    let (_, recent) = parse_accounting(ACCOUNTING, "isabell", "2026-10-15")
        .unwrap()
        .unwrap();
    assert_eq!(recent.len(), 3);
    assert_eq!(recent[2].external_id, all[2].external_id);
}

#[test]
fn rejects_pages_without_balance_or_with_broken_amounts() {
    let no_total = ACCOUNTING.replace(r#"id="total""#, r#"id="x""#);
    assert!(parse_accounting(&no_total, "isabell", "2000-01-01").is_err());
    let broken = ACCOUNTING.replace("60,00 €", "n/a");
    assert!(parse_accounting(&broken, "isabell", "2000-01-01").is_err());
    // A new Asteroid without a bookings table still has a balance.
    let (acc, tx) = parse_accounting(r#"<b id="total">0,00 €</b>"#, "neu", "2000-01-01")
        .unwrap()
        .unwrap();
    assert_eq!((acc.balance_cents, tx.len()), (0, 0));
}

#[test]
fn new_asteroid_reads_balance_from_the_balance_section() {
    // Shape of the page of an Asteroid without bookings: no `#total`, no
    // `#transactions`; the price table's "total" cells are no balance.
    let page = r#"<div class="c600 fl">
      <!---------- Dein Kontostand ---------->
      <h2><a name="balance"></a>Dein Kontostand</h2>
      <p>&hellip; beträgt derzeit <strong>0,00&nbsp;€</strong>.</p>
      <p>Bitte lade dein Konto auf, wenn du deinen Asteroid weiterhin betreiben möchtest.</p>
      <!---------- Dein monatlicher Preis ---------->
      <h2>Dein monatlicher Preis</h2>
      <table id="pricetable" class="styledtable">
        <tr><td>Wunschpreis</td><td></td><td class="last"><strong>6,00&nbsp;€</strong></td></tr>
        <tr><td class="total">Summe</td><td class="total"></td><td class="last total">6,00&nbsp;€</td></tr>
      </table></div>"#;
    let (acc, tx) = parse_accounting(page, "neu", "2000-01-01")
        .unwrap()
        .unwrap();
    assert_eq!(acc.external_ref, "uberspace:neu");
    assert_eq!((acc.balance_cents, tx.len()), (0, 0));
    // `#total` wins over the section when both are there.
    let both = format!(r#"{page}<span id="total">12,50 €</span>"#);
    let (acc, _) = parse_accounting(&both, "neu", "2000-01-01")
        .unwrap()
        .unwrap();
    assert_eq!(acc.balance_cents, 1250);
    // Section without an amount: nothing read from the price table below.
    let no_amount = page.replace("<strong>0,00&nbsp;€</strong>", "unbekannt");
    assert!(
        parse_accounting(&no_amount, "neu", "2000-01-01")
            .unwrap()
            .is_none()
    );
}

fn page(asteroid: &str, html: &str) -> (String, Accounting) {
    (
        asteroid.to_string(),
        parse_accounting(html, asteroid, "2000-01-01").unwrap(),
    )
}

const UNREADABLE: &str = r#"<h2>Dein Kontostand</h2><p>unbekannt</p>"#;

#[test]
fn fetch_result_with_all_pages_readable_is_complete() {
    let out = assemble(vec![
        page("isabell", ACCOUNTING),
        page("neu", r#"<b id="total">0,00 €</b>"#),
    ])
    .unwrap();
    assert!(out.accounts_complete);
    assert!(out.warnings.is_empty());
    assert_eq!(out.accounts.len(), 2);
    assert_eq!(out.transactions.len(), 4);
}

#[test]
fn skipped_asteroid_is_reported_and_keeps_the_result_incomplete() {
    let out = assemble(vec![page("isabell", ACCOUNTING), page("maxi", UNREADABLE)]).unwrap();
    assert!(
        !out.accounts_complete,
        "a skipped Asteroid must not mark its account as revoked"
    );
    assert_eq!(out.accounts.len(), 1);
    assert_eq!(out.accounts[0].external_ref, "uberspace:isabell");
    assert_eq!(out.warnings.len(), 1);
    assert!(out.warnings[0].contains("maxi"), "{}", out.warnings[0]);
}

#[test]
fn all_asteroids_skipped_is_an_error() {
    assert!(assemble(vec![page("maxi", UNREADABLE), page("neu", UNREADABLE)]).is_err());
}

#[test]
fn new_asteroid_without_balance_or_bookings_is_left_out() {
    // A newly added Asteroid: no balance element, empty bookings table.
    let empty = r#"<div id="content"><p>Noch keine Buchungen.</p>
      <table id="transactions"><thead><tr><th>Datum</th><th>Text</th><th>Betrag</th></tr></thead>
      <tbody></tbody></table></div>"#;
    assert!(
        parse_accounting(empty, "neu", "2000-01-01")
            .unwrap()
            .is_none()
    );
    // Balance shown as a dash: same case.
    let dash = r#"<span id="total">–</span>"#;
    assert!(
        parse_accounting(dash, "neu", "2000-01-01")
            .unwrap()
            .is_none()
    );
    // Bookings older than `since` still count as bookings: no balance = error.
    let no_total = ACCOUNTING.replace(r#"id="total""#, r#"id="x""#);
    assert!(parse_accounting(&no_total, "isabell", "2030-01-01").is_err());
}
