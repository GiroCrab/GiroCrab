//! Commerzbank Business Card / Corporate Card: booked card bookings from the
//! "Firmenkartenportal" (firmenkartenportal.commerzbank.com, operated by Nexi).
//! The sign-in (user name, password, reCAPTCHA, second factor) and every request stay
//! inside the embedded browser; only the whitelisted card and booking fields cross the
//! bridge. No cookie, token or password enters this module. The portal's interface is
//! undocumented and may change. Design: `docs/commerzbank-firmenkarten-connector.md`.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use jiff::civil::Date;
use serde_json::Value;

use super::{FetchResult, RemoteAccount, RemoteTransaction, SyncSummary};
use crate::{
    error::{CoreError, CoreResult},
    i18n::{tr, trf},
    models::{AccountKind, ConnectorKind},
    vault::Vault,
};

/// Bookings the portal reports as settled. Everything else (authorisations that are not
/// booked yet) is left out: such a row can still change or disappear. One that already has a
/// booking date does not fit that: it is left out with a warning.
const BOOKED: &str = "R";
/// A card the portal still lets its holder pay with.
const ACTIVE: &str = "ACTIVE";

/// A card with any broken booking is left out as a whole rather than imported in part; a fetch
/// without a card that could be read is rejected.
fn invalid() -> CoreError {
    CoreError::InvalidInput {
        message: tr("Commerzbank Firmenkartenportal: Unvollständige oder ungültige Portalantwort. Es wurden keine Daten übernommen.").into(),
    }
}

fn text<'a>(v: &'a Value, key: &str) -> CoreResult<&'a str> {
    v[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)
}

fn optional<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().map(str::trim).unwrap_or_default()
}

/// Runs of white space become one blank ("BEISPIEL   HOTEL" -> "BEISPIEL HOTEL").
fn squeezed(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `2026-03-04` or `2026-03-04T17:05:12` -> `2026-03-04`; anything that is not a date is refused.
fn date(v: &Value, key: &str) -> CoreResult<String> {
    let all = text(v, key)?;
    let s = all.get(..10).ok_or_else(invalid)?;
    if !matches!(all.as_bytes().get(10), None | Some(b'T')) {
        return Err(invalid());
    }
    Date::strptime("%Y-%m-%d", s).map_err(|_| invalid())?;
    Ok(s.into())
}

fn currency(v: &Value, key: &str) -> CoreResult<String> {
    let c = text(v, key)?;
    (c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))
        .then(|| c.to_owned())
        .ok_or_else(invalid)
}

fn last4(v: &Value, key: &str) -> CoreResult<String> {
    let s = text(v, key)?;
    (s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.to_owned())
        .ok_or_else(invalid)
}

/// The portal reports charges as positive numbers; the account books them as outflow.
/// A refund is expected negative and becomes a credit (sign of refunds not yet verified).
fn outflow_cents(v: &Value) -> CoreResult<i64> {
    let cents = crate::money::json_number_to_cents_rounded(v).map_err(|_| invalid())?;
    cents.checked_neg().ok_or_else(invalid)
}

/// The portal shows the card's amounts as display text ("3.198,99").
fn display_cents(v: &Value) -> Option<i64> {
    crate::money::parse_cents(v.as_str()?).ok()
}

/// A booked row: the last digits of the card it was paid with and its bookings (`None`: it cannot
/// be read).
type Row<'a> = (&'a str, Option<Vec<RemoteTransaction>>);

/// One card of the snapshot that the page script fetched bookings for.
struct Card<'a> {
    account: RemoteAccount,
    last4: String,
    /// Its booked rows, each with the last digits of the card it was paid with.
    rows: Vec<Row<'a>>,
    /// The digits of its rows that have a booking date but are not reported as booked.
    unclear: Vec<&'a str>,
    spent: Option<i64>,
    limit: Option<i64>,
    /// The portal failed on a longer range: older bookings may be missing.
    shortened: bool,
    /// The list covers this many days before the fetch.
    days: Option<i64>,
}

fn card<'a>(c: &'a Value) -> CoreResult<Option<Card<'a>>> {
    // every listed card is validated, also one without bookings
    let last4 = last4(c, "last4")?;
    let id = text(c, "id")?;
    if !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(invalid());
    }
    let currency = currency(c, "currency")?;
    text(c, "status")?;
    let Some(rows) = c.get("transactions").filter(|t| !t.is_null()) else {
        return Ok(None); // listed, but not fetched (a blocked card next to an active one)
    };
    let rows = rows.as_array().ok_or_else(invalid)?;
    let account = RemoteAccount {
        external_ref: format!("commerzbankcards:{id}"),
        name: format!("{} {last4}", tr("Commerzbank Firmenkarte")),
        owner: String::new(),
        iban: String::new(),
        account_number: format!("**** {last4}"),
        currency,
        kind: AccountKind::CreditCard,
        balance_cents: 0,
        balance_date: String::new(),
    };
    Ok(Some(Card {
        rows: booked(rows, &account),
        unclear: rows
            .iter()
            .filter(|t| !maybe_booked(t) && !optional(t, "accountingDate").is_empty())
            .map(|t| optional(t, "cardLast4"))
            .collect(),
        account,
        last4,
        spent: display_cents(&c["spent"]),
        limit: display_cents(&c["limit"]).filter(|cents| *cents >= 0),
        shortened: c["shortened"].as_bool() == Some(true),
        days: c["days"].as_i64(),
    }))
}

/// The bookings of one row: the charge and, for a payment in a foreign currency, the
/// foreign-use fee the portal lists with it (charged in addition to the converted amount).
fn bookings(t: &Value, account: &RemoteAccount) -> CoreResult<Vec<RemoteTransaction>> {
    let id = text(t, "id")?;
    let cur = currency(t, "currency")?;
    if cur != account.currency {
        return Err(invalid());
    }
    let description = squeezed(optional(t, "description"));
    // a row without a merchant (an entry of the bank itself) is named by its description
    let merchant = match squeezed(optional(t, "merchant")) {
        name if name.is_empty() => squeezed(text(t, "description")?),
        name => name,
    };
    let booking_date = date(t, "accountingDate")?;
    let value_date = date(t, "transactionDate")?;
    let mut purpose = [optional(t, "location"), optional(t, "nation")]
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| squeezed(s))
        .collect::<Vec<_>>()
        .join(", ");
    // the amount in the currency the merchant charged, when it is not the card's
    if let (Some(original), Ok(original_currency)) = (
        Some(&t["originalAmount"]).filter(|v| !v.is_null()),
        currency(t, "originalCurrency"),
    ) && original_currency != cur
    {
        let cents = crate::money::json_number_to_cents_rounded(original).map_err(|_| invalid())?;
        if !purpose.is_empty() {
            purpose.push_str(" · ");
        }
        purpose.push_str(&crate::money::format_cents(cents, original_currency));
    }
    let mut out = vec![RemoteTransaction {
        account_ref: account.external_ref.clone(),
        external_id: format!("commerzbankcards:{id}"),
        booking_date: booking_date.clone(),
        value_date: value_date.clone(),
        amount_cents: outflow_cents(&t["amount"])?,
        currency: cur.clone(),
        counterparty: merchant.clone(),
        purpose,
        booking_text: description,
        ..Default::default()
    }];
    let fee = &t["fee"];
    if !fee.is_null() {
        let cents = outflow_cents(fee)?;
        if cents != 0 {
            if currency(t, "feeCurrency")? != cur {
                return Err(invalid());
            }
            out.push(RemoteTransaction {
                account_ref: account.external_ref.clone(),
                external_id: format!("commerzbankcards:{id}:fee"),
                booking_date,
                value_date,
                amount_cents: cents,
                currency: cur,
                counterparty: "Commerzbank".into(),
                purpose: trf("Auslandseinsatzentgelt zu {0}", &[&merchant]),
                booking_text: tr("Entgelt").into(),
                ..Default::default()
            });
        }
    }
    Ok(out)
}

