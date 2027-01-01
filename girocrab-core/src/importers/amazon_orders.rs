//! Amazon customer account ("Meine Bestellungen"): every order becomes one
//! booking on a synthetic account, refunds become credit bookings.
//!
//! Amazon has no API and guards its login with WAF / captcha / 2FA, so the app
//! signs in inside an embedded WKWebView (same keyless approach as the card
//! portals). A script running in that logged-in page walks the order history,
//! reads every order-details page and hands compact JSON ([`Capture`]) to
//! [`Vault::import_amazon_orders`]. All interpretation (dates, amounts, refund
//! detection) happens here so it is unit-testable without a browser.
//!
//! Ported from the MoneyMoney extension `amazon-bestellungen.lua`; Business /
//! analytics-report handling is intentionally not included.

use std::sync::{Arc, LazyLock};

use regex::Regex;
use rusqlite::OptionalExtension;
use serde::Deserialize;

use crate::connectors::{FetchResult, RemoteAccount, RemoteTransaction, SyncSummary};
use crate::dates::{find_de_date, iso, month_from_name};
use crate::error::CoreError;
use crate::i18n::tr;
use crate::models::{AccountKind, ConnectorKind};
use crate::money::parse_cents;
use crate::vault::Vault;

/// JSON produced by the in-page scraper.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Capture {
    #[serde(default)]
    pub orders: Vec<Order>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Order {
    /// e.g. `028-1234567-1234567` (or `D01-…` for digital orders)
    pub code: String,
    /// Order date as displayed, e.g. `12. März 2025`.
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub items: Vec<Item>,
    /// Order summary rows (label / value text), e.g. "Gesamtsumme" / "45,98 €".
    #[serde(default)]
    pub rows: Vec<Row>,
    /// Details page said the order was cancelled before it was billed.
    #[serde(default)]
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Item {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub qty: Option<u32>,
    /// Product id from the item's `/dp/<ASIN>` link (#354); "" = no link.
    #[serde(default)]
    pub asin: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Row {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub bold: bool,
}

/// One normalised booking derived from an order.
#[derive(Debug, Clone, PartialEq)]
pub struct Booking {
    pub id: String,
    pub date: String,
    pub cents: i64,
    pub purpose: String,
    pub text: &'static str,
    /// ASINs of the purpose's items, comma separated, same order ("" = unknown).
    pub item_refs: String,
}

/// "12. März 2025", "March 12, 2025", "12.03.2025" -> "2025-03-12".
pub fn parse_date(s: &str) -> Option<String> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());
    if let Some(d) = find_de_date(s) {
        return Some(iso(d));
    }
    // the longest month word wins: "May be delayed, ordered March 12" is March
    let month = s
        .split(|c: char| !c.is_alphabetic())
        .filter_map(|w| Some((w.chars().count(), month_from_name(w)?)))
        .max_by_key(|&(len, _)| len)
        .map(|(_, m)| m)?;
    let nums: Vec<u32> = NUMBER
        .find_iter(s)
        .filter_map(|m| m.as_str().parse().ok())
        .collect();
    let year = *nums.iter().find(|n| **n >= 1990)?;
    let day = *nums.iter().find(|n| (1..=31).contains(*n))?;
    crate::dates::ymd(i32::try_from(year).ok()?, month, day).map(iso)
}

/// First price found in free text ("EUR 12,99", "12,99 €", "Gesamt: 1.234,56 €").
/// Also accepts the English format amazon.de shows when the site language is
/// English ("€1,329.00", "€45.98"); a German-only pattern read "€1,329.00" as
/// 1,32 € and missed every amount below 1.000 €.
pub fn price_cents(s: &str) -> Option<i64> {
    static PRICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"-?\s*(?:€\s*)?(?:\d{1,3}(?:[.,]\d{3})+|\d+)[.,]\d{2}\b").unwrap()
    });
    let m = PRICE.find(s)?;
    parse_cents(m.as_str()).ok()
}

fn has(label: &str, needles: &[&str]) -> bool {
    let l = label.to_lowercase();
    needles.iter().any(|n| l.contains(n))
}

/// Order grand total in cents: the "Gesamtsumme"/"Grand Total" row, else the
/// last bold row (refund rows are never the total).
fn total_cents(o: &Order) -> Option<i64> {
    let rows = || {
        o.rows
            .iter()
            .filter(|r| !has(&r.label, &["erstattung", "refund"]))
    };
    rows()
        .filter(|r| {
            has(
                &r.label,
                &[
                    "gesamtsumme",
                    "gesamtbetrag für",
                    "grand total",
                    "order total",
                ],
            )
        })
        .filter(|r| {
            !has(
                &r.label,
                &["zwischensumme", "subtotal", "ohne mwst", "vor "],
            )
        })
        .filter_map(|r| price_cents(&r.value))
        .next_back()
        .or_else(|| {
            rows()
                .filter(|r| r.bold)
                .filter_map(|r| price_cents(&r.value))
                .next_back()
        })
}

/// What the order cost: the grand total plus the gift card balance Amazon took
/// off it. That balance (gift cards, refunds of earlier returns) is money;
/// promotions and discounts are not and stay deducted. Amazon's own "Summe"
/// row has to confirm the result. Without one, only "Gesamtsumme" / "Grand
/// Total" are known to come after the deduction. Otherwise the total stands.
fn order_cents(o: &Order) -> Option<i64> {
    let total = total_cents(o)?;
    let last = |labels: &[&str]| {
        o.rows.iter().rev().find(|r| {
            let label = r.label.trim().trim_end_matches(':').trim_end();
            labels.contains(&label.to_lowercase().as_str())
        })
    };
    let balance = last(&[
        "geschenkgutschein",
        "geschenkgutscheine",
        "geschenkgutschein(e)",
        "gift card amount",
    ])
    // only a deduction: a positive amount is a gift card that was bought
    .filter(|r| r.value.contains(['-', '\u{2212}']))
    .and_then(|r| price_cents(&r.value));
    let Some(balance) = balance else {
        return Some(total);
    };
    let value = total + balance.abs();
    let confirmed = match last(&["summe"]).and_then(|r| price_cents(&r.value)) {
        Some(sum) => sum == value,
        None => last(&["gesamtsumme", "grand total"]).is_some(),
    };
    Some(if confirmed { value } else { total })
}

