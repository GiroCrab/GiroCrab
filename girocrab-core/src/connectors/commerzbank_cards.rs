//! Commerzbank Business Card / Corporate Card: booked card bookings from the
//! "Firmenkartenportal" (firmenkartenportal.commerzbank.com, operated by Nexi).
//! The sign-in (user name, password, reCAPTCHA, second factor) and every request stay
//! inside the embedded browser; only the whitelisted card and booking fields cross the
//! bridge. No cookie, token or password enters this module. The portal's interface is
//! undocumented and may change. Design: `docs/commerzbank-firmenkarten-connector.md`.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

use super::{FetchResult, RemoteAccount, RemoteTransaction, SyncSummary};
use crate::{
    error::{CoreError, CoreResult},
    i18n::{tr, trf},
    models::{AccountKind, ConnectorKind},
    vault::Vault,
};

/// Bookings the portal reports as settled. Everything else (authorisations that are not
/// booked yet) is left out: such a row can still change or disappear.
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
    let s = text(v, key)?.get(..10).ok_or_else(invalid)?;
    jiff::civil::Date::strptime("%Y-%m-%d", s).map_err(|_| invalid())?;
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

/// One card of the snapshot that the page script fetched bookings for.
struct Card<'a> {
    account: RemoteAccount,
    last4: String,
    rows: &'a [Value],
    spent: Option<i64>,
    limit: Option<i64>,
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
    Ok(Some(Card {
        account: RemoteAccount {
            external_ref: format!("commerzbankcards:{id}"),
            name: format!("{} {last4}", tr("Commerzbank Firmenkarte")),
            owner: String::new(),
            iban: String::new(),
            account_number: format!("**** {last4}"),
            currency,
            kind: AccountKind::CreditCard,
            balance_cents: 0,
            balance_date: String::new(),
        },
        last4,
        rows: rows.as_slice(),
        spent: display_cents(&c["spent"]),
        limit: display_cents(&c["limit"]).filter(|cents| *cents >= 0),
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
        if currency(t, "feeCurrency")? != cur {
            return Err(invalid());
        }
        let cents = outflow_cents(fee)?;
        if cents != 0 {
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

/// The booked rows of one card's list, each with the fetched card (index) it belongs to: the
/// one it was paid with, else (paid with a card that is not fetched, such as the blocked
/// predecessor) the card whose list this is. The last digits need not be unique, so a match
/// with the list's own card comes first and several other matches count as none.
fn booked(
    index: usize,
    cards: &[Card],
    failed: &HashSet<String>,
) -> CoreResult<Vec<(usize, Vec<RemoteTransaction>)>> {
    let mut out = Vec::new();
    for t in cards[index].rows {
        // A row that is not booked yet is left out unread: the portal fills in its
        // booking date and final amount only later.
        if text(t, "status")? != BOOKED {
            continue;
        }
        let paid_with = optional(t, "cardLast4");
        let owner = if paid_with.is_empty() || paid_with == cards[index].last4 {
            index
        } else if failed.contains(paid_with) {
            continue; // imported once that card can be read again, never into another account
        } else {
            let mut same = (0..cards.len()).filter(|i| cards[*i].last4 == paid_with);
            match (same.next(), same.next()) {
                (Some(only), None) => only,
                _ => index,
            }
        };
        out.push((owner, bookings(t, &cards[owner].account)?));
    }
    Ok(out)
}

fn skipped(card: &str) -> String {
    trf(
        "Commerzbank Firmenkartenportal: Die Umsätze der Karte {0} konnten nicht gelesen werden, sie wurde übersprungen.",
        &[&card],
    )
}

fn snapshot(json: &str, stored: &Stored) -> CoreResult<FetchResult> {
    let root: Value = serde_json::from_str(json).map_err(|_| invalid())?;
    if root["version"].as_i64() != Some(1) {
        return Err(invalid());
    }
    let balance_date = date(&root, "fetchedOn")?;
    let listed = root["cards"].as_array().ok_or_else(invalid)?;
    let active = |c: &Value| optional(c, "status") == ACTIVE;
    let mut result = FetchResult::default();
    // A card that could not be read is left out as a whole and named in a warning; the
    // others are imported.
    let mut failed = HashSet::new();
    let mut cards = Vec::new();
    for c in listed {
        let read = if c["failed"].as_bool() == Some(true) {
            Err(invalid())
        } else {
            card(c)
        };
        match read {
            Ok(Some(card)) => {
                if !active(c) && listed.iter().any(active) {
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
    let lists: Vec<_> = (0..cards.len())
        .map(|index| booked(index, &cards, &failed).ok())
        .collect();
    if lists.iter().all(Option::is_none) {
        return Err(invalid());
    }
    // Cards of one billing account deliver the same list (a replacement card next to its
    // blocked predecessor, several holders of one company): each booking is imported once.
    let mut seen = HashSet::new();
    for (owner, mut rows) in lists.iter().flatten().flatten().cloned() {
        if lists[owner].is_none() {
            continue; // its card failed
        }
        // A booking keeps the account it was stored in: the list of a replacement card also
        // holds what was imported into the account of its predecessor.
        if let Some(holders) = stored.get(&rows[0].external_id)
            && !holders.contains(&rows[0].account_ref)
        {
            let Some(holder) = (0..cards.len())
                .filter(|i| lists[*i].is_some())
                .map(|i| &cards[i].account.external_ref)
                .find(|r| holders.contains(*r))
            else {
                continue; // stored in an account that is not part of this fetch
            };
            for t in &mut rows {
                t.account_ref.clone_from(holder);
            }
        }
        if seen.insert(rows[0].external_id.clone()) {
            result.transactions.extend(rows);
        }
    }
    for (card, list) in cards.into_iter().zip(lists) {
        if list.is_none() {
            result.warnings.push(skipped(&card.last4));
            continue;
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

fn stored_bookings(db: &rusqlite::Connection, connection_id: i64) -> CoreResult<Stored> {
    let mut stmt = db.prepare(
        "SELECT t.external_id, a.external_ref FROM transactions t
           JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND a.deleted_ms IS NULL
            AND t.external_id LIKE 'commerzbankcards:%'",
    )?;
    let mut stored = Stored::new();
    for row in stmt.query_map([connection_id], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (id, account): (String, String) = row?;
        stored.entry(id).or_default().insert(account);
    }
    Ok(stored)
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
            let stored = stored_bookings(&*self.db()?, connection_id)?;
            run.store(
                ConnectorKind::CommerzbankCards,
                snapshot(&snapshot_json, &stored)?,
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
        snapshot(json, &Stored::new())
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
             "currency": "EUR", "spent": "1.123,45", "limit": "5.000,00",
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
        let broken: [(&str, fn(&mut Value)); 12] = [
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
        let failures: [(&str, fn(&mut Value)); 4] = [
            ("booking", |f| {
                f["cards"][0]["transactions"][0]["accountingDate"] = json!("kein Datum")
            }),
            ("card", |f| f["cards"][0]["currency"] = json!("")),
            ("reported by the page script", |f| {
                f["cards"][0]["failed"] = json!(true);
                f["cards"][0]["transactions"] = json!(null);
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
        assert_eq!(vault.list_accounts().unwrap().len(), 2);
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