/// Bookings of this login that are already stored: `external_id` -> accounts holding it.
type Stored = HashMap<String, HashSet<String>>;

/// Reported as booked, or without a readable status.
fn maybe_booked(t: &Value) -> bool {
    !matches!(text(t, "status"), Ok(status) if status != BOOKED)
}

/// The booked rows of one card's list. A row that is not booked yet is left out unread: the
/// portal fills in its booking date and final amount only later.
fn booked<'a>(rows: &'a [Value], account: &RemoteAccount) -> Vec<Row<'a>> {
    rows.iter()
        .filter(|t| maybe_booked(t))
        .map(|t| {
            let rows = text(t, "status").and_then(|_| bookings(t, account));
            (optional(t, "cardLast4"), rows.ok())
        })
        .collect()
}

/// The card (index) a booking of a list belongs to: the one it was paid with, else (paid with a
/// card that is not fetched, such as the blocked predecessor) the one whose list this is. The
/// last digits need not be unique, so the list's own card comes first and digits that several
/// cards of the login have, fetched or not, decide nothing. `None`: it may belong to a card that
/// failed (one without digits may be any card); it is imported once that card can be read again,
/// never into another account.
fn owner(
    index: usize,
    paid_with: &str,
    cards: &[Card],
    listed: &[Value],
    failed: &HashSet<String>,
) -> Option<usize> {
    if !paid_with.is_empty() && (failed.contains(paid_with) || failed.contains("?")) {
        return None;
    }
    let same = listed.iter().filter(|c| optional(c, "last4") == paid_with);
    if paid_with == cards[index].last4 || same.count() != 1 {
        return Some(index);
    }
    let currency = &cards[index].account.currency;
    let other = cards
        .iter()
        .position(|c| c.last4 == paid_with && c.account.currency == *currency);
    Some(other.unwrap_or(index))
}

fn skipped(card: &str) -> String {
    trf(
        "Commerzbank Firmenkartenportal: Die Umsätze der Karte {0} konnten nicht gelesen werden, sie wurde übersprungen.",
        &[&card],
    )
}

/// The first day a list of `days` days covers, if the login was last fetched before it: what was
/// booked in between is in neither fetch.
fn gap_end(last_fetch: Date, today: Date, days: i64) -> Option<Date> {
    let from = today
        .checked_sub(jiff::Span::new().try_days(days).ok()?)
        .ok()?;
    (last_fetch < from).then_some(from)
}

/// `switched_off`: accounts of this login whose bookings are not stored (account selection,
/// archived, deleted). `last_fetch`: see [`last_fetch`].
fn snapshot(
    json: &str,
    stored: &Stored,
    switched_off: &[String],
    last_fetch: Option<Date>,
) -> CoreResult<FetchResult> {
    let root: Value = serde_json::from_str(json).map_err(|_| invalid())?;
    if root["version"].as_i64() != Some(1) {
        return Err(invalid());
    }
    let balance_date = date(&root, "fetchedOn")?;
    let today: Date = balance_date.parse().map_err(|_| invalid())?;
    let listed = root["cards"].as_array().ok_or_else(invalid)?;
    let active = |c: &Value| optional(c, "status") == ACTIVE;
    let any_active = listed.iter().any(active);
    let mut result = FetchResult {
        // a card that another login already imported is then recognised (account selection)
        bank_name: Some("Commerzbank Firmenkartenportal".into()),
        ..Default::default()
    };
    // A card that could not be read is left out as a whole and named in a warning; the
    // others are imported.
    let mut failed = HashSet::new();
    let mut cards = Vec::new();
    for c in listed {
        // A blocked card next to an active one is not needed: it neither fails nor warns.
        let blocked = !optional(c, "status").is_empty() && !active(c);
        if blocked && any_active && c["transactions"].is_null() && c["failed"] != true {
            continue;
        }
        // an active card without its list is a failed one, too
        let read = if c["failed"] == true || (active(c) && c["transactions"].is_null()) {
            Err(invalid())
        } else {
            card(c)
        };
        match read {
            Ok(Some(card)) => {
                if !active(c) && any_active {
                    // a blocked card is only imported when the login has no active one
                    return Err(invalid());
                }
                cards.push(card);
            }
            Ok(None) => {} // listed, but not fetched
            Err(_) => {
                let digits = last4(c, "last4").unwrap_or_else(|_| "?".into());
                result.warnings.push(skipped(&digits));
                failed.insert(digits);
            }
        }
    }
    if cards.is_empty() {
        return Err(if result.warnings.is_empty() {
            CoreError::InvalidInput {
                message: tr("Commerzbank Firmenkartenportal: Keine Karte mit Umsatzliste gefunden. Bitte im Portal anmelden und die Startseite mit der Karte öffnen.").into(),
            }
        } else {
            invalid()
        });
    }
    let mut refs = HashSet::new();
    if !cards
        .iter()
        .all(|c| refs.insert(c.account.external_ref.clone()))
    {
        return Err(invalid());
    }
    // A booking that cannot be read fails the card it belongs to, and only that one. All of them
    // are found first, so that the order of the cards does not matter.
    let broken: HashSet<_> = (0..cards.len())
        .flat_map(|index| cards[index].rows.iter().map(move |row| (index, row)))
        .filter(|(_, (_, rows))| rows.is_none())
        .filter_map(|(index, (paid_with, _))| owner(index, paid_with, &cards, listed, &failed))
        .collect();
    let mut index = 0;
    cards.retain(|card| {
        let keep = !broken.contains(&index);
        if !keep {
            result.warnings.push(skipped(&card.last4));
            failed.insert(card.last4.clone());
        }
        index += 1;
        keep
    });
    if cards.is_empty() {
        return Err(invalid());
    }
    // Cards of one billing account deliver the same list (a replacement card next to its
    // blocked predecessor, several holders of one company): each booking is imported once.
    // The list of an account that is switched off comes last, so that it takes no booking that
    // an account in use can hold.
    let mut order: Vec<_> = (0..cards.len()).collect();
    order.sort_by_key(|i| switched_off.contains(&cards[*i].account.external_ref));
    // A booking keeps the account it was stored in: the list of a replacement card also holds
    // what was imported into the account of its predecessor. `None`: stored in an account that
    // is not part of this fetch.
    let account_of = |owner: usize, id: &str| {
        let account = &cards[owner].account.external_ref;
        match stored.get(id) {
            Some(holders) if !holders.contains(account) => cards
                .iter()
                .map(|c| &c.account.external_ref)
                .find(|r| holders.contains(*r)),
            _ => Some(account),
        }
    };
    let mut seen = HashSet::new();
    let mut accounts = HashMap::new();
    // readable accounts with new bookings that wait because of a failed card (`owner`)
    let mut waiting = HashSet::new();
    let rows = order
        .iter()
        .flat_map(|index| cards[*index].rows.iter().map(move |row| (*index, row)));
    for (index, (paid_with, rows)) in rows {
        let Some(owner) = owner(index, paid_with, &cards, listed, &failed) else {
            // The booking of a card that is known to have failed is covered by its warning.
            if *paid_with == cards[index].last4 || !failed.contains(*paid_with) {
                let ids = rows.iter().flatten().map(|t| t.external_id.as_str());
                let new = rows.is_none() || ids.clone().any(|id| !stored.contains_key(id));
                let owner = self::owner(index, paid_with, &cards, listed, &HashSet::new());
                let id = ids.clone().next().unwrap_or_default();
                if new && let Some(account) = owner.and_then(|owner| account_of(owner, id)) {
                    waiting.insert(account.clone());
                }
            }
            continue;
        };
        let Some(rows) = rows else {
            continue;
        };
        let id = &rows[0].external_id;
        let Some(account) = account_of(owner, id) else {
            continue;
        };
        // Charge and fee each count on their own: only a later list may name the fee. It then
        // joins its charge.
        let account = *accounts.entry(id).or_insert(account);
        for t in rows {
            if seen.insert(&t.external_id) {
                result.transactions.push(RemoteTransaction {
                    account_ref: account.clone(),
                    ..t.clone()
                });
            }
        }
    }
    // Cards of one billing account deliver the same rows: one warning names no card.
    let unclear = (0..cards.len()).any(|index| {
        cards[index].unclear.iter().any(|paid_with| {
            owner(index, paid_with, &cards, listed, &HashSet::new())
                .is_some_and(|owner| !switched_off.contains(&cards[owner].account.external_ref))
        })
    });
    if unclear {
        result.warnings.push(tr("Commerzbank Firmenkartenportal: Umsätze mit Buchungsdatum, aber unbekanntem Status wurden nicht übernommen. Bitte im Portal prüfen.").into());
    }
    for card in cards {
        let id = &card.account.external_ref;
        if waiting.contains(id) && !switched_off.contains(id) {
            result.warnings.push(trf(
                "Commerzbank Firmenkartenportal: Umsätze der Karte {0} wurden zurückgestellt, weil eine andere Karte nicht gelesen werden konnte.",
                &[&card.last4],
            ));
        }
        let gap = last_fetch
            .zip(card.days)
            .filter(|_| !switched_off.contains(id))
            .and_then(|(last, days)| Some((last, gap_end(last, today, days)?, days)));
        if let Some((last, from, days)) = gap {
            let [last, from] = [last, from].map(|d| d.strftime("%d.%m.%Y").to_string());
            result.warnings.push(trf(
                "Commerzbank Firmenkartenportal: Für die Karte {0} können Umsätze zwischen dem {1} und dem {2} fehlen. Der letzte Abruf liegt länger zurück als die {3} Tage, die das Portal geliefert hat.",
                &[&card.last4, &last, &from, &days],
            ));
        } else if card.shortened {
            result.warnings.push(trf(
                "Commerzbank Firmenkartenportal: Das Portal hat für die Karte {0} nur einen kürzeren Zeitraum geliefert. Ältere Umsätze können fehlen.",
                &[&card.last4],
            ));
        }
        let mut account = card.account;
        // Used limit as the (negative) card balance. An amount that was not read is
        // reported as unknown, never as 0 (#369).
        match card.spent {
            Some(cents) => {
                account.balance_cents = cents.checked_neg().ok_or_else(invalid)?;
                account.balance_date = balance_date.clone();
                result.balances_reported.push(account.external_ref.clone());
            }
            None => result.balances_unknown.push(account.external_ref.clone()),
        }
        // display metadata only: an unreadable limit never fails the bookings and the balance
        if let Some(cents) = card.limit {
            result
                .credit_limits
                .push((account.external_ref.clone(), cents));
        }
        result.accounts.push(account);
    }
    Ok(result)
}