/// ASINs of the items that appear in the purpose (same filter, same order),
/// comma separated; "" if none is known. Only plain ASINs are kept.
fn item_refs(o: &Order) -> String {
    let refs: Vec<&str> = o
        .items
        .iter()
        .filter(|i| !i.title.trim().is_empty())
        .map(|i| {
            let a = i.asin.trim();
            if is_asin(a) { a } else { "" }
        })
        .collect();
    if refs.iter().all(|a| a.is_empty()) {
        String::new()
    } else {
        refs.join(",")
    }
}

/// An ASIN is 10 upper-case letters / digits (ISBN-10 products included).
pub fn is_asin(s: &str) -> bool {
    s.len() == 10
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn purpose(o: &Order) -> String {
    let items: Vec<String> = o
        .items
        .iter()
        .filter(|i| !i.title.trim().is_empty())
        .map(|i| {
            let t = i.title.split_whitespace().collect::<Vec<_>>().join(" ");
            match i.qty {
                Some(q) if q > 1 => format!("{q}× {t}"),
                _ => t,
            }
        })
        .collect();
    if items.is_empty() {
        format!("Bestellung {}", o.code)
    } else {
        format!("{} – Bestellung {}", items.join("; "), o.code)
    }
}

/// Orders -> bookings. Cancelled / unbilled / undated orders are skipped.
pub fn bookings(orders: &[Order]) -> Vec<Booking> {
    let mut out = Vec::new();
    for o in orders {
        let code = o.code.trim();
        let Some(date) = parse_date(&o.date) else {
            continue;
        };
        if code.is_empty() || o.cancelled {
            continue;
        }
        let purpose = purpose(o);
        // 0,00 € orders (Audible credits, fully promo-covered) stay visible as 0 € bookings
        if let Some(total) = order_cents(o).filter(|t| *t >= 0) {
            out.push(Booking {
                id: format!("amazon:{code}"),
                date: date.clone(),
                cents: -total,
                purpose: purpose.clone(),
                text: "Amazon-Bestellung",
                item_refs: item_refs(o),
            });
        }
        for (i, r) in o
            .rows
            .iter()
            .filter(|r| has(&r.label, &["erstattung", "refund"]))
            .enumerate()
        {
            if let Some(c) = price_cents(&r.value).filter(|c| *c > 0) {
                out.push(Booking {
                    id: format!("amazon-refund:{code}:{i}:{c}"),
                    date: date.clone(),
                    cents: c,
                    purpose: format!("Erstattung für Bestellung {code}"),
                    text: "Amazon-Erstattung",
                    item_refs: String::new(),
                });
            }
        }
    }
    out
}

fn to_fetch(connection_id: i64, name: &str, bookings: Vec<Booking>) -> FetchResult {
    let account_ref = format!("amazon-orders-{connection_id}");
    let transactions = bookings
        .into_iter()
        .map(|b| RemoteTransaction {
            account_ref: account_ref.clone(),
            external_id: b.id,
            booking_date: b.date.clone(),
            value_date: b.date,
            amount_cents: b.cents,
            currency: "EUR".into(),
            counterparty: "Amazon".into(),
            counterparty_iban: String::new(),
            purpose: b.purpose,
            booking_text: b.text.into(),
            item_refs: b.item_refs,
            ..Default::default()
        })
        .collect();
    FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: account_ref,
            name: name.to_string(),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Order,
            balance_cents: 0,
            balance_date: crate::connectors::today(),
        }],
        transactions,
        state: None,
        // orders are not a real balance: accumulate the imported bookings
        adjust_balances: true,
        ..Default::default()
    }
}

/// Amazon has no API: a sync request always asks the app for the in-app
/// browser login, which then calls [`Vault::import_amazon_orders`].
pub struct WebOnlyConnector;

#[async_trait::async_trait]
impl crate::connectors::BankConnector for WebOnlyConnector {
    async fn begin(
        &mut self,
        _ctx: &crate::connectors::ConnectContext,
    ) -> crate::error::CoreResult<crate::connectors::Phase> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte im Browser-Fenster bei Amazon anmelden.").into(),
        })
    }
    async fn respond(
        &mut self,
        _ctx: &crate::connectors::ConnectContext,
        _response: crate::connectors::ChallengeResponse,
    ) -> crate::error::CoreResult<crate::connectors::Phase> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte im Browser-Fenster bei Amazon anmelden.").into(),
        })
    }
    async fn fetch(
        &mut self,
        _ctx: &crate::connectors::ConnectContext,
    ) -> crate::error::CoreResult<FetchResult> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte im Browser-Fenster bei Amazon anmelden.").into(),
        })
    }
}

#[uniffi::export]
impl Vault {
    /// Imports the JSON captured from the Amazon order history (see module docs).
    pub fn import_amazon_orders(
        self: Arc<Self>,
        connection_id: i64,
        orders_json: String,
    ) -> Result<SyncSummary, CoreError> {
        self.logged_import(connection_id, |run| {
            let (kind, name) = self.portal_connection(connection_id)?;
            if kind != ConnectorKind::AmazonOrders {
                return Err(CoreError::InvalidInput {
                    message: "not an Amazon connection".into(),
                });
            }
            let mut capture = serde_json::from_str::<Capture>(&orders_json);
            if let Ok(c) = &mut capture {
                self.revive_billed_orders(connection_id, &mut c.orders)?;
            }
            let mut parsed = capture
                .as_ref()
                .map(|c| bookings(&c.orders))
                .unwrap_or_default();
            // every order found was already known and skipped (#1035) or is cancelled: nothing new
            let nothing_new = capture
                .as_ref()
                .is_ok_and(|c| c.orders.iter().all(|o| o.cancelled));
            if parsed.is_empty() && !nothing_new {
                return Err(CoreError::InvalidInput {
                    message: tr("Keine Bestellungen erkannt.").into(),
                });
            }
            if let Ok(c) = &capture {
                self.withdraw_cancelled_orders(connection_id, &c.orders)?;
            }
            self.heal_amazon_amounts(connection_id, &mut parsed)?;
            let summary = run.store(kind, to_fetch(connection_id, &name, parsed))?;
            self.refresh_order_balance(connection_id)?;
            Ok(summary)
        })
    }
}