/// An account the user deleted still holds its bookings: they must not come back in the account
/// of the replacement card. One deleted before this login was added again does not count, nor
/// one the user reopened: a new account takes its place (`retired-account:`).
fn stored_bookings(db: &rusqlite::Connection, connection_id: i64) -> CoreResult<Stored> {
    let mut stmt = db.prepare(
        "SELECT t.external_id, a.external_ref FROM transactions t
           JOIN accounts a ON a.id = t.account_id
           JOIN bank_connections c ON c.id = a.connection_id
          WHERE a.connection_id = ?1
            AND (a.deleted_ms IS NULL OR a.deleted_ms > IFNULL(c.created_ms, 0))
            AND a.external_ref NOT LIKE 'retired-account:%'
            AND t.external_id LIKE 'commerzbankcards:%'",
    )?;
    let mut stored = Stored::new();
    for row in stmt.query_map([connection_id], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (id, account): (String, String) = row?;
        stored.entry(id).or_default().insert(account);
    }
    Ok(stored)
}

/// The day this login was last fetched (`None`: this is the first fetch since it was added). A
/// stored booking proves a fetch on its booking date or later: one that came from another device
/// counts, too, although `last_sync_unix` stays with the device. Adding a deleted login again
/// keeps its old stamp, but none of its accounts is live then; a restored backup also renews
/// `created_ms` and keeps them.
fn last_fetch(db: &rusqlite::Connection, connection_id: i64) -> CoreResult<Option<Date>> {
    let (synced, booked): (Option<i64>, Option<String>) = db.query_row(
        "WITH live AS (SELECT id FROM accounts WHERE connection_id = ?1 AND deleted_ms IS NULL)
         SELECT CASE WHEN last_sync_unix >= IFNULL(created_ms, 0) / 1000
                       OR EXISTS (SELECT 1 FROM live) THEN last_sync_unix END,
                (SELECT MAX(booking_date) FROM transactions
                  WHERE account_id IN live AND external_id LIKE 'commerzbankcards:%')
           FROM bank_connections WHERE id = ?1",
        [connection_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let synced = synced.and_then(crate::dates::local_date_from_unix);
    Ok(synced.max(booked.and_then(|day| day.parse().ok())))
}

#[uniffi::export]
impl Vault {
    /// Imports the snapshot the page script collected from the signed-in portal.
    pub fn import_commerzbank_cards_snapshot(
        self: Arc<Self>,
        connection_id: i64,
        snapshot_json: String,
    ) -> CoreResult<SyncSummary> {
        // Never attribute a portal error to another bank's connection.
        if self.portal_connection(connection_id)?.0 != ConnectorKind::CommerzbankCards {
            return Err(invalid());
        }
        self.logged_import(connection_id, |run| {
            crate::banking_gate::check_connector("commerzbankcards")?;
            let _import = self
                .commerzbank_cards_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let (stored, switched_off, last_fetch) = {
                let db = self.db()?;
                (
                    stored_bookings(&db, connection_id)?,
                    super::account_selection::skipped_refs(&db, connection_id)?,
                    last_fetch(&db, connection_id)?,
                )
            };
            run.store(
                ConnectorKind::CommerzbankCards,
                snapshot(&snapshot_json, &stored, &switched_off, last_fetch)?,
            )
        })
    }
}

pub(crate) fn bank_descriptor(kind: ConnectorKind) -> super::BankDescriptor {
    super::BankDescriptor {
        kind,
        name: "Commerzbank Firmenkartenportal".into(),
        protocol: tr("Direkt-Login (Web-Session)").into(),
        bank_code: String::new(),
        sf_symbol: "creditcard".into(),
        login_label: tr("Zugangsbezeichnung").into(),
        secret_label: tr("(Anmeldung im Browser-Fenster)").into(),
        required_settings: vec![],
        note: tr("Commerzbank Business Card und Corporate Card: gebuchte Umsätze, Auslandseinsatzentgelte und verbrauchtes Limit aus dem Firmenkartenportal. Anmeldung im Browserfenster. Inoffizielle Portal-Schnittstelle; Änderungen und Einschränkungen durch Nutzungsbedingungen sind möglich. Vorgemerkte Umsätze und Abrechnungs-PDFs werden noch nicht übernommen.").into(),
    }
}

pub struct WebOnlyConnector;

#[async_trait::async_trait]
impl super::BankConnector for WebOnlyConnector {
    async fn begin(&mut self, _ctx: &super::ConnectContext) -> CoreResult<super::Phase> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte im Commerzbank-Firmenkartenportal im Browserfenster anmelden und die Umsätze abrufen.")
                .into(),
        })
    }
    async fn respond(
        &mut self,
        ctx: &super::ConnectContext,
        _response: super::ChallengeResponse,
    ) -> CoreResult<super::Phase> {
        self.begin(ctx).await
    }
    async fn fetch(&mut self, _ctx: &super::ConnectContext) -> CoreResult<FetchResult> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte im Commerzbank-Firmenkartenportal im Browserfenster abrufen.")
                .into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(json: &str) -> CoreResult<FetchResult> {
        snapshot(json, &Stored::new(), &[], None)
    }

    /// Synthetic data only: invented merchants, ids, card numbers and amounts.
    fn tx(id: &str, amount: f64, day: &str) -> Value {
        json!({"id": id, "status": "R", "description": "Kartenzahlung", "cardLast4": "0002",
            "merchant": "BEISPIEL  HOTEL", "location": "MUSTERSTADT", "nation": "DEU",
            "amount": amount, "currency": "EUR", "originalAmount": amount, "originalCurrency": "EUR",
            "fee": null, "feeCurrency": null,
            "transactionDate": format!("{day}T17:05:12"), "accountingDate": "2026-03-05"})
    }

    fn foreign(id: &str) -> Value {
        let mut t = tx(id, 28.11, "2026-03-03");
        t["merchant"] = json!("BEISPIEL SOFTWARE");
        t["location"] = json!("SPRINGFIELD");
        t["nation"] = json!("USA");
        t["originalAmount"] = json!(29.75);
        t["originalCurrency"] = json!("USD");
        t["fee"] = json!(0.42);
        t["feeCurrency"] = json!("EUR");
        t
    }

    fn fixture() -> Value {
        json!({"version": 1, "fetchedOn": "2026-11-22", "cards": [
            {"index": 0, "id": "9900000000000001", "last4": "0001", "status": "BLOCKED",
             "currency": "EUR", "spent": "123,45", "limit": "5.000,00"},
            {"index": 1, "id": "9900000000000002", "last4": "0002", "status": "ACTIVE",
             "currency": "EUR", "spent": "1.123,45", "limit": "5.000,00", "days": 90,
             "transactions": [tx("100000000001", 42.30, "2026-03-04"), foreign("100000000002"),
                tx("100000000003", -5.5, "2026-03-03")]}]})
    }

    fn vault(name: &str) -> (crate::test_support::TempDir, Arc<Vault>, i64) {
        let dir = crate::test_support::TempDir::new(name);
        let vault =
            Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let connection = vault
            .add_bank_connection(
                ConnectorKind::CommerzbankCards,
                "Test Firmenkarte".into(),
                "test".into(),
            )
            .unwrap();
        (dir, vault, connection)
    }

    #[test]
    fn maps_the_active_card_its_balance_and_bookings() {
        let r = read(&fixture().to_string()).unwrap();
        assert_eq!(r.accounts.len(), 1, "the blocked card is not imported");
        let a = &r.accounts[0];
        assert_eq!(a.kind, AccountKind::CreditCard);
        assert_eq!(a.external_ref, "commerzbankcards:9900000000000002");
        assert_eq!(a.account_number, "**** 0002");
        assert!(a.name.ends_with(" 0002"));
        assert_eq!(a.balance_cents, -112_345);
        assert_eq!(a.balance_date, "2026-11-22");
        assert_eq!(r.balances_reported, vec![a.external_ref.clone()]);
        assert!(r.balances_unknown.is_empty());
        assert_eq!(r.credit_limits, vec![(a.external_ref.clone(), 500_000)]);
        let amounts: Vec<i64> = r.transactions.iter().map(|t| t.amount_cents).collect();
        assert_eq!(amounts, vec![-4230, -2811, -42, 550]); // refund = credit
        let first = &r.transactions[0];
        assert_eq!(first.external_id, "commerzbankcards:100000000001");
        assert_eq!(first.booking_date, "2026-03-05");
        assert_eq!(first.value_date, "2026-03-04");
        assert_eq!(first.counterparty, "BEISPIEL HOTEL");
        assert_eq!(first.purpose, "MUSTERSTADT, DEU");
        assert_eq!(first.booking_text, "Kartenzahlung");
        assert!(
            r.transactions
                .iter()
                .all(|t| t.account_ref == a.external_ref)
        );
    }

    #[test]
    fn a_foreign_payment_names_the_original_amount_and_books_its_fee_separately() {
        let r = read(&fixture().to_string()).unwrap();
        let charge = &r.transactions[1];
        assert_eq!(charge.amount_cents, -2811);
        assert!(
            charge.purpose.starts_with("SPRINGFIELD, USA · "),
            "{}",
            charge.purpose
        );
        assert!(charge.purpose.contains("29,75") || charge.purpose.contains("29.75"));
        assert!(charge.purpose.contains("USD") || charge.purpose.contains('$'));
        let fee = &r.transactions[2];
        assert_eq!(fee.external_id, "commerzbankcards:100000000002:fee");
        assert_eq!(fee.amount_cents, -42);
        assert_eq!(fee.counterparty, "Commerzbank");
        assert!(fee.purpose.contains("BEISPIEL SOFTWARE"));
        assert_eq!(
            (fee.booking_date.as_str(), fee.value_date.as_str()),
            ("2026-03-05", "2026-03-03")
        );
        // no fee, a fee of zero: one booking
        let mut f = fixture();
        f["cards"][1]["transactions"][1]["fee"] = json!(0);
        assert_eq!(read(&f.to_string()).unwrap().transactions.len(), 3);
        f["cards"][1]["transactions"][1]["feeCurrency"] = json!(null);
        assert_eq!(read(&f.to_string()).unwrap().transactions.len(), 3);
    }

    #[test]
    fn rows_that_are_not_booked_yet_are_left_out() {
        let mut f = fixture();
        f["cards"][1]["transactions"][0]["status"] = json!("A");
        // such a row has no booking date yet
        f["cards"][1]["transactions"][0]["accountingDate"] = json!(null);
        let r = read(&f.to_string()).unwrap();
        assert_eq!(r.transactions.len(), 3);
        assert!(
            r.transactions
                .iter()
                .all(|t| !t.external_id.ends_with("0001"))
        );
        // booked on a later fetch: imported then
        f["cards"][1]["transactions"][0]["status"] = json!("R");
        f["cards"][1]["transactions"][0]["accountingDate"] = json!("2026-03-06");
        assert_eq!(read(&f.to_string()).unwrap().transactions.len(), 4);
    }

    #[test]
    fn a_row_with_a_booking_date_but_an_unknown_status_is_left_out_with_a_warning() {
        let stored = Stored::new();
        let mut f = fixture();
        assert!(read(&f.to_string()).unwrap().warnings.is_empty());
        f["cards"][1]["transactions"][0]["status"] = json!("X");
        let r = read(&f.to_string()).unwrap();
        assert_eq!(r.transactions.len(), 3);
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].contains("unbekanntem Status"));
        // two cards with the same list: still one warning
        f["cards"][0]["status"] = json!("ACTIVE");
        f["cards"][0]["transactions"] = f["cards"][1]["transactions"].clone();
        assert_eq!(read(&f.to_string()).unwrap().warnings.len(), 1);
        // the row belongs to an account that is switched off: nothing is missing
        let off = ["commerzbankcards:9900000000000002".to_string()];
        assert!(
            snapshot(&f.to_string(), &stored, &off, None)
                .unwrap()
                .warnings
                .is_empty()
        );
    }

    #[test]
    fn a_row_without_a_merchant_is_named_by_its_description() {
        let mut f = fixture();
        f["cards"][1]["transactions"][0]["merchant"] = json!(" ");
        f["cards"][1]["transactions"][0]["description"] = json!("Jahresentgelt");
        let r = read(&f.to_string()).unwrap();
        assert_eq!(r.transactions[0].counterparty, "Jahresentgelt");
        assert_eq!(r.transactions[0].booking_text, "Jahresentgelt");
        f["cards"][1]["transactions"][0]["description"] = json!("");
        assert!(read(&f.to_string()).is_err());
    }

    #[test]
    fn identical_payments_stay_separate_and_a_repeated_row_is_imported_once() {
        let mut f = fixture();
        let rows = f["cards"][1]["transactions"].as_array_mut().unwrap();
        // the same purchase three times on one day: three ids, three bookings
        rows.clear();
        for id in ["100000000011", "100000000012", "100000000013"] {
            rows.push(tx(id, 28.11, "2026-03-04"));
        }
        // a page boundary may deliver a booking twice
        rows.push(tx("100000000013", 28.11, "2026-03-04"));
        assert_eq!(read(&f.to_string()).unwrap().transactions.len(), 3);
    }

    #[test]
    fn cards_of_one_billing_account_share_the_list_without_duplicates() {
        // two active cards, both lists hold both cards' bookings
        let mut f = fixture();
        f["cards"][0]["status"] = json!("ACTIVE");
        let mut rows = f["cards"][1]["transactions"].clone();
        rows[2]["cardLast4"] = json!("0001");
        // paid with a card that is not part of this login's list
        rows[1]["cardLast4"] = json!("0009");
        f["cards"][0]["transactions"] = rows.clone();
        f["cards"][1]["transactions"] = rows;
        let r = read(&f.to_string()).unwrap();
        assert_eq!(r.accounts.len(), 2);
        assert_eq!(r.transactions.len(), 4);
        let of = |id: &str| {
            r.transactions
                .iter()
                .find(|t| t.external_id == format!("commerzbankcards:{id}"))
                .unwrap()
                .account_ref
                .clone()
        };
        assert_eq!(of("100000000001"), "commerzbankcards:9900000000000002");
        assert_eq!(of("100000000003"), "commerzbankcards:9900000000000001");
        // unknown card: stays with the card whose list delivered it first
        assert_eq!(of("100000000002"), "commerzbankcards:9900000000000001");
        assert_eq!(of("100000000002:fee"), "commerzbankcards:9900000000000001");
        // ... unless that card's account is switched off
        let off = ["commerzbankcards:9900000000000001".to_owned()];
        let r = snapshot(&f.to_string(), &Stored::new(), &off, None).unwrap();
        let unknown = r
            .transactions
            .iter()
            .find(|t| t.external_id == "commerzbankcards:100000000002");
        assert_eq!(
            unknown.unwrap().account_ref,
            "commerzbankcards:9900000000000002"
        );
    }

    #[test]
    fn a_blocked_card_that_is_not_needed_neither_warns_nor_holds_back_bookings() {
        let mut f = fixture();
        f["cards"][0]["id"] = json!(null);
        f["cards"][1]["transactions"][0]["cardLast4"] = json!("0001");
        let r = read(&f.to_string()).unwrap();
        assert!(r.warnings.is_empty());
        assert_eq!(r.transactions.len(), 4);
    }

    #[test]
    fn a_failed_card_without_digits_gives_its_bookings_to_no_other_card() {
        let mut f = fixture();
        f["cards"][1]["transactions"][0]["cardLast4"] = json!("0009");
        f["cards"][1]["transactions"][2]["cardLast4"] = json!("0001"); // listed: the predecessor
        assert_eq!(read(&f.to_string()).unwrap().transactions.len(), 4);
        // it may end like any other card, also like the one that can be read
        f["cards"]
            .as_array_mut()
            .unwrap()
            .push(json!({"index": 2, "last4": null, "failed": true}));
        let r = read(&f.to_string()).unwrap();
        assert!(r.transactions.is_empty());
        assert_eq!((r.accounts.len(), r.warnings.len()), (1, 2));
        assert!(r.warnings[1].contains("0002"), "the readable card is named");
        // nothing waits: no booking, all of them stored already, or an account not in use
        let stored = |ids: &[&str], account: &str| -> Stored {
            let account = HashSet::from([format!("commerzbankcards:{account}")]);
            ids.iter()
                .map(|id| (format!("commerzbankcards:{id}"), account.clone()))
                .collect()
        };
        let warnings = |f: &Value, stored: &Stored, off: &[String]| {
            let r = snapshot(&f.to_string(), stored, off, None).unwrap();
            assert!(r.transactions.is_empty());
            r.warnings.len()
        };
        let own = "9900000000000002";
        let charges = ["100000000001", "100000000002", "100000000003"];
        let all = [&charges[..], &["100000000002:fee"]].concat();
        assert_eq!(warnings(&f, &stored(&all, own), &[]), 1);
        let off = [format!("commerzbankcards:{own}")];
        assert_eq!(warnings(&f, &Stored::new(), &off), 1);
        // a fee that came later waits, too, unless its charge is in an account not fetched
        assert_eq!(warnings(&f, &stored(&charges, own), &[]), 2);
        assert_eq!(warnings(&f, &stored(&charges, "9900000000000009"), &[]), 1);
        f["cards"][1]["transactions"] = json!([]);
        assert_eq!(read(&f.to_string()).unwrap().warnings.len(), 1);
    }

    #[test]
    fn a_shortened_history_is_imported_with_a_warning() {
        let mut f = fixture();
        assert!(read(&f.to_string()).unwrap().warnings.is_empty());
        f["cards"][1]["shortened"] = json!(true);
        let r = read(&f.to_string()).unwrap();
        assert_eq!(r.transactions.len(), 4);
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].contains("0002"));
    }

    #[test]
    fn a_last_fetch_before_the_covered_days_is_reported_as_a_gap() {
        let mut f = fixture(); // fetched on 2026-11-22: 90 days go back to 2026-08-24
        let warnings = |f: &Value, last: Option<&str>, off: &[String]| {
            let last = last.map(|day| day.parse().unwrap());
            snapshot(&f.to_string(), &Stored::new(), off, last)
                .unwrap()
                .warnings
        };
        assert!(warnings(&f, None, &[]).is_empty(), "the first fetch");
        for covered in ["2026-08-24", "2026-11-22", "2026-12-01"] {
            assert!(warnings(&f, Some(covered), &[]).is_empty(), "{covered}");
        }
        let gap = warnings(&f, Some("2026-08-23"), &[]);
        assert_eq!(gap.len(), 1);
        for part in ["0002", "23.08.2026", "24.08.2026", "90"] {
            assert!(gap[0].contains(part), "{part}: {}", gap[0]);
        }
        // nothing is stored for an account that is switched off
        let off = ["commerzbankcards:9900000000000002".to_string()];
        assert!(warnings(&f, Some("2026-08-23"), &off).is_empty());
        // only the shorter range was answered: the gap says more than the general warning
        f["cards"][1]["shortened"] = json!(true);
        f["cards"][1]["days"] = json!(30);
        let gap = warnings(&f, Some("2026-08-24"), &[]);
        assert_eq!(gap.len(), 1);
        assert!(gap[0].contains("23.10.2026"), "{}", gap[0]);
        let shortened = warnings(&f, Some("2026-10-23"), &[]);
        assert_eq!(shortened.len(), 1);
        assert!(!shortened[0].contains("23.10.2026"));
        // a snapshot that does not name a usable period reports no gap
        f["cards"][1]["shortened"] = json!(false);
        for days in [json!(null), json!(i64::MAX)] {
            f["cards"][1]["days"] = days;
            assert!(warnings(&f, Some("2020-01-01"), &[]).is_empty());
        }
    }

    /// Imports a snapshot fetched today and returns the number of warnings.
    fn import_today(vault: &Arc<Vault>, connection: i64) -> usize {
        let mut f = fixture();
        f["fetchedOn"] = json!(crate::dates::local_date(jiff::Timestamp::now()).to_string());
        vault
            .clone()
            .import_commerzbank_cards_snapshot(connection, f.to_string())
            .unwrap()
            .warnings
            .len()
    }

    /// The login was last fetched 120 days ago, with bookings older than that.
    fn fetched_long_ago(vault: &Vault) {
        vault
            .db()
            .unwrap()
            .execute_batch(
                "UPDATE transactions SET booking_date = date('now', '-130 days');
                 UPDATE bank_connections SET created_ms = 0,
                        last_sync_unix = strftime('%s', 'now', '-120 days');",
            )
            .unwrap();
    }

    #[test]
    fn a_gap_since_the_last_fetch_is_named_once_in_the_sync_log() {
        let (_dir, vault, connection) = vault("commerzbankcards-gap");
        assert_eq!(import_today(&vault, connection), 0, "the first fetch");
        assert_eq!(import_today(&vault, connection), 0);
        fetched_long_ago(&vault);
        assert_eq!(import_today(&vault, connection), 1);
        let log = vault.list_sync_log(Default::default()).unwrap();
        assert!(log[0].message.contains("0002"), "{}", log[0].message);
        assert_eq!(import_today(&vault, connection), 0, "no gap any more");
    }

    #[test]
    fn a_login_added_again_starts_without_a_gap() {
        let (_dir, vault, connection) = vault("commerzbankcards-gap-readded");
        import_today(&vault, connection);
        fetched_long_ago(&vault);
        vault.delete_bank_connection(connection).unwrap();
        let again = vault
            .add_bank_connection(
                ConnectorKind::CommerzbankCards,
                "Test Firmenkarte".into(),
                "test".into(),
            )
            .unwrap();
        assert_eq!(again, connection, "the old login is revived");
        assert_eq!(import_today(&vault, connection), 0);
    }

    #[test]
    fn a_restored_backup_keeps_the_gap() {
        let (dir, vault, connection) = vault("commerzbankcards-gap-backup");
        import_today(&vault, connection);
        fetched_long_ago(&vault);
        let backup: String = dir.join("backup.girocrab").to_string_lossy().into();
        let password = "synthetic-password";
        vault.write_backup(backup.clone(), password.into()).unwrap();
        vault.restore_backup(backup, password.into()).unwrap();
        assert_eq!(import_today(&vault, connection), 1);
    }

    #[test]
    fn bookings_of_another_device_count_as_its_fetch() {
        let (_dir, vault, connection) = vault("commerzbankcards-gap-device");
        import_today(&vault, connection);
        for (synced, booked, warnings) in [
            // fetched here long ago, by the other device since
            ("strftime('%s', 'now', '-120 days')", "-20 days", 0),
            // never fetched here
            ("NULL", "-20 days", 0),
            ("NULL", "-120 days", 1),
        ] {
            vault
                .db()
                .unwrap()
                .execute_batch(&format!(
                    "UPDATE transactions SET booking_date = date('now', '{booked}');
                     UPDATE bank_connections SET last_sync_unix = {synced};"
                ))
                .unwrap();
            let found = import_today(&vault, connection);
            assert_eq!(found, warnings, "{synced} {booked}");
        }
    }

    #[test]
    fn a_blocked_card_is_imported_only_when_no_card_is_active() {
        // the predecessor's bookings stay with the active replacement card
        let mut f = fixture();
        f["cards"][1]["transactions"][0]["cardLast4"] = json!("0001");
        let r = read(&f.to_string()).unwrap();
        assert_eq!(r.accounts.len(), 1);
        assert_eq!(
            r.transactions[0].account_ref,
            "commerzbankcards:9900000000000002"
        );
        // a blocked card with bookings next to an active one: the page script never sends that
        let mut f = fixture();
        f["cards"][0]["transactions"] = json!([]);
        assert!(read(&f.to_string()).is_err());
        // only a blocked card: it is the account
        let mut f = fixture();
        f["cards"].as_array_mut().unwrap().remove(1);
        f["cards"][0]["transactions"] = json!([tx("100000000021", 10.0, "2026-03-04")]);
        let r = read(&f.to_string()).unwrap();
        assert_eq!(
            r.accounts[0].external_ref,
            "commerzbankcards:9900000000000001"
        );
        assert_eq!(r.transactions.len(), 1);
        // no card was fetched at all
        let mut f = fixture();
        f["cards"].as_array_mut().unwrap().remove(1);
        assert!(read(&f.to_string()).is_err());
    }

    #[test]
    fn an_unread_amount_is_unknown_not_zero_and_a_limit_is_optional() {
        for bad in [json!(null), json!("viel"), json!(12.5)] {
            let mut f = fixture();
            f["cards"][1]["spent"] = bad.clone();
            f["cards"][1]["limit"] = bad.clone();
            let r = read(&f.to_string()).unwrap_or_else(|_| panic!("{bad}"));
            assert_eq!(
                r.balances_unknown,
                vec!["commerzbankcards:9900000000000002".to_owned()],
                "{bad}"
            );
            assert!(r.balances_reported.is_empty(), "{bad}");
            assert!(r.credit_limits.is_empty(), "{bad}");
            assert_eq!(r.transactions.len(), 4, "{bad}");
        }
        let mut f = fixture();
        f["cards"][1]["spent"] = json!("0,00");
        let r = read(&f.to_string()).unwrap();
        assert_eq!(r.balances_reported.len(), 1);
        assert_eq!(r.accounts[0].balance_cents, 0);
    }

    #[test]
    fn a_broken_card_or_booking_rejects_the_fetch_of_an_only_card() {
        let broken: [(&str, fn(&mut Value)); 13] = [
            ("date", |f| {
                f["cards"][1]["transactions"][1]["accountingDate"] = json!("kein Datum")
            }),
            ("value date", |f| {
                f["cards"][1]["transactions"][1]["transactionDate"] = json!("04.03.2026")
            }),
            ("currency", |f| {
                f["cards"][1]["transactions"][0]["currency"] = json!("USD")
            }),
            ("fee currency", |f| {
                f["cards"][1]["transactions"][1]["feeCurrency"] = json!("USD")
            }),
            ("amount", |f| {
                f["cards"][1]["transactions"][0]["amount"] = json!("viel")
            }),
            ("id", |f| f["cards"][1]["transactions"][0]["id"] = json!("")),
            ("merchant", |f| {
                f["cards"][1]["transactions"][0]["merchant"] = json!(" ");
                f["cards"][1]["transactions"][0]["description"] = json!(null);
            }),
            ("status", |f| {
                f["cards"][1]["transactions"][0]["status"] = json!(null)
            }),
            ("card id", |f| f["cards"][1]["id"] = json!("99 00")),
            ("last4", |f| f["cards"][1]["last4"] = json!("12345")),
            ("version", |f| f["version"] = json!(2)),
            ("fetch date", |f| f["fetchedOn"] = json!("heute")),
            ("too long a date", |f| f["fetchedOn"] = json!("2026-11-221")),
        ];
        for (what, change) in broken {
            let mut f = fixture();
            change(&mut f);
            assert!(read(&f.to_string()).is_err(), "{what}");
        }
        let mut f = fixture();
        f["cards"][0]["id"] = f["cards"][1]["id"].clone();
        f["cards"][0]["status"] = json!("ACTIVE");
        f["cards"][0]["transactions"] = json!([]);
        assert!(read(&f.to_string()).is_err(), "two cards, one id");
        assert!(read("kein json").is_err());
    }

    /// Two active cards with lists of their own.
    fn two_cards() -> Value {
        let mut f = fixture();
        f["cards"][0]["status"] = json!("ACTIVE");
        let mut own = tx("100000000031", 7.0, "2026-03-04");
        own["cardLast4"] = json!("0001");
        f["cards"][0]["transactions"] = json!([own]);
        f
    }

    #[test]
    fn a_failed_card_is_left_out_and_the_others_are_imported() {
        let failures: [(&str, fn(&mut Value)); 5] = [
            ("booking", |f| {
                f["cards"][0]["transactions"][0]["accountingDate"] = json!("kein Datum")
            }),
            ("card", |f| f["cards"][0]["currency"] = json!("")),
            ("reported by the page script", |f| {
                f["cards"][0]["failed"] = json!(true);
                f["cards"][0]["transactions"] = json!(null);
            }),
            ("active card without a list", |f| {
                f["cards"][0]["transactions"] = json!(null)
            }),
            ("card without details", |f| {
                f["cards"][0] = json!({"index": 0, "last4": "0001", "failed": true})
            }),
        ];
        for (what, change) in failures {
            let mut f = two_cards();
            // the healthy card's list also holds a booking of the failed one
            let mut shared = tx("100000000032", 8.0, "2026-03-04");
            shared["cardLast4"] = json!("0001");
            f["cards"][1]["transactions"]
                .as_array_mut()
                .unwrap()
                .push(shared);
            assert_eq!(read(&f.to_string()).unwrap().transactions.len(), 6);
            change(&mut f);
            let r = read(&f.to_string()).unwrap_or_else(|_| panic!("{what}"));
            assert_eq!(r.accounts.len(), 1, "{what}");
            assert_eq!(
                r.accounts[0].external_ref,
                "commerzbankcards:9900000000000002"
            );
            assert_eq!(r.transactions.len(), 4, "{what}");
            assert_eq!(r.warnings.len(), 1, "{what}");
            assert!(r.warnings[0].contains("0001"), "{what}");
        }
        let mut f = two_cards();
        for i in 0..2 {
            f["cards"][i]["transactions"][0]["amount"] = json!("viel");
        }
        assert!(read(&f.to_string()).is_err(), "no card left");
    }

    #[test]
    fn cards_with_the_same_last_digits_keep_their_own_bookings() {
        let mut f = two_cards();
        f["cards"][0]["last4"] = json!("0002");
        f["cards"][0]["transactions"][0]["cardLast4"] = json!("0002");
        let r = read(&f.to_string()).unwrap();
        let of = |id: &str| {
            let id = format!("commerzbankcards:{id}");
            &r.transactions
                .iter()
                .find(|t| t.external_id == id)
                .unwrap()
                .account_ref
        };
        assert_eq!(of("100000000031"), "commerzbankcards:9900000000000001");
        assert_eq!(of("100000000001"), "commerzbankcards:9900000000000002");
        // one of them cannot be read: whose booking it is stays open, nothing is assigned
        let failures: [fn(&mut Value); 2] = [
            |c| c["failed"] = json!(true),
            |c| c["transactions"][0]["accountingDate"] = json!("kein Datum"),
        ];
        for fail in failures {
            let mut f = f.clone();
            fail(&mut f["cards"][0]);
            let r = read(&f.to_string()).unwrap();
            assert!(r.transactions.is_empty());
            assert_eq!((r.accounts.len(), r.warnings.len()), (1, 2));
        }
    }

    /// Three active cards that share one list, in every combination of failures: each readable
    /// card gets exactly its own bookings, a failed one costs no other card anything.
    #[test]
    fn a_failure_stays_with_its_card_in_every_combination() {
        // none, reported by the page script, a broken booking in every list, both
        for case in 0..4_usize.pow(3) {
            let state = |i: usize| case / 4_usize.pow(i as u32) % 4;
            let digits = |i: usize| format!("000{}", i + 1);
            let mut list = Vec::new();
            for i in 0..3 {
                for n in 0..2 {
                    let mut t = tx(&format!("10000000010{i}{n}"), 5.0, "2026-03-04");
                    t["cardLast4"] = json!(digits(i));
                    if n == 1 && state(i) >= 2 {
                        t["accountingDate"] = json!(null);
                    }
                    list.push(t);
                }
            }
            let cards: Vec<Value> = (0..3)
                .map(|i| {
                    if state(i) % 2 == 1 {
                        return json!({"index": i, "last4": digits(i), "failed": true});
                    }
                    json!({"index": i, "id": format!("990000000000000{i}"), "last4": digits(i),
                        "status": "ACTIVE", "currency": "EUR", "transactions": list})
                })
                .collect();
            let f = json!({"version": 1, "fetchedOn": "2026-11-22", "cards": cards});
            let healthy: Vec<usize> = (0..3).filter(|i| state(*i) == 0).collect();
            let Ok(r) = read(&f.to_string()) else {
                assert!(healthy.is_empty(), "case {case}");
                continue;
            };
            assert_eq!(r.accounts.len(), healthy.len(), "case {case}");
            assert_eq!(r.warnings.len(), 3 - healthy.len(), "case {case}");
            assert_eq!(r.transactions.len(), 2 * healthy.len(), "case {case}");
            for t in &r.transactions {
                let i = t.external_id.chars().rev().nth(1).unwrap();
                assert!(t.account_ref.ends_with(i), "case {case}");
            }
        }
    }

    #[test]
    fn a_blocked_card_with_the_digits_of_another_card_gives_it_no_bookings() {
        // three cards: a blocked one ends like the first active one; the second active card's
        // list holds a booking paid with these digits
        let mut f = two_cards();
        f["cards"].as_array_mut().unwrap().push(
            json!({"index": 2, "id": "9900000000000003", "last4": "0001", "status": "BLOCKED",
                "currency": "EUR"}),
        );
        f["cards"][1]["transactions"][0]["cardLast4"] = json!("0001");
        let r = read(&f.to_string()).unwrap();
        let t = r
            .transactions
            .iter()
            .find(|t| t.external_id == "commerzbankcards:100000000001")
            .unwrap();
        assert_eq!(t.account_ref, "commerzbankcards:9900000000000002");
    }

    #[test]
    fn a_fee_that_only_a_later_list_names_joins_its_charge() {
        let mut f = fixture();
        f["cards"][0]["status"] = json!("ACTIVE");
        f["cards"][0]["transactions"] = f["cards"][1]["transactions"].clone();
        f["cards"][0]["transactions"][1]["fee"] = json!(null);
        let r = read(&f.to_string()).unwrap();
        assert_eq!(r.transactions.len(), 4);
        assert!(
            r.transactions
                .iter()
                .all(|t| t.account_ref == "commerzbankcards:9900000000000002")
        );
    }

    #[test]
    fn an_account_of_another_bank_with_the_same_digits_is_not_taken_over() {
        for (bank, accounts) in [("Andere Bank", 2), ("Commerzbank Firmenkartenportal", 1)] {
            let (_dir, vault, connection) = vault("commerzbankcards-unlinked");
            {
                let db = vault.db().unwrap();
                let group = Vault::ensure_group(&db, "Karten", "creditcard", 1).unwrap();
                db.execute(
                    "INSERT INTO accounts(group_id, external_ref, name, bank_name, account_number, currency, kind)
                     VALUES (?1, 'fremd', 'Karte', ?2, '**** 0002', 'EUR', 'credit_card')",
                    rusqlite::params![group, bank],
                )
                .unwrap();
            }
            vault
                .clone()
                .import_commerzbank_cards_snapshot(connection, fixture().to_string())
                .unwrap();
            assert_eq!(vault.list_accounts().unwrap().len(), accounts, "{bank}");
        }
    }

    #[test]
    fn a_reopened_account_takes_older_bookings_again() {
        let (_dir, vault, connection) = vault("commerzbankcards-retired");
        let import = |f: &Value| {
            vault
                .clone()
                .import_commerzbank_cards_snapshot(connection, f.to_string())
                .unwrap()
                .transactions_imported
        };
        assert_eq!(import(&fixture()), 4);
        // what reopening a deleted account leaves behind (`sync_merge`)
        vault
            .db()
            .unwrap()
            .execute(
                "UPDATE accounts SET deleted_ms = 9999999999999,
                    external_ref = 'retired-account:9999999999999:' || external_ref",
                [],
            )
            .unwrap();
        assert_eq!(import(&fixture()), 4);
    }

    #[test]
    fn a_replacement_card_does_not_import_the_history_of_its_predecessor_again() {
        let (_dir, vault, connection) = vault("commerzbankcards-replacement");
        let import = |f: &Value| {
            vault
                .clone()
                .import_commerzbank_cards_snapshot(connection, f.to_string())
                .unwrap()
                .transactions_imported
        };
        // the predecessor alone, then its replacement with the same list and a new booking
        let mut before = fixture();
        before["cards"].as_array_mut().unwrap().remove(0);
        assert_eq!(import(&before), 4);
        let mut after = before.clone();
        let mut replacement = after["cards"][0].clone();
        after["cards"][0]["status"] = json!("BLOCKED");
        after["cards"][0]["transactions"] = json!(null);
        replacement["id"] = json!("9900000000000003");
        replacement["last4"] = json!("0003");
        let mut new = tx("100000000041", 9.0, "2026-04-04");
        new["cardLast4"] = json!("0003");
        replacement["transactions"]
            .as_array_mut()
            .unwrap()
            .push(new);
        after["cards"].as_array_mut().unwrap().push(replacement);
        assert_eq!(import(&after), 1);
        assert_eq!(import(&after), 0);
        let accounts = vault.list_accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        // deleting the predecessor's account does not bring its bookings back in the new one
        let old = accounts
            .iter()
            .find(|a| a.account_number.ends_with("0002"))
            .unwrap();
        vault.set_account_archived(old.id, true).unwrap();
        vault.delete_account(old.id).unwrap();
        assert_eq!(import(&after), 0);
        assert_eq!(vault.list_accounts().unwrap().len(), 1);
    }

    #[test]
    fn a_card_of_another_login_waits_for_the_account_selection() {
        let (_dir, vault, first) = vault("commerzbankcards-two-logins");
        let second = vault
            .add_bank_connection(
                ConnectorKind::CommerzbankCards,
                "Zweiter Zugang".into(),
                "test-2".into(),
            )
            .unwrap();
        for connection in [first, second] {
            vault
                .clone()
                .import_commerzbank_cards_snapshot(connection, fixture().to_string())
                .unwrap();
        }
        assert_eq!(vault.list_accounts().unwrap().len(), 1);
        assert_eq!(
            vault.pending_account_selection_connections().unwrap(),
            vec![second]
        );
    }

    #[test]
    fn a_fee_that_arrives_later_is_added_to_its_charge() {
        let (_dir, vault, connection) = vault("commerzbankcards-late-fee");
        let mut early = fixture();
        early["cards"][1]["transactions"][1]["fee"] = json!(null);
        for (f, imported) in [(early, 3), (fixture(), 1), (fixture(), 0)] {
            let summary = vault
                .clone()
                .import_commerzbank_cards_snapshot(connection, f.to_string())
                .unwrap();
            assert_eq!(summary.transactions_imported, imported);
        }
    }

    #[test]
    fn an_unread_balance_shows_the_open_amount_until_it_is_read() {
        let (_dir, vault, connection) = vault("commerzbankcards-unread");
        for (spent, balance) in [
            (json!(null), -6533),
            (json!("0,00"), 0),
            (json!("10,00"), -1000),
            (json!(null), -1000),
        ] {
            let mut f = fixture();
            f["cards"][1]["spent"] = spent.clone();
            vault
                .clone()
                .import_commerzbank_cards_snapshot(connection, f.to_string())
                .unwrap();
            let account = vault.list_accounts().unwrap().remove(0);
            assert_eq!(account.balance_cents, balance, "{spent}");
        }
    }

    #[test]
    fn repeated_import_creates_no_duplicates_and_rejects_other_connections() {
        let (_dir, vault, connection) = vault("commerzbankcards");
        let first = vault
            .clone()
            .import_commerzbank_cards_snapshot(connection, fixture().to_string())
            .unwrap();
        assert_eq!(first.transactions_imported, 4);
        let second = vault
            .clone()
            .import_commerzbank_cards_snapshot(connection, fixture().to_string())
            .unwrap();
        assert_eq!(second.transactions_imported, 0);
        assert_eq!(vault.list_accounts().unwrap().len(), 1);
        // a new booking arrives on a later fetch
        let mut later = fixture();
        later["cards"][1]["transactions"]
            .as_array_mut()
            .unwrap()
            .push(tx("100000000004", 12.0, "2026-03-06"));
        let third = vault
            .clone()
            .import_commerzbank_cards_snapshot(connection, later.to_string())
            .unwrap();
        assert_eq!(third.transactions_imported, 1);
        assert!(
            vault
                .clone()
                .import_commerzbank_cards_snapshot(connection, "bad-private-snapshot".into())
                .is_err()
        );
        let log = vault.list_sync_log(Default::default()).unwrap();
        assert_eq!(log.len(), 4);
        assert!(!log[0].message.is_empty());
        assert!(!log[0].message.contains("bad-private-snapshot"));
        let other = vault
            .add_bank_connection(ConnectorKind::PayPal, "Other".into(), "test".into())
            .unwrap();
        assert!(
            vault
                .clone()
                .import_commerzbank_cards_snapshot(other, fixture().to_string())
                .is_err()
        );
        assert_eq!(
            vault.list_sync_log(Default::default()).unwrap().len(),
            log.len()
        );
    }

    #[test]
    fn a_read_amount_of_zero_stays_zero_and_the_limit_is_stored() {
        let (_dir, vault, connection) = vault("commerzbankcards-zero");
        let mut zero = fixture();
        zero["cards"][1]["spent"] = json!("0,00");
        vault
            .clone()
            .import_commerzbank_cards_snapshot(connection, zero.to_string())
            .unwrap();
        let account = vault.list_accounts().unwrap().remove(0);
        assert_eq!(account.balance_cents, 0, "bookings must not be summed up");
        assert_eq!(account.credit_limit_cents, Some(500_000));
    }
}