#[uniffi::export]
impl Vault {
    /// Codes of this login's orders whose booking is older than `reread_days`
    /// (#1035): the fetch skips their detail pages. Younger ones are read again,
    /// refunds and cancellations appear there later. `0` skips nothing ("Immer").
    pub fn amazon_orders_to_skip(
        self: Arc<Self>,
        connection_id: i64,
        reread_days: u32,
    ) -> Result<Vec<String>, CoreError> {
        if reread_days == 0 {
            return Ok(Vec::new());
        }
        let Some(cutoff) = crate::dates::add_days(crate::dates::today(), -i64::from(reread_days))
        else {
            return Ok(Vec::new());
        };
        let db = self.db()?;
        known_orders_before(&db, connection_id, &iso(cutoff))
    }
}

/// Order codes (from `amazon:{code}` ids, deleted ones too) booked on the
/// login's order account before `cutoff` (`YYYY-MM-DD`).
fn known_orders_before(
    db: &rusqlite::Connection,
    connection_id: i64,
    cutoff: &str,
) -> Result<Vec<String>, CoreError> {
    let mut st = db.prepare(
        "SELECT substr(t.external_id, 8) FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND a.external_ref = ?2
            AND t.external_id LIKE 'amazon:%' AND t.booking_date < ?3
          ORDER BY t.booking_date, t.external_id",
    )?;
    let codes = st
        .query_map(
            rusqlite::params![
                connection_id,
                format!("amazon-orders-{connection_id}"),
                cutoff
            ],
            |r| r.get(0),
        )?
        .collect::<Result<_, _>>()?;
    Ok(codes)
}

/// Cancelled before it was billed: the details page has no summary rows at all. Any row, also
/// one that cannot be read, keeps the booking: a billed order stays next to its refund.
fn never_billed(o: &Order) -> bool {
    o.cancelled && o.rows.is_empty()
}

impl Vault {
    /// An order taken back earlier that shows a total again was billed after all, even if the
    /// page still calls it cancelled: it is read like any other, refunds included.
    fn revive_billed_orders(
        &self,
        connection_id: i64,
        orders: &mut [Order],
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        for o in orders.iter_mut() {
            if !o.cancelled || order_cents(o).is_none_or(|t| t < 0) {
                continue;
            }
            let withdrawn: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM transactions t
                   JOIN accounts a ON a.id = t.account_id
                  WHERE a.connection_id = ?1 AND a.external_ref = ?2 AND a.archived_unix IS NULL
                    AND a.deleted_ms IS NULL AND t.external_id = ?3
                    AND t.advanzia_hold_ms < 0 AND t.deleted_ms = -t.advanzia_hold_ms)",
                rusqlite::params![
                    connection_id,
                    format!("amazon-orders-{connection_id}"),
                    format!("amazon:{}", o.code.trim())
                ],
                |r| r.get(0),
            )?;
            o.cancelled = !withdrawn;
        }
        Ok(())
    }

    /// Takes back the bookings of orders cancelled after an earlier fetch stored them;
    /// `bookings` only leaves out new ones. Reversible: a capture that bills the order again
    /// brings the booking back.
    fn withdraw_cancelled_orders(
        &self,
        connection_id: i64,
        orders: &[Order],
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let mut withdrawn_from = None;
        for o in orders.iter().filter(|o| never_billed(o)) {
            let stored: Option<(i64, i64)> = tx
                .query_row(
                    "SELECT t.id, a.id FROM transactions t
                       JOIN accounts a ON a.id = t.account_id
                      WHERE a.connection_id = ?1 AND a.external_ref = ?2 AND a.archived_unix IS NULL
                        AND a.deleted_ms IS NULL AND t.external_id = ?3 AND t.deleted_ms IS NULL",
                    rusqlite::params![
                        connection_id,
                        format!("amazon-orders-{connection_id}"),
                        format!("amazon:{}", o.code.trim())
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((id, account_id)) = stored {
                crate::sync_merge::withdraw_booking(&tx, id, crate::dates::now_ms())?;
                withdrawn_from = Some(account_id);
            }
        }
        // right away: a later step of the import may fail
        if let Some(account_id) = withdrawn_from {
            crate::opening_balance::recompute(&tx, account_id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The order account has no balance of its own: opening balance + Σ bookings. Written after
    /// every import, because withdrawn and returning bookings do not go through the increments
    /// of `store_fetch`.
    fn refresh_order_balance(&self, connection_id: i64) -> Result<(), CoreError> {
        let db = self.db()?;
        let account: Option<i64> = db
            .query_row(
                "SELECT id FROM accounts WHERE connection_id = ?1 AND external_ref = ?2
                    AND archived_unix IS NULL AND deleted_ms IS NULL",
                rusqlite::params![connection_id, format!("amazon-orders-{connection_id}")],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = account {
            crate::opening_balance::recompute(&db, id)?;
        }
        Ok(())
    }

    /// Order bookings already stored with a different total (e.g. the wrong
    /// 1,32 € read from "€1,329.00" by an older parser) are corrected in place;
    /// `store_fetch` only inserts new ids. The synthetic balance follows.
    fn heal_amazon_amounts(
        &self,
        connection_id: i64,
        parsed: &mut [Booking],
    ) -> Result<(), CoreError> {
        let account_ref = format!("amazon-orders-{connection_id}");
        let db = self.db()?;
        // one transaction for every correction: amount and balance commit
        // together, so a retry after a failure applies both again
        let tx = db.unchecked_transaction()?;
        let Ok(acc_id) = tx.query_row(
            "SELECT id FROM accounts WHERE connection_id = ?1 AND external_ref = ?2 AND archived_unix IS NULL AND deleted_ms IS NULL",
            rusqlite::params![connection_id, account_ref],
            |r| r.get::<_, i64>(0),
        ) else {
            return Ok(());
        };
        for b in parsed {
            // Refund ids historically include the amount. A rising cumulative
            // refund is the same captured row, not an additional credit.
            let prefix =
                b.id.starts_with("amazon-refund:")
                    .then(|| format!("{}:", b.id.rsplit_once(':').expect("refund id").0));
            let read =
                |r: &rusqlite::Row<'_>| -> rusqlite::Result<(i64, String, i64, i64, Option<i64>)> {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                };
            let mut old = tx
                .query_row(
                    "SELECT id, external_id, amount_cents, amount_ms, deleted_ms FROM transactions
                 WHERE account_id=?1 AND external_id=?2",
                    rusqlite::params![acc_id, b.id],
                    read,
                )
                .optional()?;
            if old.is_none()
                && let Some(prefix) = prefix
            {
                // Indexed range lookup, not one full account scan per order.
                let upper = format!("{prefix}\u{10ffff}");
                old = tx.query_row(
                    "SELECT id, external_id, amount_cents, amount_ms, deleted_ms FROM transactions
                     WHERE account_id=?1 AND external_id>=?2 AND external_id<?3
                     ORDER BY id DESC LIMIT 1",
                    rusqlite::params![acc_id, prefix, upper], read,
                ).optional()?;
            }
            if let Some((id, external_id, old, amount_ms, deleted)) = old {
                if deleted.is_some() {
                    // a withdrawn order may come back with this import, then with today's total
                    if old != b.cents {
                        tx.execute(
                            "UPDATE transactions SET amount_cents = ?1,
                                    amount_ms = next_version_stamp(amount_ms) WHERE id = ?2",
                            rusqlite::params![b.cents, id],
                        )?;
                        drop_stale_splits(&tx, id)?;
                    }
                    b.id = external_id;
                    continue;
                }
                if old != b.cents {
                    let stamp = crate::dates::next_version_stamp(amount_ms);
                    tx.execute(
                        "UPDATE transactions SET amount_cents=?1, amount_ms=?3 WHERE id=?2",
                        rusqlite::params![b.cents, id, stamp],
                    )?;
                    tx.execute(
                        "UPDATE accounts SET balance_cents=balance_cents+?1 WHERE id=?2",
                        rusqlite::params![b.cents - old, acc_id],
                    )?;
                    drop_stale_splits(&tx, id)?;
                }
                // Keep the original stable booking key (also used by sync and
                // attachments); store_fetch must recognise this as the same row.
                b.id = external_id;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// Splits summed to the old amount (#1471): a corrected total invalidates the allocation. It is
/// dropped and STAMPED newer in the caller's transaction, so the empty state survives the next
/// field merge against a peer's stale allocation.
fn drop_stale_splits(conn: &rusqlite::Connection, id: i64) -> Result<(), CoreError> {
    conn.execute(
        "UPDATE transactions SET splits_ms = next_version_stamp(splits_ms)
          WHERE id = ?1
            AND EXISTS(SELECT 1 FROM transaction_splits WHERE transaction_id = ?1)",
        rusqlite::params![id],
    )?;
    let parts: Vec<String> = conn
        .prepare_cached("SELECT uuid FROM transaction_splits WHERE transaction_id = ?1")?
        .query_map([id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    crate::tags::hide_entries(conn, id, &parts)?;
    conn.execute(
        "DELETE FROM transaction_splits WHERE transaction_id = ?1",
        rusqlite::params![id],
    )?;
    // the booking keeps the tags of its parts (#2773)
    crate::tags::normalize_part_tags(conn, Some(id))?;
    crate::planning::enforce_split_rules_for(conn, id)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::store_fetch;

    fn order(json: &str) -> Order {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn dates() {
        assert_eq!(parse_date("12. März 2025").as_deref(), Some("2025-03-12"));
        assert_eq!(parse_date("3. Januar 2024").as_deref(), Some("2024-01-03"));
        assert_eq!(parse_date("March 12, 2025").as_deref(), Some("2025-03-12"));
        assert_eq!(
            parse_date("Order placed\nMay 3, 2025").as_deref(),
            Some("2025-05-03")
        );
        assert_eq!(
            parse_date("May be delayed, ordered March 12, 2025").as_deref(),
            Some("2025-03-12")
        );
        assert_eq!(parse_date("05.11.2025").as_deref(), Some("2025-11-05"));
        assert_eq!(parse_date("bald"), None);
        assert_eq!(parse_date("31.02.2025"), None);
        assert_eq!(parse_date("Bestellung 112.03.2025"), None);
        assert_eq!(parse_date("am 29.02.2024.").as_deref(), Some("2024-02-29"));
    }

    #[test]
    fn prices() {
        assert_eq!(price_cents("169,98€"), Some(16998));
        assert_eq!(price_cents("EUR 1.234,56"), Some(123456));
        assert_eq!(price_cents("-5,00 €"), Some(-500));
        assert_eq!(price_cents("gratis"), None);
        // English site language on amazon.de
        assert_eq!(price_cents("€1,329.00"), Some(132900));
        assert_eq!(price_cents("€45.98"), Some(4598));
        assert_eq!(price_cents("-€5.00"), Some(-500));
        assert_eq!(price_cents("€0.00"), Some(0));
    }

    #[test]
    fn english_site_language_order_totals() {
        // amazon.de with English UI: "€1,329.00" used to become -1,32 €, and
        // every order below 1.000 € ("€45.98") produced no booking at all.
        let iphone = order(
            r#"{"code":"302-1","date":"February 14, 2026","items":[{"title":"Apple iPhone 17 Pro Max 256 GB"}],
                "rows":[{"label":"Item(s) Subtotal:","value":"€1,329.00"},
                        {"label":"Postage & Packing:","value":"€0.00"},
                        {"label":"Total before VAT:","value":"€1,116.81"},
                        {"label":"Grand Total:","value":"€1,329.00","bold":true}]}"#,
        );
        let small = order(
            r#"{"code":"302-2","date":"March 1, 2026",
                "rows":[{"label":"Item(s) Subtotal:","value":"€45.98"},
                        {"label":"Grand Total:","value":"€45.98","bold":true},
                        {"label":"Refund Total","value":"€10.00"}]}"#,
        );
        let b = bookings(&[iphone, small]);
        assert_eq!(b.len(), 3);
        assert_eq!((b[0].cents, b[0].date.as_str()), (-132900, "2026-02-14"));
        assert_eq!(b[1].cents, -4598);
        assert_eq!(b[2].cents, 1000);
    }

    #[test]
    fn order_becomes_debit_and_refund_credit() {
        let o = order(
            r#"{"code":"028-1234567-1234567","date":"12. März 2025",
                "items":[{"title":"USB-Kabel","qty":2},{"title":"Buch"}],
                "rows":[{"label":"Zwischensumme:","value":"40,00 €"},
                        {"label":"Gesamtsumme:","value":"45,98 €","bold":true},
                        {"label":"Erstattung gesamt","value":"10,00 €"}]}"#,
        );
        let b = bookings(&[o]);
        assert_eq!(b.len(), 2);
        assert_eq!((b[0].cents, b[0].date.as_str()), (-4598, "2025-03-12"));
        assert_eq!(b[0].id, "amazon:028-1234567-1234567");
        assert!(b[0].purpose.contains("2× USB-Kabel; Buch"));
        assert_eq!(b[1].cents, 1000);
    }

    #[test]
    fn cancelled_or_undated_orders_are_skipped() {
        let c = order(
            r#"{"code":"1","date":"1. Mai 2025","cancelled":true,"rows":[{"label":"Gesamtsumme","value":"9,99 €"}]}"#,
        );
        let u =
            order(r#"{"code":"2","date":"","rows":[{"label":"Gesamtsumme","value":"9,99 €"}]}"#);
        assert!(bookings(&[c, u]).is_empty());
    }

    #[test]
    fn digital_order_total_ignores_pre_tax_row() {
        let o = order(
            r#"{"code":"D01-1","date":"9. November 2026","rows":[{"label":"Artikel-Zwischensumme:","value":"9,30 €"},{"label":"Gesamtbetrag vor Steuern:","value":"8,40 €"},{"label":"MwSt:","value":"1,59 €"},{"label":"Gesamtbetrag für diese Bestellung:","value":"9,99 €"}]}"#,
        );
        assert_eq!(bookings(&[o])[0].cents, -999);
    }

    #[test]
    fn zero_euro_order_is_kept_as_zero_booking() {
        let o = order(
            r#"{"code":"D01-2","date":"3. November 2026","items":[{"title":"Hörbuch"}],"rows":[{"label":"Artikel-Zwischensumme:","value":"0,00 €"},{"label":"Gesamtbetrag für diese Bestellung:","value":"0,00 €"}]}"#,
        );
        let b = bookings(&[o]);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].cents, 0);
        assert!(b[0].purpose.contains("Hörbuch"));
    }

    /// Order summary of amazon.de with a gift card row, as `bookings` cents.
    fn summary_cents(rows: &[(&str, &str)]) -> Vec<i64> {
        let rows = rows
            .iter()
            .map(|&(label, value)| Row {
                label: label.into(),
                value: value.into(),
                bold: false,
            })
            .collect();
        let o = Order {
            code: "302-1".into(),
            date: "1. Mai 2025".into(),
            rows,
            ..Default::default()
        };
        bookings(&[o]).iter().map(|b| b.cents).collect()
    }

    #[test]
    fn order_paid_with_gift_card_balance_keeps_its_value() {
        let full = [
            ("Zwischensumme:", "40,00 €"),
            ("Verpackung & Versand:", "0,00 €"),
            ("Gesamt vor USt.:", "40,00 €"),
            ("Geschätzte USt.:", "7,60 €"),
            ("Summe:", "47,60 €"),
            ("Geschenkgutschein(e):", "-47,60 €"),
            ("Gesamtsumme:", "0,00 €"),
        ];
        assert_eq!(summary_cents(&full), [-4760]);
        // the rest was paid by card; the page may use a real minus sign
        let part = [
            ("Summe:", "47,60 €"),
            ("Geschenkgutschein(e):", "\u{2212}20,00 €"),
            ("Gesamtsumme:", "27,60 €"),
        ];
        assert_eq!(summary_cents(&part), [-4760]);
        let english = [("Gift Card Amount:", "-€20.00"), ("Grand Total:", "€27.60")];
        assert_eq!(summary_cents(&english), [-4760]);
    }

    #[test]
    fn return_of_an_order_paid_with_gift_card_balance_nets_out() {
        let order = |refund| {
            summary_cents(&[
                ("Summe:", "47,60 €"),
                ("Geschenkgutschein(e):", "-47,60 €"),
                ("Gesamtsumme:", "0,00 €"),
                ("Summe der Erstattung", refund),
            ])
        };
        assert_eq!(order("47,60 €"), [-4760, 4760]);
        assert_eq!(order("10,00 €"), [-4760, 1000]);
    }

    #[test]
    fn discounts_and_unclear_rows_do_not_raise_the_total() {
        for label in [
            "Aktionsgutschein:",
            "Gutschein eingelöst:",
            "Rabatt:",
            "Geschenkverpackung:",
            "Gift Wrap:",
            "Promotion Applied:",
        ] {
            let rows = [(label, "-5,00 €"), ("Gesamtsumme:", "0,00 €")];
            assert_eq!(summary_cents(&rows), [0], "{label}");
        }
        // a gift card that was bought, not redeemed
        let bought = [
            ("Geschenkgutschein:", "25,00 €"),
            ("Gesamtsumme:", "25,00 €"),
        ];
        assert_eq!(summary_cents(&bought), [-2500]);
        // "Summe" contradicts the sum: the total stays as Amazon shows it
        let odd = [
            ("Summe:", "30,00 €"),
            ("Geschenkgutschein(e):", "-20,00 €"),
            ("Gesamtsumme:", "5,00 €"),
        ];
        assert_eq!(summary_cents(&odd), [-500]);
        // digital orders: unknown whether this total is before the deduction
        let digital = [
            ("Geschenkgutschein:", "-9,99 €"),
            ("Gesamtbetrag für diese Bestellung:", "9,99 €"),
        ];
        assert_eq!(summary_cents(&digital), [-999]);
    }

    #[test]
    fn reimport_corrects_a_stored_zero_total_paid_with_gift_card_balance() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-gift");
        // stored by a version that only saw the grand total
        let old = r#"{"orders":[{"code":"302-1","date":"1. Mai 2025","rows":[
            {"label":"Gesamtsumme:","value":"0,00 €"}]}]}"#;
        Arc::clone(&v)
            .import_amazon_orders(conn, old.into())
            .unwrap();
        let amount_and_balance = || -> (i64, i64) {
            v.db()
                .unwrap()
                .query_row(
                    "SELECT t.amount_cents, a.balance_cents FROM transactions t
                       JOIN accounts a ON a.id = t.account_id",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap()
        };
        assert_eq!(amount_and_balance(), (0, 0));
        let json = r#"{"orders":[{"code":"302-1","date":"1. Mai 2025","rows":[
            {"label":"Summe:","value":"47,60 €"},
            {"label":"Geschenkgutschein(e):","value":"-47,60 €"},
            {"label":"Gesamtsumme:","value":"0,00 €"}]}]}"#;
        for _ in 0..2 {
            Arc::clone(&v)
                .import_amazon_orders(conn, json.into())
                .unwrap();
            assert_eq!(amount_and_balance(), (-4760, -4760));
        }
    }

    #[test]
    fn falls_back_to_last_bold_row() {
        let o = order(
            r#"{"code":"3","date":"1. Mai 2025","rows":[{"label":"Summe","value":"7,00 €"},{"label":"Endbetrag","value":"8,50 €","bold":true}]}"#,
        );
        assert_eq!(bookings(&[o])[0].cents, -850);
    }

    #[test]
    fn item_refs_follow_the_purpose_items() {
        let o = order(
            r#"{"code":"302-1","date":"1. Mai 2025","items":[
                {"title":"USB-Kabel","qty":2,"asin":"B08XYZ1234"},
                {"title":"  "},
                {"title":"Buch"},
                {"title":"Stuhl","asin":"nicht gültig"},
                {"title":"Lampe","asin":"3453146883"}],
              "rows":[{"label":"Gesamtsumme","value":"9,00 €","bold":true}]}"#,
        );
        let b = &bookings(&[o])[0];
        // one entry per purpose item (the blank title is skipped), "" = unknown
        assert_eq!(
            b.purpose,
            "2× USB-Kabel; Buch; Stuhl; Lampe – Bestellung 302-1"
        );
        assert_eq!(b.item_refs, "B08XYZ1234,,,3453146883");
        // the purpose stays free of product ids
        assert!(!b.purpose.contains("B08XYZ1234"));
        // no ASIN at all: nothing stored
        let none = order(
            r#"{"code":"302-2","date":"1. Mai 2025","items":[{"title":"Buch"}],
                "rows":[{"label":"Gesamtsumme","value":"9,00 €","bold":true}]}"#,
        );
        assert_eq!(bookings(&[none])[0].item_refs, "");
        assert!(is_asin("B0ABCDEFGH") && !is_asin("b0abcdefgh") && !is_asin("B0ABC"));
    }

    #[test]
    fn reimport_stores_item_refs_on_the_booking() {
        let p_dir = crate::test_support::TempDir::new("girocrab-amazon-asin");
        let p = p_dir.join("v.db");
        let v = Vault::open(p.to_string_lossy().to_string(), vec![8u8; 32]).unwrap();
        let conn = v
            .add_bank_connection(
                ConnectorKind::AmazonOrders,
                "Amazon Bestellungen".into(),
                String::new(),
            )
            .unwrap();
        let rows = r#""rows":[{"label":"Grand Total:","value":"€12.00","bold":true}]"#;
        let refs = |v: &Arc<Vault>| -> Vec<String> {
            v.list_transactions(Default::default())
                .unwrap()
                .transactions
                .into_iter()
                .map(|t| t.item_refs)
                .collect()
        };
        // imported before product ids were captured
        let old = format!(
            r#"{{"orders":[{{"code":"302-1","date":"February 14, 2026","items":[{{"title":"Kabel"}}],{rows}}}]}}"#
        );
        Arc::clone(&v).import_amazon_orders(conn, old).unwrap();
        assert_eq!(refs(&v), vec![String::new()]);
        let new = format!(
            r#"{{"orders":[{{"code":"302-1","date":"February 14, 2026","items":[{{"title":"Kabel","asin":"B08XYZ1234"}}],{rows}}}]}}"#
        );
        Arc::clone(&v)
            .import_amazon_orders(conn, new.clone())
            .unwrap();
        assert_eq!(refs(&v), vec!["B08XYZ1234".to_string()]);
        // a later import never replaces a stored value
        let other = new.replace("B08XYZ1234", "B0OTHER123");
        Arc::clone(&v).import_amazon_orders(conn, other).unwrap();
        assert_eq!(refs(&v), vec!["B08XYZ1234".to_string()]);
        // every import is in the Abrufprotokoll, a failed one too (#3740)
        assert!(
            Arc::clone(&v)
                .import_amazon_orders(conn, "no JSON".into())
                .is_err()
        );
        let log = v.list_sync_log(Default::default()).unwrap();
        assert_eq!(log.len(), 4);
        assert_eq!(log[0].outcome, crate::sync_log::SyncLogOutcome::Error);
        assert_eq!((log[3].connection_id, log[3].imported), (Some(conn), 1));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn reimport_corrects_wrong_stored_total() {
        let p_dir = crate::test_support::TempDir::new("girocrab-amazon");
        let p = p_dir.join("v.db");
        let v = Vault::open(p.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
        let conn = v
            .add_bank_connection(
                ConnectorKind::AmazonOrders,
                "Amazon Bestellungen".into(),
                String::new(),
            )
            .unwrap();
        let acc = format!("amazon-orders-{conn}");
        let wrong = vec![Booking {
            id: "amazon:302-1".into(),
            date: "2026-02-14".into(),
            cents: -132,
            purpose: "iPhone".into(),
            text: "Amazon-Bestellung",
            item_refs: String::new(),
        }];
        store_fetch(
            &v,
            ConnectorKind::AmazonOrders,
            conn,
            to_fetch(conn, "Amazon", wrong),
        )
        .unwrap();
        let json = r#"{"orders":[{"code":"302-1","date":"February 14, 2026","items":[{"title":"iPhone"}],
            "rows":[{"label":"Grand Total:","value":"€1,329.00","bold":true}]}]}"#;
        Arc::clone(&v)
            .import_amazon_orders(conn, json.into())
            .unwrap();
        let db = v.db().unwrap();
        let (amount, balance): (i64, i64) = db
            .query_row(
                "SELECT t.amount_cents, a.balance_cents FROM transactions t JOIN accounts a ON a.id = t.account_id
                 WHERE a.external_ref = ?1",
                [acc],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((amount, balance), (-132900, -132900));
        drop(db);
        let _ = std::fs::remove_file(p);
    }

    fn amazon_vault(tag: &str) -> (crate::test_support::TempDir, Arc<Vault>, i64) {
        let dir = crate::test_support::TempDir::new(tag);
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![6u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonOrders, "Amazon".into(), String::new())
            .unwrap();
        (dir, v, conn)
    }

    fn stored(v: &Vault, conn: i64, bookings: &[(&str, &str)]) {
        let b = bookings
            .iter()
            .map(|(id, date)| Booking {
                id: (*id).into(),
                date: (*date).into(),
                cents: -100,
                purpose: "x".into(),
                text: "Amazon-Bestellung",
                item_refs: String::new(),
            })
            .collect();
        store_fetch(
            v,
            ConnectorKind::AmazonOrders,
            conn,
            to_fetch(conn, "Amazon", b),
        )
        .unwrap();
    }

    /// #3974: a corrected total drops the parts; their tags stay known for a merge with a
    /// device that still has them.
    #[test]
    fn a_corrected_total_keeps_the_tags_of_its_parts_for_a_merge() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-parts");
        stored(&v, conn, &[("amazon:302-1", "2026-02-14")]);
        let id: i64 = v
            .db()
            .unwrap()
            .query_row("SELECT id FROM transactions", [], |r| r.get(0))
            .unwrap();
        let line = |amount_cents| crate::models::TransactionSplitInput {
            uuid: None,
            category_id: None,
            amount_cents,
            note: String::new(),
        };
        v.set_transaction_splits(id, vec![line(-60), line(-40)])
            .unwrap();
        let part = v.list_transaction_splits(id).unwrap()[0].uuid.clone();
        let tag = v.create_tag("Büro".into(), String::new()).unwrap().id;
        v.set_part_tags(id, part.clone(), vec![tag]).unwrap();
        let json = r#"{"orders":[{"code":"302-1","date":"February 14, 2026","items":[{"title":"x"}],
            "rows":[{"label":"Grand Total:","value":"€2.00","bold":true}]}]}"#;
        Arc::clone(&v)
            .import_amazon_orders(conn, json.into())
            .unwrap();
        assert!(v.list_transaction_splits(id).unwrap().is_empty());
        let kept: bool = v
            .db()
            .unwrap()
            .query_row(
                "SELECT tag_uuids = (SELECT json_array(uuid) FROM tags WHERE id = ?2)
                   FROM hidden_part_tags WHERE part_uuid = ?1",
                rusqlite::params![part, tag],
                |r| r.get(0),
            )
            .unwrap();
        assert!(kept);
    }

    /// #1035: known orders before the cutoff are not read again; younger ones
    /// are, because refunds and cancellations show up later.
    #[test]
    fn known_orders_before_the_cutoff_are_skipped() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-known");
        stored(
            &v,
            conn,
            &[
                ("amazon:302-old", "2026-05-01"),
                ("amazon:302-new", "2026-11-01"),
                ("amazon-refund:302-old:0:500", "2026-05-01"),
            ],
        );
        let (_dir2, other, other_conn) = amazon_vault("girocrab-amazon-known-other");
        stored(
            &other,
            other_conn,
            &[("amazon:302-elsewhere", "2026-01-01")],
        );
        let db = v.db().unwrap();
        assert_eq!(
            known_orders_before(&db, conn, "2026-08-23").unwrap(),
            vec!["302-old".to_string()]
        );
        assert!(
            known_orders_before(&db, conn + 1, "2026-08-23")
                .unwrap()
                .is_empty()
        );
    }

    /// "Immer": every order is read again, as before.
    #[test]
    fn reread_always_skips_nothing() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-always");
        stored(&v, conn, &[("amazon:302-old", "2015-05-01")]);
        assert!(
            Arc::clone(&v)
                .amazon_orders_to_skip(conn, 0)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            Arc::clone(&v).amazon_orders_to_skip(conn, 90).unwrap(),
            vec!["302-old".to_string()]
        );
    }

    /// Every order found was skipped: the fetch ends normally with 0 new bookings.
    #[test]
    fn import_without_orders_is_a_normal_result() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-none");
        let s = Arc::clone(&v)
            .import_amazon_orders(conn, r#"{"orders":[]}"#.into())
            .unwrap();
        assert_eq!(s.transactions_imported, 0);
        // a capture whose orders cannot be read is still an error
        assert!(
            Arc::clone(&v)
                .import_amazon_orders(conn, r#"{"orders":[{"code":"","date":"bald"}]}"#.into())
                .is_err()
        );
    }

    const BILLED: &str = r#"{"orders":[
        {"code":"302-1","date":"5. März 2026","items":[{"title":"Artikel A"}],
         "rows":[{"label":"Gesamtsumme:","value":"25,00 €","bold":true}]},
        {"code":"302-2","date":"6. März 2026","items":[{"title":"Artikel B"}],
         "rows":[{"label":"Gesamtsumme:","value":"10,00 €","bold":true}]}]}"#;

    /// Live bookings (id, cents) and the balance of the login's order account.
    fn live(v: &Vault, conn: i64) -> (Vec<(String, i64)>, i64) {
        let db = v.db().unwrap();
        let mut st = db
            .prepare(
                "SELECT t.external_id, t.amount_cents FROM transactions t
                   JOIN accounts a ON a.id = t.account_id
                  WHERE a.connection_id = ?1 AND t.deleted_ms IS NULL ORDER BY t.external_id",
            )
            .unwrap();
        let rows = st
            .query_map([conn], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let balance = db
            .query_row(
                "SELECT balance_cents FROM accounts WHERE connection_id = ?1",
                [conn],
                |r| r.get(0),
            )
            .unwrap();
        (rows, balance)
    }

    /// Fetched first, cancelled at Amazon afterwards: the stored booking goes, once, and the
    /// balance follows. The details page of such an order has no summary rows.
    #[test]
    fn order_cancelled_after_the_first_fetch_is_removed() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-cancelled");
        Arc::clone(&v)
            .import_amazon_orders(conn, BILLED.into())
            .unwrap();
        assert_eq!(live(&v, conn).1, -3500);
        let cancelled = r#"{"code":"302-1","date":"5. März 2026",
            "items":[{"title":"Artikel A"}],"rows":[],"cancelled":true}"#;
        let other = r#"{"code":"302-2","date":"6. März 2026","items":[{"title":"Artikel B"}],
            "rows":[{"label":"Gesamtsumme:","value":"10,00 €","bold":true}]}"#;
        // read again with the other orders, then as the only one of the capture
        for orders in [format!("{cancelled},{other}"), cancelled.to_string()] {
            Arc::clone(&v)
                .import_amazon_orders(conn, format!(r#"{{"orders":[{orders}]}}"#))
                .unwrap();
            assert_eq!(
                live(&v, conn),
                (vec![("amazon:302-2".to_string(), -1000)], -1000)
            );
        }
    }

    /// A billed order whose money came back keeps its booking next to the refund.
    #[test]
    fn cancelled_order_with_a_refund_keeps_its_booking() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-cancelled-refund");
        Arc::clone(&v)
            .import_amazon_orders(conn, BILLED.into())
            .unwrap();
        let before = live(&v, conn);
        let refunded = r#"{"orders":[{"code":"302-1","date":"5. März 2026","cancelled":true,
            "rows":[{"label":"Summe der Erstattung","value":"25,00 €"}]}]}"#;
        Arc::clone(&v)
            .import_amazon_orders(conn, refunded.into())
            .unwrap();
        assert_eq!(live(&v, conn), before);
    }

    /// A summary row that cannot be read is no proof that nothing was billed.
    #[test]
    fn cancelled_order_with_an_unreadable_total_keeps_its_booking() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-cancelled-unreadable");
        Arc::clone(&v)
            .import_amazon_orders(conn, BILLED.into())
            .unwrap();
        let before = live(&v, conn);
        let unreadable = r#"{"orders":[{"code":"302-1","date":"5. März 2026","cancelled":true,
            "rows":[{"label":"Gesamtbetrag für diese Bestellung","value":"1.234.567"}]}]}"#;
        Arc::clone(&v)
            .import_amazon_orders(conn, unreadable.into())
            .unwrap();
        assert_eq!(live(&v, conn), before);
    }

    /// An order billed after all comes back with its current total, and the balance counts it once.
    #[test]
    fn withdrawn_order_returns_with_its_current_total() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-cancelled-returns");
        let import = |json: &str| {
            Arc::clone(&v)
                .import_amazon_orders(conn, json.into())
                .unwrap();
        };
        import(BILLED);
        import(r#"{"orders":[{"code":"302-1","date":"5. März 2026","rows":[],"cancelled":true}]}"#);
        assert_eq!(live(&v, conn).1, -1000);
        for _ in 0..2 {
            import(&BILLED.replace("25,00", "30,00"));
            assert_eq!(
                live(&v, conn),
                (
                    vec![
                        ("amazon:302-1".to_string(), -3000),
                        ("amazon:302-2".to_string(), -1000)
                    ],
                    -4000
                )
            );
        }
    }

    /// Parts of the old total must not survive an order that returns with another one.
    #[test]
    fn withdrawn_order_returning_with_another_total_drops_its_parts() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-cancelled-parts");
        let import = |json: &str| {
            Arc::clone(&v)
                .import_amazon_orders(conn, json.into())
                .unwrap();
        };
        import(BILLED);
        let id: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT id FROM transactions WHERE external_id = 'amazon:302-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let line = |amount_cents| crate::models::TransactionSplitInput {
            uuid: None,
            category_id: None,
            amount_cents,
            note: String::new(),
        };
        v.set_transaction_splits(id, vec![line(-1000), line(-1500)])
            .unwrap();
        import(r#"{"orders":[{"code":"302-1","date":"5. März 2026","rows":[],"cancelled":true}]}"#);
        import(&BILLED.replace("25,00", "30,00"));
        assert!(v.list_transaction_splits(id).unwrap().is_empty());
    }

    /// The balance follows in the withdrawal itself: it is right even if storing the rest of the
    /// import fails.
    #[test]
    fn a_failed_import_leaves_the_balance_without_the_withdrawn_order() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-cancelled-balance");
        Arc::clone(&v)
            .import_amazon_orders(conn, BILLED.into())
            .unwrap();
        v.db()
            .unwrap()
            .execute_batch(
                "CREATE TEMP TRIGGER fail_store BEFORE INSERT ON transactions
                 WHEN NEW.external_id = 'amazon:302-3' BEGIN SELECT RAISE(ABORT, 'test'); END",
            )
            .unwrap();
        let next = r#"{"orders":[
            {"code":"302-1","date":"5. März 2026","rows":[],"cancelled":true},
            {"code":"302-3","date":"7. März 2026","items":[{"title":"Artikel C"}],
             "rows":[{"label":"Gesamtsumme:","value":"5,00 €","bold":true}]}]}"#;
        assert!(
            Arc::clone(&v)
                .import_amazon_orders(conn, next.into())
                .is_err()
        );
        assert_eq!(
            live(&v, conn),
            (vec![("amazon:302-2".to_string(), -1000)], -1000)
        );
    }

    /// A total on a withdrawn order brings it back, also while the page still says cancelled;
    /// a cancelled order that was never stored stays out.
    #[test]
    fn withdrawn_order_with_a_total_returns_while_still_marked_cancelled() {
        let (_dir, v, conn) = amazon_vault("girocrab-amazon-cancelled-billed");
        let import = |json: &str| {
            Arc::clone(&v)
                .import_amazon_orders(conn, json.into())
                .unwrap();
        };
        import(BILLED);
        import(r#"{"orders":[{"code":"302-1","date":"5. März 2026","rows":[],"cancelled":true}]}"#);
        import(
            r#"{"orders":[
            {"code":"302-1","date":"5. März 2026","cancelled":true,
             "rows":[{"label":"Gesamtsumme:","value":"25,00 €","bold":true}]},
            {"code":"302-9","date":"7. März 2026","cancelled":true,
             "rows":[{"label":"Gesamtsumme:","value":"5,00 €","bold":true}]}]}"#,
        );
        assert_eq!(
            live(&v, conn),
            (
                vec![
                    ("amazon:302-1".to_string(), -2500),
                    ("amazon:302-2".to_string(), -1000)
                ],
                -3500
            )
        );
    }
}
