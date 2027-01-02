//! Keyless import for card issuers without a usable public API
//! (American Express, Amazon Visa / Open Bank):
//!
//! * **Web portal sync** – the app logs in inside an embedded WKWebView,
//!   captures the portal's authenticated JSON responses and/or the visible
//!   transaction table and hands both to [`Vault::import_portal_capture`].
//! * **Statement import** – official CSV/PDF statements via
//!   [`Vault::import_statement`].
//!
//! The portals' JSON schemas are undocumented and change, so parsing is
//! schema-agnostic: any array of objects carrying a date, an amount and a
//! description is treated as a transaction list.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use regex::Regex;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::booking_category::{Assignment, Stamp, Stored, write_category};
use crate::booking_edits::{
    EditStamp, take_checked_if_untouched, take_note_if_untouched, write_checked,
};
use crate::connectors::{FetchResult, ImportRun, RemoteAccount, RemoteTransaction, SyncSummary};
use crate::dates::{day_month_on_or_before, de_dates, iso, month_from_name};
use crate::error::CoreError;
use crate::i18n::{tr, trf};
use crate::models::{AccountKind, ConnectorKind};
use crate::money::{json_number_to_cents_rounded, parse_cents};
use crate::vault::Vault;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parsed {
    pub date: String,
    pub text: String,
    pub cents: i64,
    pub id: Option<String>,
    /// Card holder the booking was made by, e.g. a partner card of the same
    /// Amex account ("Erika Mustermann"); `None` = unknown (#243).
    pub card: Option<String>,
}

/// Amex reports charges as positive numbers; Open Bank uses signed amounts.
fn charges_positive(kind: ConnectorKind) -> bool {
    kind == ConnectorKind::AmericanExpress
}

// ------------------------------------------------------------------ primitives

/// Many date spellings -> "YYYY-MM-DD".
pub fn parse_date(s: &str) -> Option<String> {
    static ISO: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})").unwrap());
    static DMY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{1,2})[./](\d{1,2})[./](\d{4}|\d{2})\b").unwrap());
    static DAY_MONTH_NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(\d{1,2})\.?\s+([A-Za-zäÄ]{3,9}\.?)\s+(\d{4})").unwrap()
    });
    static MONTH_NAME_DAY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^([A-Za-z]{3,9})\.?\s+(\d{1,2}),?\s+(\d{4})").unwrap());
    let s = s.trim();
    let ymd = |y, m, d| crate::dates::ymd(y, m, d).map(iso);
    if let Some(c) = ISO.captures(s) {
        return ymd(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?);
    }
    if let Some(c) = DMY.captures(s) {
        return ymd(
            crate::dates::year(&c[3])?,
            c[2].parse().ok()?,
            c[1].parse().ok()?,
        );
    }
    if let Some(c) = DAY_MONTH_NAME.captures(s) {
        return ymd(
            c[3].parse().ok()?,
            month_from_name(&c[2])?,
            c[1].parse().ok()?,
        );
    }
    if let Some(c) = MONTH_NAME_DAY.captures(s) {
        return ymd(
            c[3].parse().ok()?,
            month_from_name(&c[1])?,
            c[2].parse().ok()?,
        );
    }
    None
}

// ------------------------------------------------------------------ JSON

const DATE_KEYS: &[&str] = &[
    "charge_date",
    "chargedate",
    "booking_date",
    "bookingdate",
    "booked_date",
    "transaction_date",
    "transactiondate",
    "posting_date",
    "postingdate",
    "post_date",
    "postdate",
    "value_date",
    "valuedate",
    "operationdate",
    "operation_date",
    "date",
    "datum",
    "bookingdatetime",
    "timestamp",
];
const TEXT_KEYS: &[&str] = &[
    "description",
    "merchant",
    "merchantname",
    "merchant_name",
    "counterparty",
    "counterpartyname",
    "title",
    "name",
    "text",
    "beschreibung",
    "details",
    "remittanceinformation",
    "purpose",
    "concept",
    "extended_details",
    "extendeddetails",
    "reference",
];
const AMOUNT_KEYS: &[&str] = &[
    "signedamount",
    "amount",
    "amountvalue",
    "transactionamount",
    "transaction_amount",
    "betrag",
    "value",
    "billingamount",
    "billing_amount",
    "localamount",
    // Open Bank card portal: `amounts: [{currency, totalAmount}]`
    "amounts",
    "totalamount",
];
const ID_KEYS: &[&str] = &[
    "identifier",
    "transactionid",
    "transaction_id",
    "id",
    "entryreference",
    "entry_reference",
    "referencenumber",
    "reference_number",
    "operationid",
    "movementid",
];
const INDICATOR_KEYS: &[&str] = &[
    "debit_credit_indicator",
    "credit_debit_indicator",
    "creditdebitindicator",
    "debitcreditindicator",
    "type",
    "transactiontype",
];

fn get_ci<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    for k in keys {
        if let Some((_, v)) = obj.iter().find(|(name, _)| name.to_lowercase() == *k)
            && !v.is_null()
        {
            return Some(v);
        }
    }
    None
}

fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().filter_map(value_text).collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(" "))
            }
        }
        Value::Object(o) => get_ci(o, TEXT_KEYS).and_then(value_text),
        _ => None,
    }
}

/// Largest amount accepted from portal JSON: 10 trillion euro in cents.
const MAX_PORTAL_CENTS: i64 = 1_000_000_000_000_000;

fn value_cents(v: &Value) -> Option<i64> {
    match v {
        // Rounded from the number's text (1.005 -> 101, not 100 as in f64).
        // No real account holds more than the cap; the sign handling (`abs`,
        // `-`) downstream would overflow near i64::MAX.
        Value::Number(_) => json_number_to_cents_rounded(v)
            .ok()
            .filter(|c| c.unsigned_abs() <= MAX_PORTAL_CENTS as u64),
        Value::String(s) => parse_cents(s).ok(),
        // a single-currency list such as Open Bank's `amounts: [{…}]`
        Value::Array(a) => a.first().and_then(value_cents),
        Value::Object(o) => get_ci(
            o,
            &[
                "amount",
                "totalamount",
                "value",
                "raw_amount",
                "rawamount",
                "localizedvalue",
                "raw",
            ],
        )
        .and_then(value_cents),
        _ => None,
    }
}

fn is_credit_indicator(obj: &serde_json::Map<String, Value>) -> Option<bool> {
    let v = get_ci(obj, INDICATOR_KEYS)?.as_str()?.to_uppercase();
    match v.as_str() {
        "CRDT" | "CREDIT" | "CR" | "PAYMENT" | "REFUND" | "CREDITS" => Some(true),
        "DBIT" | "DEBIT" | "DR" | "CHARGE" | "PURCHASE" | "DEBITS" => Some(false),
        _ => None,
    }
}

fn parse_tx_object(obj: &serde_json::Map<String, Value>, kind: ConnectorKind) -> Option<Parsed> {
    let date = get_ci(obj, DATE_KEYS)
        .and_then(value_text)
        .and_then(|d| parse_date(&d))?;
    let raw = get_ci(obj, AMOUNT_KEYS).and_then(value_cents)?;
    let text = get_ci(obj, TEXT_KEYS)
        .and_then(value_text)
        .unwrap_or_default();
    let cents = match is_credit_indicator(obj) {
        Some(true) => raw.abs(),
        Some(false) => -raw.abs(),
        None if charges_positive(kind) => -raw,
        None => raw,
    };
    let id = get_ci(obj, ID_KEYS).and_then(value_text);
    Some(Parsed {
        date,
        text,
        cents,
        id,
        card: card_label(obj).or_else(|| card_index(obj).map(|i| format!("#{i}"))),
    })
}

// ------------------------------------------------------------------ cards (#243)

/// Name on the card: Amex `embossed_name` (bookings and `card_member` entries).
const CARD_NAME_KEYS: &[&str] = &[
    "embossedname",
    "cardmembername",
    "cardholdername",
    "cardholder",
];
/// Amex numbers the main card and its partner cards per account (`supplementary_index`).
const CARD_INDEX_KEYS: &[&str] = &["supplementaryindex"];

/// Prefix of a portal booking text that names the card ("Kartenumsatz · Erika Mustermann").
pub const CARD_BOOKING_TEXT: &str = "Kartenumsatz";
pub const CARD_SEPARATOR: &str = " · ";

fn get_norm<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| {
        obj.iter()
            .find(|(name, v)| norm_key(name) == *k && !v.is_null())
            .map(|(_, v)| v)
    })
}

/// The object itself and objects nested one level below it under a card key
/// (`card_member: {…}`, `card: {…}`).
fn card_scopes(obj: &serde_json::Map<String, Value>) -> Vec<&serde_json::Map<String, Value>> {
    let mut out = vec![obj];
    for (k, v) in obj {
        let k = norm_key(k);
        if let (true, Some(o)) = (k.contains("card") || k.contains("member"), v.as_object()) {
            out.push(o);
        }
    }
    out
}

/// "MAX MUSTERMANN" -> "Max Mustermann"; mixed case stays as it is.
fn title_case(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().any(|c| c.is_lowercase()) {
        return s;
    }
    s.split(' ')
        .map(|w| {
            let lower = w.to_lowercase();
            let mut c = lower.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        })
        .collect::<Vec<String>>()
        .join(" ")
}

/// Card holder of a booking or card-member object.
fn card_label(obj: &serde_json::Map<String, Value>) -> Option<String> {
    let scopes = card_scopes(obj);
    scopes
        .iter()
        .find_map(|o| get_norm(o, CARD_NAME_KEYS).and_then(Value::as_str))
        .map(title_case)
        .or_else(|| {
            scopes.iter().find_map(|o| {
                let part = |k: &str| get_norm(o, &[k]).and_then(Value::as_str).map(str::trim);
                let full = [part("firstname"), part("lastname")]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ");
                (!full.trim().is_empty()).then(|| title_case(&full))
            })
        })
        .filter(|n| !n.is_empty())
}

fn card_index(obj: &serde_json::Map<String, Value>) -> Option<String> {
    card_scopes(obj)
        .iter()
        .find_map(|o| get_norm(o, CARD_INDEX_KEYS).and_then(value_text))
}

/// `supplementary_index` -> card label from the portal's card-member lists
/// (`card_member_totals`, `supplementary_accounts`), for bookings that only
/// carry the index.
fn card_directory(v: &Value, out: &mut HashMap<String, String>) {
    match v {
        Value::Object(o) => {
            if let (Some(i), Some(l)) = (card_index(o), card_label(o)) {
                out.entry(i).or_insert(l);
            }
            o.values().for_each(|x| card_directory(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| card_directory(x, out)),
        _ => {}
    }
}

/// What one portal capture holds: posted bookings, pending (not yet posted)
/// card charges and the card balance.
#[derive(Debug, Default)]
pub(crate) struct Capture {
    pub posted: Vec<Parsed>,
    pub pending: Vec<Parsed>,
    /// A pending list (possibly empty) was among the captured responses (diagnostics).
    pub pending_listed: bool,
    /// The portal's own booking list was among the responses (Edenred): even when
    /// none of its entries counts (all declined), the visible table is not read instead.
    pub bookings_listed: bool,
    /// Amex: the portal's transaction list said the period has no charges at all
    /// (`total_count` 0, empty list). Only a verdict when nothing else held a booking.
    pub period_empty: bool,
    pub balance: Option<(String, i64)>,
    credit: CardCredit,
}

/// Bank-reported credit metadata, separate from the booked balance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CardCredit {
    available: Option<i64>,
    limit: Option<i64>,
}

impl CardCredit {
    fn add_to(self, fetch: &mut FetchResult, account_ref: &str) {
        if let Some(cents) = self.available {
            fetch.available_credits.push((account_ref.into(), cents));
        }
        if let Some(cents) = self.limit {
            fetch.credit_limits.push((account_ref.into(), cents));
        }
    }
}

/// Status fields that mark a single item as pending.
const STATUS_KEYS: &[&str] = &["status", "transaction_status", "transactionstatus"];

/// A pending charge outside a `pending…` list: a status field says so, or (Amex) the
/// id is an authorisation number. Amex delivers open charges in a plain `transactions`
/// list; their ids are `P` + digits, posted ones never are (`AT…`, `1000…`).
fn item_is_pending(obj: &serde_json::Map<String, Value>, p: &Parsed, kind: ConnectorKind) -> bool {
    // Open Bank's actual list distinguishes these two statuses. Its explicit
    // transaction code wins over generic status fields.
    if kind == ConnectorKind::AmazonVisa
        && let Some(code) = get_ci(obj, &["transactionstatuscode"]).and_then(value_text)
    {
        match code.to_ascii_lowercase().as_str() {
            "authorized" | "authorised" | "autorisiert" | "pending" | "pdng" | "vorgemerkt" => {
                return true;
            }
            "liquidated" => return false,
            _ => {}
        }
    }
    let status = get_ci(obj, STATUS_KEYS)
        .and_then(value_text)
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if ["pending", "pdng", "authori", "vorgemerkt"]
        .iter()
        .any(|w| status.contains(w))
    {
        return true;
    }
    kind == ConnectorKind::AmericanExpress
        && p.id.as_deref().is_some_and(|id| {
            id.len() >= 11 && id.starts_with('P') && id[1..].chars().all(|c| c.is_ascii_digit())
        })
}

fn walk(v: &Value, kind: ConnectorKind, pending: bool, out: &mut Capture) {
    match v {
        Value::Array(items) => {
            let parsed: Vec<(Parsed, bool)> = items
                .iter()
                .filter_map(|i| {
                    let o = i.as_object()?;
                    let p = parse_tx_object(o, kind)?;
                    let is_pending = pending || item_is_pending(o, &p, kind);
                    Some((p, is_pending))
                })
                .collect();
            if !parsed.is_empty() {
                for (p, is_pending) in parsed {
                    if is_pending {
                        out.pending.push(p)
                    } else {
                        out.posted.push(p)
                    }
                }
            } else {
                items.iter().for_each(|i| walk(i, kind, pending, out));
            }
        }
        Value::Object(o) => {
            for (k, val) in o {
                let pending_key = k.to_lowercase().contains("pending");
                if pending_key && val.is_array() {
                    out.pending_listed = true;
                }
                walk(val, kind, pending || pending_key, out);
            }
        }
        _ => {}
    }
}

/// Preferred balance fields (normalised: lowercase, no `_`/`-`), strict priority order.
/// Live total debt first; statement/billing-cycle amounts only as a last resort.
const BALANCE_KEYS: &[&str] = &[
    "statementbalanceamount",
    "currentbalance",
    "totalbalance",
    "outstandingbalance",
    "balanceamount",
    "accountbalance",
    "laststatementbalanceamount",
];

fn norm_key(k: &str) -> String {
    k.chars()
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// An object that lists several balance fields side by side (the card's balance
/// summary): a zero there is a real balance, e.g. Amex `statement_balance_amount`
/// once the last statement is paid. A lone zero elsewhere is a placeholder.
fn is_balance_summary(o: &serde_json::Map<String, Value>) -> bool {
    o.keys().filter(|k| norm_key(k).contains("balance")).count() >= 3
}

/// Open Bank puts its balance at a statement's closing date into the statement
/// document too (see the anonymized sample in portal_statements.rs). It must
/// not be mistaken for the current card position just because the key matches.
fn is_openbank_statement(o: &serde_json::Map<String, Value>) -> bool {
    let has = |key| o.keys().any(|k| norm_key(k) == key);
    (has("statementdate") && (has("statementstatus") || has("documentid")))
        || (has("settlementperiod") && has("documentdate"))
}

fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(o) => {
            let zero_counts = is_balance_summary(o);
            if let Some((_, x)) = o.iter().find(|(k, x)| {
                norm_key(k) == key && value_cents(x).is_some_and(|c| c != 0 || zero_counts)
            }) {
                return Some(x);
            }
            o.values().find_map(|x| find_key(x, key))
        }
        Value::Array(a) => a.iter().find_map(|x| find_key(x, key)),
        _ => None,
    }
}

/// Live Open Bank card overview, identified by the fields observed together
/// in the portal. The used credit (currentAmountAuthorized) includes card
/// authorizations; it is not the booked balance. Never take a position from
/// the historical statement document or mix fields from different objects.
/// The balance keeps the portal's sign until [`openbank_signed_balance`]; the
/// third value is the used credit that decides it.
fn openbank_position(v: &Value) -> Option<(Option<i64>, CardCredit, Option<i64>)> {
    match v {
        Value::Object(o) => {
            if is_openbank_statement(o) {
                return None;
            }
            let has = |key| o.keys().any(|k| norm_key(k) == key);
            let amount = |key| {
                get_norm(o, &[key])
                    .filter(|v| v.is_number() || v.is_string())
                    .and_then(value_cents)
                    .filter(|c| c.unsigned_abs() <= MAX_PORTAL_CENTS as u64)
            };
            if has("currentbalance")
                && has("currentamountauthorized")
                && has("availableamount")
                && has("limit")
            {
                let balance = amount("currentbalance");
                let credit = CardCredit {
                    available: amount("availableamount"),
                    limit: amount("limit").filter(|c| *c >= 0),
                };
                if balance.is_some() || credit.available.is_some() || credit.limit.is_some() {
                    // Both used figures should agree; if not, take the higher one.
                    let spent = credit.limit.zip(credit.available).map(|(l, a)| l - a);
                    let used = amount("currentamountauthorized").max(spent);
                    return Some((balance, credit, used));
                }
            }
            o.iter()
                .filter(|(k, _)| norm_key(k) != "composedata")
                .find_map(|(_, x)| openbank_position(x))
        }
        Value::Array(a) => a.iter().find_map(openbank_position),
        _ => None,
    }
}

/// Rows of one transaction list, over all its pages.
#[derive(Clone, Default)]
struct OpenbankList {
    /// Id and date of the booked rows.
    posted: Vec<(String, String)>,
    pending: Vec<Parsed>,
}

impl OpenbankList {
    fn add(&mut self, posted: &[Parsed], pending: &[Parsed]) {
        let ids = posted
            .iter()
            .filter_map(|p| Some((p.id.clone()?, p.date.clone())));
        self.posted.extend(ids);
        self.pending.extend_from_slice(pending);
    }

    /// Sum of the open charges (refunds negative), each once.
    fn held(&self) -> i64 {
        let mut seen: HashSet<&str> = self.posted.iter().map(|(id, _)| id.as_str()).collect();
        self.pending
            .iter()
            .filter(|p| p.id.as_deref().is_none_or(|id| seen.insert(id)))
            .fold(0, |sum: i64, p| sum.saturating_sub(p.cents))
    }
}

/// The newest transaction list. A capture keeps the lists of earlier page loads
/// too, and a charge released or posted since is still open there: fine for the
/// bookings, but no evidence for the current balance.
#[derive(Default)]
struct OpenbankHolds {
    /// More than one if a page may continue the list or start it again.
    readings: Vec<OpenbankList>,
    /// The last list page named a next one.
    continues: bool,
}

impl OpenbankHolds {
    /// `posted` and `pending` are the rows of this body.
    fn add(&mut self, body: &Value, posted: &[Parsed], pending: &[Parsed]) {
        // The first page of a list carries this flag, also when it is empty;
        // later pages may.
        let flagged = body.get("hasMultipleCards").is_some();
        if posted.is_empty() && pending.is_empty() && !flagged {
            return;
        }
        if !self.continues {
            self.readings.clear();
        }
        // Newest first, a list loaded again repeats its booked rows down to its
        // oldest date. A page that skips one of them continues the list.
        let rows = || posted.iter().chain(pending);
        let oldest = rows().map(|p| p.date.as_str()).min().unwrap_or_default();
        let skips_booked = self
            .readings
            .iter()
            .flat_map(|l| &l.posted)
            .any(|(id, date)| date.as_str() > oldest && rows().all(|p| p.id.as_ref() != Some(id)));
        for list in &mut self.readings {
            list.add(posted, pending);
        }
        if self.readings.is_empty() || (flagged && !skips_booked) {
            let mut list = OpenbankList::default();
            list.add(posted, pending);
            self.readings.push(list);
        }
        self.continues = body
            .pointer("/metadata/nextCursor")
            .and_then(Value::as_str)
            .is_some_and(|cursor| !cursor.is_empty());
    }
}

/// Open Bank's booked balance with GiroCrab's sign. The portal sends an open
/// amount as a negative or as a positive number (#3916), so only the amount is
/// taken from it. Used credit minus the listed authorizations is the booked debt
/// or, negative, the credit. If neither matches the amount (authorizations
/// missing), the card is in credit only when no credit is used. Anything else,
/// missing figures included, counts as owed rather than raising net worth.
/// Unlisted authorizations can mislead both ways: a credit below them counts as
/// owed, a debt below an unlisted refund counts as a credit.
fn openbank_signed_balance(balance: i64, used: Option<i64>, holds: &OpenbankHolds) -> i64 {
    let amount = balance.saturating_abs();
    let credit = |used: i64, held: i64| {
        let booked = used.saturating_sub(held);
        booked == -amount || (used <= 0 && booked != amount)
    };
    let in_credit = used.is_some_and(|used| match holds.readings.as_slice() {
        [] => credit(used, 0),
        lists => lists.iter().all(|list| credit(used, list.held())),
    });
    if in_credit { amount } else { -amount }
}

/// Finds a card balance (owed amount, stored negative) in a JSON document.
/// Returns the matched key and the balance in cents.
fn find_balance(v: &Value, kind: ConnectorKind) -> Option<(String, i64)> {
    let owed = |c: i64| {
        // a benefit card holds a credit, not a debt
        if kind == ConnectorKind::Edenred {
            c
        } else if charges_positive(kind) || c > 0 {
            -c.abs()
        } else {
            c
        }
    };
    for key in BALANCE_KEYS {
        if let Some(c) = find_key(v, key).and_then(value_cents) {
            return Some((key.to_string(), owed(c)));
        }
    }
    fn generic(v: &Value) -> Option<(String, i64)> {
        match v {
            Value::Object(o) => {
                for (k, val) in o {
                    let kl = norm_key(k);
                    if kl.contains("balance")
                        && ![
                            "available",
                            "minimum",
                            "statement",
                            "previous",
                            "last",
                            "payment",
                            "due",
                            "debit",
                            "charge",
                        ]
                        .iter()
                        .any(|x| kl.contains(x))
                        && let Some(c) = value_cents(val).filter(|c| *c != 0)
                    {
                        return Some((k.clone(), c));
                    }
                }
                o.values().find_map(generic)
            }
            Value::Array(a) => a.iter().find_map(generic),
            _ => None,
        }
    }
    generic(v).map(|(k, c)| (k, owed(c)))
}

/// Diagnostic: names of keys with a non-zero numeric value that mention
/// balance/amount. Key names only – the debug log never carries amounts.
fn candidate_keys(v: &Value, out: &mut std::collections::BTreeSet<String>) {
    match v {
        Value::Object(o) => {
            for (k, val) in o {
                let kl = k.to_lowercase();
                if (kl.contains("balance") || kl.contains("amount"))
                    && val.as_f64().is_some_and(|f| f != 0.0)
                {
                    out.insert(safe_key(k));
                }
                candidate_keys(val, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| candidate_keys(x, out)),
        _ => {}
    }
}

/// Posted bookings and balance of a capture (pending charges are left out).
pub fn parse_json_bodies(bodies: &[String], kind: ConnectorKind) -> (Vec<Parsed>, Option<i64>) {
    let c = parse_capture(bodies, kind);
    (c.posted, c.balance.map(|(_, c)| c))
}

/// Edenred (`nutzer.edenred.de`): the portal's card list and card operations in
/// the shape the generic reader understands. Operations become a `transactions`
/// list (`operation_ref`, `date`, the merchant `outlet.name`, the sum of the
/// wallet amounts: negative = payment; a top-up is named after the `employer`, as
/// its `outlet.name` holds only the portal's greeting); the card list becomes the card balance,
/// the sum of the wallets' `total_balance` (a credit, not a debt), written as a
/// balance summary so that 0 counts too. Edenred gives amounts and balances in
/// cents. Other bodies stay as they are.
fn edenred_body(v: &Value, employer: Option<&str>) -> Option<Value> {
    let data = v.get("data")?;
    let items = data
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![data.clone()]);
    // An empty list is the booking list of a card without (or with only declined)
    // operations: it must count as present, or the visible table would be read instead.
    if items.is_empty() || items.iter().any(|i| i.get("operation_ref").is_some()) {
        let tx: Vec<Value> = items
            .iter()
            .filter(|i| {
                let status = format!("{} {}", text_of(i, "status"), text_of(i, "cleared_status"))
                    .to_lowercase();
                !["declin", "reject", "cancel", "fail", "refus"]
                    .iter()
                    .any(|w| status.contains(w))
            })
            .filter_map(|i| {
                let wallets = i.pointer("/transaction_details/wallets")?.as_array()?;
                let cents: i64 = wallets
                    .iter()
                    .filter_map(|w| edenred_cents(w.get("amount")?))
                    .sum();
                let kind = text_of(i, "type").to_lowercase();
                let outlet = text_of(i, "/outlet/name");
                let text = match employer {
                    // a top-up: the outlet name is a greeting ("Viel Spaß beim Shoppen!")
                    Some(e) if cents > 0 && EDENRED_TOP_UPS.contains(&kind.as_str()) => {
                        e.to_string()
                    }
                    _ if outlet.is_empty() => text_of(i, "type"),
                    _ => outlet,
                };
                Some(serde_json::json!({
                    "date": text_of(i, "date"),
                    "amount": cents as f64 / 100.0,
                    "description": text,
                    "identifier": text_of(i, "operation_ref"),
                }))
            })
            .collect();
        return Some(serde_json::json!({ "transactions": tx }));
    }
    let wallets: Vec<&Value> = items
        .iter()
        .filter_map(|i| i.get("wallets")?.as_array())
        .flatten()
        .collect();
    if wallets.iter().any(|w| w.get("total_balance").is_some()) {
        let cents: i64 = wallets
            .iter()
            .filter_map(|w| edenred_cents(w.get("total_balance")?))
            .sum();
        let amount = cents as f64 / 100.0;
        return Some(serde_json::json!({
            "current_balance": amount,
            "card_balance": amount,
            "wallet_balance": amount,
        }));
    }
    None
}

/// Operation types of an Edenred top-up by the employer.
const EDENRED_TOP_UPS: [&str; 3] = ["topup", "top_up", "load"];

/// The employer that loads the cards, from the portal's card list (`employer.name`).
fn edenred_employer(v: &Value) -> Option<String> {
    let data = v.get("data")?;
    let items = data
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![data.clone()]);
    items
        .iter()
        .map(|i| text_of(i, "/employer/name"))
        .find(|n| !n.trim().is_empty())
}

/// An Edenred amount: a number of cents (2406 = 24,06 €).
fn edenred_cents(v: &Value) -> Option<i64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .map(|c| c.round() as i64)
}

/// The text at `key` (a field name or a JSON pointer), "" if missing.
fn text_of(v: &Value, key: &str) -> String {
    let x = if key.starts_with('/') {
        v.pointer(key)
    } else {
        v.get(key)
    };
    x.and_then(value_text).unwrap_or_default()
}

/// Amex: the portal's transaction list (`financials/transactions`,
/// `{"status", "total_count", "transactions": [...]}`) reports a period without
/// charges: `total_count` is 0 and the list is empty. A summary that merely carries
/// an empty `transactions` array, or a page past the end (`total_count` > 0), is no
/// verdict.
fn amex_period_empty(v: &Value) -> bool {
    v.get("transactions")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty)
        && v.get("total_count").and_then(Value::as_u64) == Some(0)
}

pub(crate) fn parse_capture(bodies: &[String], kind: ConnectorKind) -> Capture {
    let mut c = Capture::default();
    let mut cards = HashMap::new();
    let mut openbank_used = None;
    let mut openbank_holds = OpenbankHolds::default();
    // Edenred: the card list names the employer that top-ups come from.
    let employer = (kind == ConnectorKind::Edenred)
        .then(|| {
            bodies
                .iter()
                .filter_map(|b| serde_json::from_str::<Value>(b).ok())
                .find_map(|v| edenred_employer(&v))
        })
        .flatten();
    for b in bodies {
        let Ok(v) = serde_json::from_str::<Value>(b) else {
            continue;
        };
        let v = match kind {
            ConnectorKind::Edenred => match edenred_body(&v, employer.as_deref()) {
                Some(t) => {
                    c.bookings_listed |= t.get("transactions").is_some();
                    t
                }
                None => v,
            },
            ConnectorKind::AmericanExpress => {
                c.period_empty |= amex_period_empty(&v);
                v
            }
            _ => v,
        };
        let (posted, pending) = (c.posted.len(), c.pending.len());
        walk(&v, kind, false, &mut c);
        card_directory(&v, &mut cards);
        // Open Bank reloads the card overview while the portal is open: keep
        // the latest usable position, with its own credit metadata.
        if kind == ConnectorKind::AmazonVisa {
            openbank_holds.add(&v, &c.posted[posted..], &c.pending[pending..]);
            if let Some((Some(balance), credit, used)) = openbank_position(&v) {
                c.balance = Some(("currentbalance".into(), balance));
                c.credit = credit;
                openbank_used = used;
            }
        } else if kind == ConnectorKind::Edenred {
            if let Some(b) = find_balance(&v, kind) {
                c.balance = Some(b);
            }
        } else if c.balance.is_none() {
            c.balance = find_balance(&v, kind);
        }
    }
    // Bookings with only a card index: name them from the card-member list (#243).
    for t in c.posted.iter_mut().chain(c.pending.iter_mut()) {
        if let Some(i) = t.card.as_deref().and_then(|c| c.strip_prefix('#')) {
            t.card = Some(
                cards
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("Karte {i}")),
            );
        }
    }
    // The portal re-sends overlapping pages; drop exact repeats of the same source id.
    // Pending charges get a new id (and often a longer text) once posted, so they are
    // never stored as regular bookings: only as holds, see `to_fetch`.
    let mut seen = std::collections::HashSet::new();
    c.posted
        .retain(|t| t.id.as_ref().is_none_or(|id| seen.insert(id.clone())));
    c.pending
        .retain(|t| t.id.as_ref().is_none_or(|id| seen.insert(id.clone())));
    if kind == ConnectorKind::AmazonVisa
        && let Some((_, balance)) = &mut c.balance
    {
        *balance = openbank_signed_balance(*balance, openbank_used, &openbank_holds);
    }
    c
}

/// Keys-only structure of JSON bodies: every string/number/bool is masked, so the
/// dump reveals field names and types but no personal data.
pub fn schema_of(v: &Value, depth: usize) -> Value {
    match v {
        Value::Null => Value::String("null".into()),
        Value::Bool(_) => Value::String("bool".into()),
        Value::Number(_) => Value::String("number".into()),
        Value::String(_) => Value::String("string".into()),
        _ if depth > 12 => Value::String("…".into()),
        Value::Array(a) => {
            let first = a
                .first()
                .map(|x| schema_of(x, depth + 1))
                .unwrap_or(Value::Null);
            serde_json::json!({ "array_len": a.len(), "item": first })
        }
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| (safe_key(k), schema_of(x, depth + 1)))
                .collect(),
        ),
    }
}

// ------------------------------------------------------------------ DOM rows

/// `rows` = visible table rows, each a list of cell texts.
pub fn parse_dom_rows(rows: &[Vec<String>], kind: ConnectorKind) -> Vec<Parsed> {
    let mut out = Vec::new();
    for row in rows {
        let cells: Vec<&str> = row
            .iter()
            .map(|c| c.trim())
            .filter(|c| !c.is_empty())
            .collect();
        let date = cells.iter().find_map(|c| parse_date(c));
        // amount: last cell that parses as a money value with a decimal part
        let amount = cells
            .iter()
            .rev()
            .find(|c| c.contains(',') || c.contains('.'))
            .and_then(|c| parse_cents(c).ok());
        let (Some(date), Some(raw)) = (date, amount) else {
            continue;
        };
        let text = cells
            .iter()
            .filter(|c| parse_date(c).is_none() && parse_cents(c).is_err())
            .max_by_key(|c| c.len())
            .map(|c| c.to_string())
            .unwrap_or_default();
        out.push(Parsed {
            date,
            text,
            cents: if charges_positive(kind) { -raw } else { raw },
            id: None,
            card: None,
        });
    }
    out
}

// ------------------------------------------------------------------ CSV

pub fn split_csv(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' {
            quoted = true;
        } else if c == delim {
            row.push(std::mem::take(&mut cell));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut cell));
            if row.iter().any(|x| !x.trim().is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            cell.push(c);
        }
    }
    row.push(cell);
    if row.iter().any(|x| !x.trim().is_empty()) {
        rows.push(row);
    }
    rows
}

pub fn parse_csv(text: &str, kind: ConnectorKind) -> Vec<Parsed> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or("");
    let delim = [';', ',', '\t']
        .into_iter()
        .max_by_key(|d| first.matches(*d).count())
        .unwrap_or(',');
    let rows = split_csv(text, delim);
    // header = first row that names a date and an amount column
    let find = |row: &[String], names: &[&str]| {
        row.iter().position(|c| {
            names
                .iter()
                .any(|n| c.trim().to_lowercase().trim_matches('"') == *n)
        })
    };
    let mut header_idx = None;
    for (i, r) in rows.iter().enumerate().take(15) {
        let d = find(
            r,
            &[
                "datum",
                "date",
                "buchungstag",
                "buchungsdatum",
                "belegdatum",
                "transaktionsdatum",
                "transaction date",
            ],
        );
        let a = find(
            r,
            &["betrag", "amount", "umsatz", "betrag (eur)", "amount (eur)"],
        );
        if let (Some(d), Some(a)) = (d, a) {
            header_idx = Some((i, d, a, r.clone()));
            break;
        }
    }
    let Some((hi, di, ai, header)) = header_idx else {
        return vec![];
    };
    let ti = find(
        &header,
        &[
            "beschreibung",
            "description",
            "verwendungszweck",
            "buchungstext",
            "händler",
            "merchant",
            "text",
            "beschreibung/verwendungszweck",
        ],
    );
    let pi = find(
        &header,
        &[
            "erscheint auf ihrer abrechnung als",
            "appears on your statement as",
            "details",
            "zusatzinformationen",
        ],
    );
    let ci = find(&header, &["soll/haben", "debit/credit", "type", "typ"]);
    let mut out = Vec::new();
    for r in rows.iter().skip(hi + 1) {
        let (Some(d), Some(a)) = (
            r.get(di).and_then(|x| parse_date(x)),
            r.get(ai).and_then(|x| parse_cents(x).ok()),
        ) else {
            continue;
        };
        let mut text = ti
            .and_then(|i| r.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if let Some(extra) = pi
            .and_then(|i| r.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && !text.contains(*s))
        {
            text = format!("{text} {extra}").trim().to_string();
        }
        let cents = match ci.and_then(|i| r.get(i)).map(|s| s.trim().to_uppercase()) {
            Some(s) if s == "S" || s == "DEBIT" || s == "D" => -a.abs(),
            Some(s) if s == "H" || s == "CREDIT" || s == "C" => a.abs(),
            _ if charges_positive(kind) => -a,
            _ => a,
        };
        out.push(Parsed {
            date: d,
            text,
            cents,
            id: None,
            card: None,
        });
    }
    out
}

// ------------------------------------------------------------------ PDF statements

/// Line-based best effort on extracted statement text:
/// `DD.MM.[YY[YY]]  Beschreibung …  1.234,56[-| CR| H]`.
pub fn parse_statement_text(text: &str, kind: ConnectorKind) -> Vec<Parsed> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(\d{1,2}\.\d{1,2}\.(?:\d{4}|\d{2})?)\s+(?:(\d{1,2}\.\d{1,2}\.(?:\d{4}|\d{2})?)\s+)?(.+?)\s+(-?\d{1,3}(?:\.\d{3})*,\d{2}|-?\d+,\d{2})\s*(-|CR|H|S|\+)?\s*$").unwrap()
    });
    // A "DD.MM." line falls on or before the statement's latest date. Dates after
    // today are fine print (new terms, card expiry), not the statement's.
    let today = crate::dates::today();
    let latest = de_dates(text)
        .filter(|d| *d <= today)
        .max()
        .unwrap_or(today);
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(c) = LINE.captures(line) else {
            continue;
        };
        let date = match c[1].strip_suffix('.').and_then(|dm| dm.split_once('.')) {
            Some((d, m)) => d
                .parse()
                .ok()
                .zip(m.parse().ok())
                .and_then(|(d, m)| day_month_on_or_before(d, m, latest))
                .map(iso),
            None => parse_date(&c[1]),
        };
        let Some(date) = date else {
            continue;
        };
        let Ok(raw) = parse_cents(&c[4]) else {
            continue;
        };
        let suffix = c.get(5).map(|m| m.as_str()).unwrap_or("");
        let credit_marked = matches!(suffix, "-" | "CR" | "H");
        let cents = if credit_marked {
            raw.abs()
        } else if suffix == "S" || suffix == "+" {
            -raw.abs()
        } else if charges_positive(kind) {
            -raw
        } else {
            raw
        };
        out.push(Parsed {
            date,
            text: c[3].trim().to_string(),
            cents,
            id: None,
            card: None,
        });
    }
    out
}

pub fn parse_statement_bytes(
    file_name: &str,
    bytes: &[u8],
    pdf_hint: &str,
    kind: ConnectorKind,
) -> Vec<Parsed> {
    if bytes.starts_with(b"%PDF") || file_name.to_lowercase().ends_with(".pdf") {
        let mut text = pdf_hint.to_string();
        let mut out = parse_statement_text(&text, kind);
        if out.is_empty() {
            text = crate::documents::extract_pdf_text(bytes);
            out = parse_statement_text(&text, kind);
        }
        out
    } else {
        let text = crate::text::decode_bank_bytes(bytes);
        parse_csv(&text, kind)
    }
}

// ------------------------------------------------------------------ store

/// `external_id` prefix of pending card charges ("vorgemerkt"); `Booking.is_pending`
/// relies on the `pending-` start. A hold is never dropped silently: only when its
/// posted booking arrives ([`resolve_holds`]) or when the user discards it
/// ([`Vault::discard_portal_holds`]). The generic 14-day expiry in `persist.rs` skips it.
pub(crate) const HOLD_PREFIX: &str = "pending-hold-portal-";

/// Days a posted booking may lie before / after the pending charge it settles.
const SETTLE_DAYS_BEFORE: i64 = 1;
const SETTLE_DAYS_AFTER: i64 = 5;

/// A pending charge the portal no longer lists as open whose posted booking was not
/// found yet (#629): the user browses older billing periods or discards it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PortalHold {
    pub id: i64,
    pub booking_date: String,
    pub amount_cents: i64,
    pub counterparty: String,
}

/// Holds need a reported balance: without one the balance is accumulated from the
/// stored bookings, and a hold resolved later would stay in it.
fn to_fetch(
    connection_id: i64,
    name: &str,
    kind: ConnectorKind,
    parsed: Vec<Parsed>,
    holds: Vec<Parsed>,
    balance: Option<i64>,
) -> FetchResult {
    fetch_into(
        &account_ref(kind, connection_id),
        name,
        kind,
        parsed,
        holds,
        balance,
    )
}

/// [`to_fetch`] into the account with `account_ref` (see [`stored_account_ref`]).
fn fetch_into(
    account_ref: &str,
    name: &str,
    kind: ConnectorKind,
    parsed: Vec<Parsed>,
    holds: Vec<Parsed>,
    balance: Option<i64>,
) -> FetchResult {
    let (mut account, transactions) = card_account(
        account_ref,
        name,
        "",
        parsed,
        holds,
        balance,
        kind == ConnectorKind::AmazonVisa,
    );
    // a benefit card holds a credit: no credit-card rules (open amount, settlement)
    if kind == ConnectorKind::Edenred {
        account.kind = AccountKind::PaymentService;
    }
    FetchResult {
        // a reported balance, even 0, replaces the stored one
        balances_reported: if balance.is_some() {
            vec![account.external_ref.clone()]
        } else {
            Vec::new()
        },
        accounts: vec![account],
        transactions,
        state: None,
        // no reported balance: accumulate the imported bookings instead
        adjust_balances: balance.is_none(),
        ..Default::default()
    }
}

/// One card account with its bookings and pending charges as holds. Visa's
/// explicit authorization status is usable even without a balance.
fn card_account(
    account_ref: &str,
    name: &str,
    number: &str,
    parsed: Vec<Parsed>,
    holds: Vec<Parsed>,
    balance: Option<i64>,
    visa: bool,
) -> (RemoteAccount, Vec<RemoteTransaction>) {
    let mut transactions = Vec::new();
    let mut push = |list: Vec<Parsed>, prefix: &str, pending: bool| {
        let mut seen: HashMap<(String, i64, String), u32> = HashMap::new();
        let mut ids_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for p in list {
            let booking_text = match (&p.card, pending) {
                (_, true) => "Kartenumsatz (vorgemerkt)".to_string(),
                (Some(card), false) => format!("{CARD_BOOKING_TEXT}{CARD_SEPARATOR}{card}"),
                (None, false) => CARD_BOOKING_TEXT.to_string(),
            };
            let mut t = RemoteTransaction {
                account_ref: account_ref.to_string(),
                external_id: String::new(),
                booking_date: p.date.clone(),
                value_date: p.date.clone(),
                amount_cents: p.cents,
                currency: "EUR".into(),
                counterparty: p.text.clone(),
                counterparty_iban: String::new(),
                purpose: String::new(),
                booking_text,
                ..Default::default()
            };
            let n = seen.entry((p.date, p.cents, p.text)).or_insert(0);
            t.external_id = match p.id {
                Some(id) if ids_seen.insert(id.clone()) => format!("{prefix}id:{id}"),
                _ => format!("{prefix}{}", t.content_id(*n)),
            };
            *n += 1;
            transactions.push(t);
        }
    };
    push(parsed, "", false);
    if balance.is_some() || visa {
        push(holds, HOLD_PREFIX, true);
    }
    let account = RemoteAccount {
        external_ref: account_ref.to_string(),
        name: name.to_string(),
        owner: String::new(),
        iban: String::new(),
        account_number: number.to_string(),
        currency: "EUR".into(),
        kind: AccountKind::CreditCard,
        balance_cents: balance.unwrap_or(0),
        balance_date: crate::connectors::today(),
    };
    (account, transactions)
}

pub(crate) fn account_ref(kind: ConnectorKind, connection_id: i64) -> String {
    format!(
        "portal-{}-{}",
        kind.as_str().replace(':', "-"),
        connection_id
    )
}

/// The `external_ref` of the login's portal account as stored. [`account_ref`] holds the
/// local connection id, which differs on every device: an account created on another
/// device keeps that device's id when the vault merge brings it here, and a sync here
/// looking only for its own id would open a second account. Takes this device's own
/// ref first, then the oldest account of the login with another device's ref, else the
/// own ref for a new account. Card accounts (`<ref>-<card>`) are not the portal account;
/// logins with several cards keep their own base (statements and keyed cards build on it).
fn stored_account_ref(
    conn: &rusqlite::Connection,
    kind: ConnectorKind,
    connection_id: i64,
) -> Result<String, CoreError> {
    let own = account_ref(kind, connection_id);
    let prefix = own.trim_end_matches(|c: char| c.is_ascii_digit());
    let mut q = conn.prepare(
        "SELECT external_ref FROM accounts
          WHERE connection_id = ?1 AND deleted_ms IS NULL AND substr(external_ref, 1, ?2) = ?3
          ORDER BY external_ref = ?4 DESC, id",
    )?;
    let refs = q.query_map(
        params![connection_id, prefix.len() as i64, prefix, own],
        |r| r.get::<_, String>(0),
    )?;
    for r in refs {
        let r = r?;
        let id = &r[prefix.len()..];
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
            return Ok(r);
        }
    }
    Ok(own)
}

/// Base account of a login (the existing account selection for hold recovery).
fn portal_base_account(
    db: &rusqlite::Connection,
    kind: ConnectorKind,
    connection_id: i64,
) -> Result<Option<i64>, CoreError> {
    let reference = stored_account_ref(db, kind, connection_id)?;
    Ok(db
        .query_row(
            "SELECT id FROM accounts WHERE connection_id = ?1 AND external_ref = ?2 AND deleted_ms IS NULL",
            params![connection_id, reference],
            |r| r.get(0),
        )
        .optional()?)
}

/// Verified history requires a sole, live card.
fn sole_visa_account(
    db: &rusqlite::Connection,
    connection_id: i64,
) -> Result<Option<(i64, i64)>, CoreError> {
    Ok(db
        .query_row(
            "SELECT MIN(id), MIN(created_ms) FROM accounts
             WHERE connection_id = ?1 AND deleted_ms IS NULL
             HAVING COUNT(*) = 1 AND MAX(archived_unix) IS NULL",
            [connection_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Ordinary hold recovery preserves the base-account lookup, including
/// multi-card logins. A sole keyed Visa account is the unambiguous fallback.
fn portal_hold_account(
    db: &rusqlite::Connection,
    kind: ConnectorKind,
    connection_id: i64,
    verified: bool,
) -> Result<Option<i64>, CoreError> {
    if !verified || kind != ConnectorKind::AmazonVisa {
        let base = portal_base_account(db, kind, connection_id)?;
        if base.is_some() || kind != ConnectorKind::AmazonVisa {
            return Ok(base);
        }
    }
    Ok(sole_visa_account(db, connection_id)?.map(|(id, _)| id))
}

/// Connector of a portal the app reads in its embedded browser (Edenred): a
/// sync always goes through the portal window, never through the core.
pub struct PortalOnlyConnector;

#[async_trait::async_trait]
impl crate::connectors::BankConnector for PortalOnlyConnector {
    async fn begin(
        &mut self,
        _: &crate::connectors::ConnectContext,
    ) -> crate::error::CoreResult<crate::connectors::Phase> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte im Portal-Fenster anmelden und abrufen.").into(),
        })
    }
    async fn respond(
        &mut self,
        ctx: &crate::connectors::ConnectContext,
        _: crate::connectors::ChallengeResponse,
    ) -> crate::error::CoreResult<crate::connectors::Phase> {
        self.begin(ctx).await
    }
    async fn fetch(
        &mut self,
        _: &crate::connectors::ConnectContext,
    ) -> crate::error::CoreResult<FetchResult> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte im Portal-Fenster anmelden und abrufen.").into(),
        })
    }
}

// ------------------------------------------------------------------ several cards (#243)

/// One card of a portal login, e.g. an entry of the Amex card switcher. `key`
/// tags the captured responses of that card (a hash of the portal's account
/// token, never the token itself).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PortalCard {
    pub key: String,
    /// "Amazon Business American Express® Card"
    pub name: String,
    /// Last digits as the portal shows them, e.g. "12345".
    pub number: String,
}

/// Bodies grouped by card key, in original capture order. Unknown ownership
/// can be resolved to a single card only, never to an arbitrary Visa card.
fn group_by_card(
    bodies: &[String],
    keys: &[String],
    allow_unkeyed: bool,
    visa: bool,
) -> Vec<(String, Vec<String>)> {
    let first = keys
        .iter()
        .take(bodies.len())
        .map(|k| k.trim())
        .find(|k| !k.is_empty())
        .unwrap_or("");
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut order: Vec<usize> = (0..bodies.len()).collect();
    if !visa {
        // Other portals have historically preferred keyed responses.
        order.sort_by_key(|&i| keys.get(i).is_none_or(|k| k.trim().is_empty()));
    }
    for i in order {
        let b = &bodies[i];
        let k = keys.get(i).map(|k| k.trim()).unwrap_or("");
        let k = if k.is_empty() {
            if !allow_unkeyed {
                continue;
            }
            first
        } else {
            k
        };
        match groups.iter_mut().find(|(g, _)| g == k) {
            Some((_, v)) => v.push(b.clone()),
            None => groups.push((k.to_string(), vec![b.clone()])),
        }
    }
    groups
}

/// The capture of one card.
struct CardCapture {
    key: String,
    posted: Vec<Parsed>,
    pending: Vec<Parsed>,
    balance: Option<i64>,
    credit: CardCredit,
}

/// Bookings, pending charges and balance per card; only cards with any of them.
fn parse_cards(bodies: &[String], keys: &[String], kind: ConnectorKind) -> Vec<CardCapture> {
    parse_cards_with_ownership(bodies, keys, kind, true, false)
}

fn parse_cards_with_ownership(
    bodies: &[String],
    keys: &[String],
    kind: ConnectorKind,
    allow_unkeyed: bool,
    verified_empty_visa: bool,
) -> Vec<CardCapture> {
    group_by_card(
        bodies,
        keys,
        allow_unkeyed,
        kind == ConnectorKind::AmazonVisa,
    )
    .into_iter()
    .filter_map(|(key, group)| {
        let c = parse_capture(&group, kind);
        if !c.posted.is_empty()
            || !c.pending.is_empty()
            || c.balance.is_some()
            || (verified_empty_visa && visa_empty_terminal_list(&group))
        {
            Some(CardCapture {
                key,
                posted: c.posted,
                pending: c.pending,
                balance: c.balance.map(|(_, b)| b),
                credit: c.credit,
            })
        } else {
            None
        }
    })
    .collect()
}

/// A verified maximum/initial history may contain no rows at all. Require
/// an actual terminal list in the import buffer, not merely an empty parse.
/// The continuation may omit the single-card flag which the first page supplied.
fn visa_empty_terminal_list(bodies: &[String]) -> bool {
    let mut single_card = false;
    let mut terminal = false;
    for body in bodies {
        let Ok(v) = serde_json::from_str::<Value>(body) else {
            continue;
        };
        let Some(rows) = v.get("elements").and_then(Value::as_array) else {
            continue;
        };
        let Some(metadata) = v.get("metadata").and_then(Value::as_object) else {
            continue;
        };
        match v.get("hasMultipleCards") {
            Some(Value::Bool(false)) => single_card = true,
            None => {}
            _ => return false,
        }
        terminal |= rows.is_empty()
            && metadata.get("hasPendingRecords").and_then(Value::as_bool) == Some(false)
            && match metadata.get("nextCursor") {
                None | Some(Value::Null) => true,
                Some(Value::String(cursor)) => cursor.is_empty(),
                _ => false,
            };
    }
    single_card && terminal
}

/// An account this login already has (earlier portal syncs, MoneyMoney import).
struct StoredCard {
    account_ref: String,
    /// Digits of its account / card number.
    digits: String,
    /// External ids of its bookings.
    ids: std::collections::HashSet<String>,
}

/// One account per card. A card goes to the stored account with the same last
/// card digits, else to the one holding its bookings; nothing is imported
/// twice. Several cards: the ones new to this login wait for the account
/// selection.
fn cards_fetch(
    base_ref: &str,
    name: &str,
    cards: Vec<CardCapture>,
    labels: &[PortalCard],
    stored: &[StoredCard],
    visa: bool,
) -> FetchResult {
    let label = |key: &str| labels.iter().find(|c| c.key == key);
    let mut target: Vec<Option<String>> = vec![None; cards.len()];
    let mut used = std::collections::HashSet::new();
    // 1. an already stored keyed account (including a balance-only capture).
    if visa {
        for (i, c) in cards.iter().enumerate() {
            let key_ref = format!("{base_ref}-{}", c.key);
            if target[i].is_none()
                && !used.contains(&key_ref)
                && stored.iter().any(|s| s.account_ref == key_ref)
            {
                used.insert(key_ref.clone());
                target[i] = Some(key_ref);
            }
        }
    }
    // 2. same card number
    for (i, c) in cards.iter().enumerate() {
        if target[i].is_some() {
            continue;
        }
        let number: String = label(&c.key)
            .map(|l| l.number.chars().filter(char::is_ascii_digit).collect())
            .unwrap_or_default();
        if number.len() < 4 {
            continue;
        }
        if let Some(s) = stored
            .iter()
            .find(|s| !used.contains(&s.account_ref) && s.digits.ends_with(&number))
            .filter(|_| {
                !visa
                    || stored
                        .iter()
                        .filter(|s| s.digits.ends_with(&number))
                        .count()
                        == 1
            })
        {
            used.insert(s.account_ref.clone());
            target[i] = Some(s.account_ref.clone());
        }
    }
    // 3. the account that holds the card's bookings
    for (i, c) in cards.iter().enumerate() {
        if target[i].is_some() {
            continue;
        }
        let overlap = |s: &StoredCard| {
            c.posted
                .iter()
                .chain(c.pending.iter().filter(|_| visa))
                .filter(|p| {
                    p.id.as_ref().is_some_and(|id| {
                        s.ids.contains(&format!("id:{id}"))
                            || (visa && s.ids.contains(&format!("{HOLD_PREFIX}id:{id}")))
                    })
                })
                .count()
        };
        if let Some(s) = stored
            .iter()
            .filter(|s| !used.contains(&s.account_ref))
            .max_by_key(|s| overlap(s))
            .filter(|s| overlap(s) > 0)
            .filter(|s| {
                !visa
                    || stored
                        .iter()
                        .filter(|other| overlap(other) == overlap(s))
                        .count()
                        == 1
            })
        {
            used.insert(s.account_ref.clone());
            target[i] = Some(s.account_ref.clone());
        }
    }
    // 4. the login's own account: for the first card left, unless other accounts
    //    of this login are there that it may belong to
    let base_free = !used.contains(base_ref)
        && (cards.len() == 1
            || stored.is_empty()
            || stored.iter().any(|s| s.account_ref == base_ref));
    let ambiguous_visa = visa && (cards.len() > 1 || labels.len() > 1 || stored.len() > 1);
    if base_free
        && (!ambiguous_visa || stored.is_empty())
        && let Some(t) = target.iter_mut().find(|t| t.is_none())
    {
        *t = Some(base_ref.to_string());
    }
    let adjust_balances = cards.iter().all(|c| c.balance.is_none());
    let mut out = FetchResult {
        adjust_balances,
        confirm_new_accounts: cards.len() > 1 || ambiguous_visa,
        ..Default::default()
    };
    for (i, (c, t)) in cards.into_iter().zip(target).enumerate() {
        let l = label(&c.key);
        let number = l.map(|l| l.number.trim()).unwrap_or_default();
        let account_ref = t.unwrap_or_else(|| format!("{base_ref}-{}", c.key));
        // stored accounts keep their name; this one is for new ones
        let account_name = l
            .map(|l| l.name.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| {
                if i == 0 {
                    name.to_string()
                } else {
                    format!("{name} {}", i + 1)
                }
            });
        // A balance the portal reported, even 0 (statement paid), replaces the
        // stored one; a card without one keeps it.
        if c.balance.is_some() {
            out.balances_reported.push(account_ref.clone());
        }
        let (account, transactions) = card_account(
            &account_ref,
            &account_name,
            number,
            c.posted,
            c.pending,
            c.balance,
            visa,
        );
        c.credit.add_to(&mut out, &account_ref);
        out.accounts.push(account);
        out.transactions.extend(transactions);
    }
    out
}

/// Links and import identities must not disappear along with an erroneous copy.
const VISA_NO_LINKED_WORK: &str = "
    AND t.import_fp = ''
    AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
    AND NOT EXISTS (SELECT 1 FROM booking_documents d WHERE d.booking_id = t.id)
    AND NOT EXISTS (SELECT 1 FROM document_links l
                     WHERE l.booking_id = t.id AND l.deleted_ms IS NULL)
    AND NOT EXISTS (SELECT 1 FROM loan_links l WHERE l.transaction_id = t.id)
    AND NOT EXISTS (SELECT 1 FROM refund_links r
                     WHERE r.deleted_ms IS NULL
                       AND (r.refund_id = t.id OR r.original_id = t.id
                         OR r.moved_from_refund_id = t.id OR r.moved_from_original_id = t.id))
    AND NOT EXISTS (SELECT 1 FROM security_transactions s WHERE s.cash_transaction_id = t.id)";

/// Reclassifying an old booked authorization cannot yet hand over its tags.
const VISA_NO_TAGS: &str =
    "AND NOT EXISTS (SELECT 1 FROM transaction_tags g WHERE g.transaction_id = t.id)";

/// t is the copy to retire, h the survivor. Stamps alone are not user work:
/// equal values can share their stamps, and booking edits can be reconciled.
/// Independent, conflicting values and linked work still protect a copy.
const VISA_COMPATIBLE_EDITS: &str = "
    AND t.currency = h.currency
    AND t.counterparty_iban = h.counterparty_iban
    AND (t.salary_flag IS NULL OR h.salary_flag IS NULL OR t.salary_flag = h.salary_flag)
    AND (t.note = h.note OR (trim(t.note) = '' AND t.note_ms <= h.note_ms)
                         OR (trim(h.note) = '' AND h.note_ms <= t.note_ms))
    AND (t.category_source != 'manual' OR h.category_source != 'manual'
         OR t.category_id IS h.category_id)
    AND (t.category_source != 'manual' OR h.category_source = 'manual'
         OR h.category_ms <= t.category_ms)
    AND (t.category_source != 'manual' OR t.category_ms > 0
         OR (h.category_source = 'manual' AND t.category_id IS h.category_id))
    AND (h.category_source != 'manual' OR t.category_source = 'manual'
         OR t.category_ms <= h.category_ms)
    AND (t.text_ms = 0 OR h.text_ms = 0
         OR (t.counterparty = h.counterparty AND t.purpose = h.purpose))
    AND (t.splits_ms <= h.splits_ms OR NOT EXISTS
         (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = h.id))";

const VISA_COMPATIBLE_TAG_STAMPS: &str = "
    (t.tags_ms <= h.tags_ms OR NOT EXISTS
         (SELECT 1 FROM transaction_tags g WHERE g.transaction_id = h.id))";

/// Use the vault's existing stamped-field merge, not a second rule for user edits.
/// An empty tag set keeps its old stamp behavior; a nonempty one is handed over
/// after the posting's rules, not stamped as an empty set here.
fn fold_visa_copy(db: &rusqlite::Connection, from: i64, to: i64) -> Result<(), CoreError> {
    crate::sync_merge::fold_booking_edits(db, to, from)?;
    db.execute(
        "UPDATE transactions AS h SET
            salary_flag = COALESCE(h.salary_flag, t.salary_flag),
            date_ms = MAX(h.date_ms, t.date_ms),
            amount_ms = MAX(h.amount_ms, t.amount_ms),
            splits_ms = MAX(h.splits_ms, t.splits_ms),
            tags_ms = CASE WHEN EXISTS (
                SELECT 1 FROM transaction_tags g WHERE g.transaction_id = t.id)
                THEN h.tags_ms ELSE MAX(h.tags_ms, t.tags_ms) END
          FROM transactions t WHERE t.id = ?1 AND h.id = ?2",
        params![from, to],
    )?;
    Ok(())
}

/// Correct a formerly booked authorization without changing its sync identity:
/// create a hold and keep the original ID as a reversible tombstone. Only
/// accounts actually accepted by persistence are eligible.
pub(crate) fn prepare_amazon_visa_import(
    db: &rusqlite::Connection,
    account_ids: &HashMap<String, i64>,
    fetch: &FetchResult,
) -> Result<(), CoreError> {
    // Same copy mechanism as convert_legacy_copies; the existing ID keeps its
    // own sync tombstone. Do not copy the withdrawal marker to the new hold.
    let cols: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_info('transactions')")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|c| {
            ![
                "id",
                "external_id",
                "booking_text",
                "deleted_ms",
                "advanzia_hold_ms",
                "restored_ms",
            ]
            .contains(&c.as_str())
        })
        .collect();
    let list = cols.join(", ");
    let mut copy = db.prepare_cached(&format!(
        "INSERT INTO transactions(external_id, booking_text, {list})
          SELECT ?2, ?3, {list} FROM transactions t
          WHERE t.id = ?1 AND t.deleted_ms IS NULL {VISA_NO_LINKED_WORK} {VISA_NO_TAGS}
            AND NOT EXISTS (SELECT 1 FROM transactions h
                WHERE h.account_id = t.account_id AND h.external_id = ?2)"
    ))?;
    let mut old_row = db.prepare_cached(
        "SELECT id FROM transactions
          WHERE account_id = ?1 AND external_id = ?2
            AND booking_date = ?3 AND value_date = ?4 AND amount_cents = ?5 AND currency = ?6
            AND (deleted_ms IS NULL OR (advanzia_hold_ms < 0 AND deleted_ms = -advanzia_hold_ms))",
    )?;
    let mut pair = db.prepare_cached(&format!(
        "SELECT h.id, t.deleted_ms IS NOT NULL FROM transactions t
          JOIN transactions h ON h.account_id = t.account_id
                AND h.external_id = ?2 AND h.deleted_ms IS NULL
          WHERE t.id = ?1
            AND t.booking_date = h.booking_date AND t.value_date = h.value_date
            AND t.amount_cents = h.amount_cents
            {VISA_NO_LINKED_WORK} {VISA_NO_TAGS}
            {VISA_COMPATIBLE_EDITS} AND {VISA_COMPATIBLE_TAG_STAMPS}"
    ))?;
    let ids: std::collections::HashSet<(&str, &str)> = fetch
        .transactions
        .iter()
        .map(|t| (t.account_ref.as_str(), t.external_id.as_str()))
        .collect();
    let now = crate::dates::now_ms();
    for t in &fetch.transactions {
        let Some(&account_id) = account_ids.get(&t.account_ref) else {
            continue;
        };
        if let Some(old_id) = t.external_id.strip_prefix(HOLD_PREFIX)
            && old_id.strip_prefix("id:").is_some_and(|id| !id.is_empty())
            && !ids.contains(&(t.account_ref.as_str(), old_id))
            && let Some(old) = old_row
                .query_row(
                    params![
                        account_id,
                        old_id,
                        t.booking_date,
                        t.value_date,
                        t.amount_cents,
                        t.currency
                    ],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
        {
            copy.execute(params![old, t.external_id, t.booking_text])?;
            let found: Option<(i64, bool)> = pair
                .query_row(params![old, t.external_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            if let Some((hold, withdrawn)) = found {
                fold_visa_copy(db, old, hold)?;
                if !withdrawn {
                    crate::sync_merge::withdraw_booking(db, old, now)?;
                }
            }
        }
    }
    Ok(())
}

/// Settle only a hold whose exact ID the bank now reports as posted. Run after
/// ordinary persistence created/restored the booking, but in the same transaction.
/// A changed bank amount/date is normal; conflicting manual edits or linked work
/// are not silently retired. A simultaneously reported authorization stays open.
/// Returns (hold, posting) pairs for the existing tag hand-over after rules.
pub(crate) fn settle_amazon_visa_holds(
    db: &rusqlite::Connection,
    account_ids: &HashMap<String, i64>,
    fetch: &FetchResult,
) -> Result<Vec<(i64, i64)>, CoreError> {
    let no_linked_work_or_tags = format!("{VISA_NO_LINKED_WORK} {VISA_NO_TAGS}");
    let posted_no_linked_work = no_linked_work_or_tags.replace("t.", "h.");
    // Empty history from a removed split is not linked work; nonempty tag history
    // cannot yet be handed over to the posting and must remain protected.
    let mut posted_pair = db.prepare_cached(&format!(
        "SELECT h.id, t.id FROM transactions t
          JOIN transactions h ON h.account_id = t.account_id
            AND h.external_id = ?2 AND h.deleted_ms IS NULL
          WHERE t.account_id = ?1 AND t.external_id = ?3 AND t.deleted_ms IS NULL
            AND t.currency = ?4 AND h.currency = ?4
            AND (t.amount_ms = 0 OR t.amount_cents = ?5)
            AND (h.amount_ms = 0 OR h.amount_cents = ?5)
            AND (t.date_ms = 0 OR (t.booking_date = ?6 AND t.value_date = ?7))
            AND (h.date_ms = 0 OR (h.booking_date = ?6 AND h.value_date = ?7))
            AND ((h.amount_cents = ?5 AND h.booking_date = ?6 AND h.value_date = ?7)
                 OR (1 = 1 {posted_no_linked_work}))
            {VISA_NO_LINKED_WORK} {VISA_COMPATIBLE_EDITS}
            AND ({VISA_COMPATIBLE_TAG_STAMPS} OR EXISTS (
                SELECT 1 FROM transaction_tags g WHERE g.transaction_id = t.id))
            AND NOT EXISTS (SELECT 1 FROM hidden_part_tags g WHERE g.transaction_id = t.id
                            AND g.tag_uuids != '[]')"
    ))?;
    let ids: std::collections::HashSet<(&str, &str)> = fetch
        .transactions
        .iter()
        .map(|t| (t.account_ref.as_str(), t.external_id.as_str()))
        .collect();
    let mut settled = Vec::new();
    for t in &fetch.transactions {
        let Some(&account_id) = account_ids.get(&t.account_ref) else {
            continue;
        };
        if t.external_id
            .strip_prefix("id:")
            .is_some_and(|id| !id.is_empty())
        {
            let hold_id = format!("{HOLD_PREFIX}{}", t.external_id);
            if ids.contains(&(t.account_ref.as_str(), hold_id.as_str())) {
                continue;
            }
            let found: Option<(i64, i64)> = posted_pair
                .query_row(
                    params![
                        account_id,
                        t.external_id,
                        hold_id,
                        t.currency,
                        t.amount_cents,
                        t.booking_date,
                        t.value_date
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((posted, hold)) = found {
                // Both manual values, if any, already agree with the bank.
                db.execute(
                    "UPDATE transactions SET
                        amount_cents = CASE WHEN amount_ms = 0 THEN ?2 ELSE amount_cents END,
                        booking_date = CASE WHEN date_ms = 0 THEN ?3 ELSE booking_date END,
                        value_date = CASE WHEN date_ms = 0 THEN ?4 ELSE value_date END
                      WHERE id = ?1",
                    params![posted, t.amount_cents, t.booking_date, t.value_date],
                )?;
                fold_visa_copy(db, hold, posted)?;
                crate::sync_merge::soft_delete_booking(db, hold)?;
                settled.push((hold, posted));
            }
        }
    }
    Ok(settled)
}

/// SQL condition for the open holds of an account (`t` = transactions). Amex syncs
/// before #629 stored pending charges as regular bookings (`id:P…`): they are
/// treated like holds, under the hold id they would have today.
fn hold_sql(legacy: bool) -> &'static str {
    if legacy {
        "(t.external_id LIKE 'pending-hold-portal-%' OR t.external_id LIKE 'id:P%')"
    } else {
        "t.external_id LIKE 'pending-hold-portal-%'"
    }
}

/// Settles holds whose posted booking has arrived: same amount, posted from
/// [`SETTLE_DAYS_BEFORE`] days before to [`SETTLE_DAYS_AFTER`] days after the charge,
/// stored after the hold, each posted booking settles one hold. Category, note and
/// check mark go to the posted booking when it has none, tags are added; the hold is deleted (syncs).
/// A pre-#629 copy of a charge that is a hold again merges into that hold.
/// Holds with splits or documents stay (user work). Returns the number settled.
pub(crate) fn resolve_holds(
    db: &rusqlite::Connection,
    account_id: i64,
    legacy: bool,
) -> Result<u32, CoreError> {
    let mut settled = 0u32;
    if legacy {
        let pairs: Vec<(i64, i64)> = {
            let mut q = db.prepare(
                "SELECT c.id, h.id FROM transactions c JOIN transactions h
                    ON h.account_id = c.account_id AND h.deleted_ms IS NULL
                   AND h.external_id = 'pending-hold-portal-' || c.external_id
                 WHERE c.account_id = ?1 AND c.deleted_ms IS NULL AND c.external_id LIKE 'id:P%'
                   -- a copy with a linked receipt (#590) stays: the hand-over
                   -- deletes the copy and would leave the receipt on it
                   AND NOT EXISTS (SELECT 1 FROM document_links l
                                    WHERE l.booking_id = c.id AND l.deleted_ms IS NULL)",
            )?;
            let rows = q.query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for (copy, hold) in pairs {
            hand_over(db, copy, hold)?;
            settled += 1;
        }
    }
    let holds: Vec<(i64, String, i64, String)> = {
        let mut q = db.prepare(&format!(
            "SELECT t.id, t.booking_date, t.amount_cents, t.counterparty FROM transactions t
              WHERE t.account_id = ?1 AND t.deleted_ms IS NULL AND {}
                AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
                AND NOT EXISTS (SELECT 1 FROM booking_documents d WHERE d.booking_id = t.id)
                AND NOT EXISTS (SELECT 1 FROM document_links l
                                 WHERE l.booking_id = t.id AND l.deleted_ms IS NULL)
              ORDER BY t.booking_date, t.id",
            hold_sql(legacy)
        ))?;
        let rows = q.query_map([account_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        rows.collect::<Result<_, _>>()?
    };
    // (posted id, amount, counterparty) stored after `hold` within the settle window
    let candidates = |hold: i64, date: &str| -> Result<Vec<(i64, i64, String)>, CoreError> {
        let mut q = db.prepare(
            "SELECT p.id, p.amount_cents, p.counterparty FROM transactions p
              WHERE p.account_id = ?1 AND p.deleted_ms IS NULL AND p.id > ?2
                AND p.external_id NOT LIKE 'pending-%' AND p.external_id NOT LIKE 'id:P%'
                AND p.booking_date BETWEEN date(?3, ?4) AND date(?3, ?5)
              ORDER BY abs(julianday(p.booking_date) - julianday(?3)), p.id",
        )?;
        let rows = q.query_map(
            params![
                account_id,
                hold,
                date,
                format!("-{SETTLE_DAYS_BEFORE} days"),
                format!("+{SETTLE_DAYS_AFTER} days")
            ],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    let mut used = std::collections::HashSet::new();
    let mut open = Vec::new();
    // 1. the same amount (closest date first), so exact matches claim their posting first
    for (hold, date, cents, text) in holds {
        let posted = candidates(hold, &date)?
            .into_iter()
            .find(|(p, c, _)| *c == cents && !used.contains(p));
        match posted {
            Some((p, _, _)) => {
                used.insert(p);
                hand_over(db, hold, p)?;
                settled += 1;
            }
            None => open.push((hold, date, cents, text)),
        }
    }
    // 2. a pre-authorisation settled lower (hotel, fuel): same merchant, smaller or equal
    //    amount of the same sign, and only when exactly one posting fits
    for (hold, date, cents, text) in open {
        let Some(key) = merchant_key(&text) else {
            continue;
        };
        let fits: Vec<i64> = candidates(hold, &date)?
            .into_iter()
            .filter(|(p, c, t)| {
                !used.contains(p)
                    && c.signum() == cents.signum()
                    && c.abs() <= cents.abs()
                    && merchant_key(t).as_deref() == Some(key.as_str())
            })
            .map(|(p, _, _)| p)
            .collect();
        if let [p] = fits[..] {
            used.insert(p);
            hand_over(db, hold, p)?;
            settled += 1;
        }
    }
    if legacy {
        convert_legacy_copies(db, account_id)?;
    }
    Ok(settled)
}

/// Pre-#629 copies (`id:P…`) still open after settling become regular holds, so they
/// are shown as pending ("vorgemerkt"). The id is not changed in place (the iCloud
/// merge would bring the old row back): the row is copied under its hold id with all
/// its data and the old row is deleted (tombstone). A copy whose hold id is taken
/// (a discarded hold) is deleted. Copies with splits or documents stay.
fn convert_legacy_copies(db: &rusqlite::Connection, account_id: i64) -> Result<u32, CoreError> {
    let cols: Vec<String> = {
        let mut q = db.prepare("SELECT name FROM pragma_table_info('transactions')")?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|c| !["id", "external_id", "booking_text", "deleted_ms"].contains(&c.as_str()))
            .collect()
    };
    let list = cols.join(", ");
    let copy_sql = format!(
        "INSERT OR IGNORE INTO transactions(external_id, booking_text, {list})
         SELECT '{HOLD_PREFIX}' || external_id, 'Kartenumsatz (vorgemerkt)', {list}
           FROM transactions WHERE id = ?1"
    );
    let copies: Vec<i64> = {
        let mut q = db.prepare(
            "SELECT t.id FROM transactions t
              WHERE t.account_id = ?1 AND t.deleted_ms IS NULL AND t.external_id LIKE 'id:P%'
                AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
                AND NOT EXISTS (SELECT 1 FROM booking_documents d WHERE d.booking_id = t.id)
                AND NOT EXISTS (SELECT 1 FROM document_links l
                                 WHERE l.booking_id = t.id AND l.deleted_ms IS NULL)",
        )?;
        let rows = q.query_map([account_id], |r| r.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for id in &copies {
        db.execute(&copy_sql, [id])?;
        // only a live copy takes the links: a deleted hold that already owns the id (the insert
        // was ignored) never does; then the links stay on the converted row, inactive with it
        let survivor: Option<i64> = rusqlite::OptionalExtension::optional(db.query_row(
            "SELECT c.id FROM transactions c JOIN transactions old
                ON c.account_id=old.account_id AND c.external_id=?2 || old.external_id
               AND c.deleted_ms IS NULL
             WHERE old.id=?1",
            params![id, HOLD_PREFIX],
            |r| r.get(0),
        ))?;
        if let Some(survivor) = survivor {
            crate::refunds::move_booking(db, *id, survivor)?;
            crate::tags::copy_tags(db, *id, survivor)?; // `tags_ms` came with the row
        }
        // the row under the hold id, just made or there before
        let under_hold_id: Option<i64> = db
            .query_row(
                // includes soft-deleted rows: a discarded hold holds the id
                "SELECT h.id FROM transactions c JOIN transactions h
                    ON h.account_id = c.account_id AND h.external_id = ?2 || c.external_id
                  WHERE c.id = ?1",
                params![id, HOLD_PREFIX],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(to) = under_hold_id {
            crate::document_links::hand_over(db, *id, to)?;
        }
        crate::sync_merge::soft_delete_booking(db, *id)?;
    }
    Ok(copies.len() as u32)
}

/// First word of a card counterparty, lower case, letters and digits only
/// ("ARAL PAYBACK PAY  BOCHUM" -> "aral"); `None` when shorter than 3 characters.
fn merchant_key(text: &str) -> Option<String> {
    let word: String = text
        .split_whitespace()
        .next()?
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    (word.chars().count() >= 3).then_some(word)
}

/// The Amex booking reference in an imported purpose ("… EREF: AT2625100450…").
fn eref_of(purpose: &str) -> Option<&str> {
    let rest = &purpose[purpose.find("EREF: ")? + "EREF: ".len()..];
    let r = rest.split(|c: char| c.is_whitespace() || c == ',').next()?;
    (r.len() >= 10 && r.chars().all(|c| c.is_ascii_alphanumeric())).then_some(r)
}

/// Amex (#871): the database import brings a split booking over as its parts, each a
/// booking of its own carrying the Amex reference (`EREF: <ref>`). The portal then
/// delivers the whole booking (`id:<ref>---…`), which matches no single part. When at
/// least two imported parts carry the reference of exactly one portal booking and add
/// up to it exactly, the portal booking becomes a split booking (`transaction_splits`:
/// the parts' categories, amounts and notes; tags carried over; checked when all parts
/// were) and the parts are deleted (tombstones, iCloud-safe). Its own category and its
/// loan link go, also ones set by hand: a split booking is shown by its parts (#1662).
/// Parts with splits or documents and parts that don't add up stay as they are,
/// and so does a whole group with a linked receipt (#590) on one of its parts:
/// the others could add up by chance without it.
/// Idempotent; returns the number of merged bookings.
pub(crate) fn merge_imported_split_parts(
    db: &rusqlite::Connection,
    account_id: i64,
) -> Result<u32, CoreError> {
    // (id, amount, category, note, checked) of imported parts, by reference
    let mut by_ref: std::collections::BTreeMap<String, Vec<ImportedPart>> = Default::default();
    // asked on its own: a part left out below still protects its group
    let receipted: std::collections::HashSet<String> = db
        .prepare(
            "SELECT t.purpose FROM document_links l JOIN transactions t ON t.id = l.booking_id
              WHERE t.account_id = ?1 AND t.deleted_ms IS NULL AND l.deleted_ms IS NULL
                AND t.external_id LIKE 'mm-%'",
        )?
        .query_map([account_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .iter()
        .filter_map(|purpose| eref_of(purpose).map(str::to_string))
        .collect();
    {
        let mut q = db.prepare(
            "SELECT t.id, t.purpose, t.amount_cents, t.category_id, t.note, t.checked FROM transactions t
              WHERE t.account_id = ?1 AND t.deleted_ms IS NULL AND t.external_id LIKE 'mm-%'
                AND t.purpose LIKE '%EREF: %'
                AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
                AND NOT EXISTS (SELECT 1 FROM booking_documents d WHERE d.booking_id = t.id)
              ORDER BY t.id",
        )?;
        let rows = q.query_map([account_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, bool>(5)?,
            ))
        })?;
        for row in rows {
            let (id, purpose, cents, cat, note, checked) = row?;
            if let Some(r) = eref_of(&purpose) {
                by_ref
                    .entry(r.to_string())
                    .or_default()
                    .push((id, cents, cat, note, checked));
            }
        }
    }
    let mut merged = 0u32;
    for (reference, parts) in by_ref {
        if receipted.contains(&reference) || parts.len() < 2 || parts.iter().any(|p| p.1 == 0) {
            continue;
        }
        // the portal booking with this reference (exactly one, not split yet)
        let bank: Vec<(i64, i64, bool)> = {
            let mut q = db.prepare(
                "SELECT t.id, t.amount_cents, t.checked FROM transactions t
                  WHERE t.account_id = ?1 AND t.deleted_ms IS NULL AND substr(t.external_id, 1, ?3) = ?2
                    AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)",
            )?;
            let prefix = format!("id:{reference}---");
            let rows = q.query_map(params![account_id, prefix, prefix.len() as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
            rows.collect::<Result<_, _>>()?
        };
        let [(bank_id, bank_cents, bank_checked)] = bank[..] else {
            continue;
        };
        if parts.iter().map(|p| p.1).sum::<i64>() != bank_cents {
            continue;
        }
        fold_imported_parts(db, bank_id, bank_cents, bank_checked, &parts)?;
        merged += 1;
    }
    Ok(merged)
}

/// An imported booking that was a part of a split booking: (id, amount, category, note,
/// checked).
pub(crate) type ImportedPart = (i64, i64, Option<i64>, String, bool);

/// Turns `parts`, imported bookings that add up to `bank_cents`, into the splits of the
/// booking `bank_id` (#871, #877): the parts' categories, amounts and notes, tags, refund
/// links and receipts carried over, checked when all parts were. The parts are deleted
/// (tombstones, iCloud-safe). The booking's own category and loan link go: a split booking
/// is shown by its parts (#1662). The caller checks that the parts add up.
pub(crate) fn fold_imported_parts(
    db: &rusqlite::Connection,
    bank_id: i64,
    bank_cents: i64,
    bank_checked: bool,
    parts: &[ImportedPart],
) -> Result<(), CoreError> {
    let lines: Vec<_> = parts
        .iter()
        .map(
            |(_, cents, cat, note, _)| crate::models::TransactionSplitInput {
                uuid: None,
                category_id: *cat,
                amount_cents: *cents,
                note: note.clone(),
            },
        )
        .collect();
    crate::planning::store_splits(db, bank_id, &lines)?;
    // Same import on two devices -> same part UUIDs (CodeRabbit #1853): derive each part's
    // identity from the portal booking and the imported part it came from. A UUID already
    // taken keeps the random one.
    let bank_key = crate::sync_merge::booking_key(db, bank_id)?;
    let stored: Vec<String> = db
        .prepare_cached(
            "SELECT uuid FROM transaction_splits WHERE transaction_id=?1 ORDER BY position,id",
        )?
        .query_map([bank_id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for (part, uuid) in parts.iter().zip(&stored) {
        let source = crate::sync_merge::booking_key(db, part.0)?;
        let identity = serde_json::to_vec(&("girocrab.import-part.v1", &bank_key, source))
            .expect("import part identity");
        let stable = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, &identity).to_string();
        if db.execute(
            "UPDATE OR IGNORE transaction_splits SET uuid=?2 WHERE transaction_id=?1 AND uuid=?3",
            params![bank_id, stable, uuid],
        )? > 0
        {
            crate::tags::rename_part(db, bank_id, uuid, &stable)?;
        }
    }
    let uuids = db
        .prepare_cached(
            "SELECT uuid FROM transaction_splits WHERE transaction_id=?1 ORDER BY position,id",
        )?
        .query_map([bank_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    // each imported booking's tags go to the part it became (#2773)
    let mut tagged = 0;
    for (part, uuid) in parts.iter().zip(&uuids) {
        tagged += db.execute(
            "INSERT OR IGNORE INTO transaction_tags(transaction_id, part_uuid, tag_id)
             SELECT DISTINCT ?1, ?2, tag_id FROM transaction_tags WHERE transaction_id = ?3",
            params![bank_id, uuid, part.0],
        )?;
    }
    let mut endpoints: std::collections::HashMap<_, _> = parts
        .iter()
        .zip(uuids.iter())
        .map(|(part, uuid)| {
            (
                crate::refunds::Endpoint(part.0, String::new()),
                crate::refunds::Endpoint(bank_id, uuid.clone()),
            )
        })
        .collect();
    let matching: Vec<_> = lines
        .iter()
        .zip(uuids)
        .filter(|(line, _)| line.amount_cents == bank_cents)
        .map(|(_, uuid)| uuid)
        .collect();
    if let [uuid] = matching.as_slice() {
        endpoints.insert(
            crate::refunds::Endpoint(bank_id, String::new()),
            crate::refunds::Endpoint(bank_id, uuid.clone()),
        );
    }
    // only when a link names one of these bookings (no link-table scan otherwise)
    let touched = parts
        .iter()
        .map(|p| p.0)
        .chain([bank_id])
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let linked: bool = db.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM refund_links WHERE refund_id IN ({touched}) OR original_id IN ({touched}))"),
        [],
        |r| r.get(0),
    )?;
    if linked {
        crate::refunds::move_endpoints(db, &endpoints)?;
    }
    // the parts carry the categories: no category or loan link of its own, also one set by hand (#1662)
    crate::planning::enforce_split_rules_for(db, bank_id)?;
    if !bank_checked && parts.iter().all(|p| p.4) {
        write_checked(db, bank_id, true, EditStamp::Edit)?;
    }
    if tagged > 0 {
        crate::tags::stamp_tags(db, bank_id)?;
    }
    for (id, ..) in parts {
        crate::document_links::hand_over(db, *id, bank_id)?;
        crate::sync_merge::soft_delete_booking(db, *id)?;
    }
    Ok(())
}

/// Moves category, note and check mark from `from` to `to` where `to` has none,
/// except what the user cleared there, with the time it was entered (as in `copy_hold_entries`),
/// and adds the tags (`hand_over_hold_tags`),
/// then deletes `from` (tombstone, so other devices drop it too).
pub(crate) fn hand_over(db: &rusqlite::Connection, from: i64, to: i64) -> Result<(), CoreError> {
    let (source, target) = (Stored::read(db, from)?, Stored::read(db, to)?);
    if target.assignment == Assignment::None
        && !target.cleared_by_hand()
        && source.assignment != Assignment::None
    {
        let ms = source.ms.max(target.ms + 1);
        write_category(db, to, source.assignment, Stamp::Exactly(ms))?;
    }
    take_note_if_untouched(db, from, to, false)?;
    take_checked_if_untouched(db, from, to)?;
    crate::tags::hand_over_hold_tags(db, from, to)?;
    crate::refunds::move_booking(db, from, to)?;
    crate::document_links::hand_over(db, from, to)?;
    crate::sync_merge::soft_delete_booking(db, from)
}

impl Vault {
    pub(crate) fn portal_connection(
        &self,
        connection_id: i64,
    ) -> Result<(ConnectorKind, String), CoreError> {
        let db = self.db()?;
        let (kind, name): (String, String) = db
            .query_row(
                "SELECT connector, display_name FROM bank_connections WHERE id = ?1 AND deleted_ms IS NULL",
                [connection_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| CoreError::NotFound {
                what: trf("Bankverbindung {0}", &[&connection_id]),
            })?;
        let kind = ConnectorKind::from_str(&kind).ok_or_else(|| CoreError::InvalidInput {
            message: format!("unknown connector {kind}"),
        })?;
        Ok((kind, name))
    }

    /// The connection's card account, if it exists yet.
    fn portal_account(
        &self,
        kind: ConnectorKind,
        connection_id: i64,
    ) -> Result<Option<i64>, CoreError> {
        portal_base_account(&*self.db()?, kind, connection_id)
    }

    /// Accounts of a login with their card digits and booking ids.
    fn portal_stored_cards(&self, connection_id: i64) -> Result<Vec<StoredCard>, CoreError> {
        let db = self.db()?;
        let mut q = db.prepare(
            "SELECT id, external_ref, IFNULL(account_number, '') FROM accounts
              WHERE connection_id = ?1 AND deleted_ms IS NULL ORDER BY id",
        )?;
        let rows: Vec<(i64, String, String)> = q
            .query_map([connection_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        let mut ids_q = db.prepare("SELECT external_id FROM transactions WHERE account_id = ?1")?;
        rows.into_iter()
            .map(|(id, account_ref, number)| {
                let ids = ids_q
                    .query_map([id], |r| r.get::<_, String>(0))?
                    .collect::<Result<_, _>>()?;
                Ok(StoredCard {
                    account_ref,
                    digits: number.chars().filter(char::is_ascii_digit).collect(),
                    ids,
                })
            })
            .collect()
    }

    /// Settles the pending charges of the given accounts of a login (see [`resolve_holds`]).
    fn settle_holds(
        &self,
        kind: ConnectorKind,
        connection_id: i64,
        refs: &[String],
    ) -> Result<(), CoreError> {
        if kind == ConnectorKind::AmazonVisa {
            // Exact IDs were settled atomically by persistence.
            return Ok(());
        }
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let mut n = 0;
        for r in refs {
            let account: Option<i64> = tx
                .query_row(
                    "SELECT id FROM accounts WHERE connection_id = ?1 AND external_ref = ?2 AND deleted_ms IS NULL",
                    params![connection_id, r],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(a) = account {
                n += resolve_holds(&tx, a, kind == ConnectorKind::AmericanExpress)?;
            }
        }
        // a hold's category handed to a booking that is split (#1662)
        crate::planning::enforce_split_rules(&tx)?;
        tx.commit()?;
        if n > 0 {
            crate::depot_debug::log(&format!("portal import: settled {n} pending charge(s)"));
        }
        Ok(())
    }

    fn import_parsed(
        &self,
        run: &ImportRun<'_>,
        parsed: Vec<Parsed>,
        holds: Vec<Parsed>,
        balance: Option<i64>,
        listed_empty: bool,
        unkeyed_capture: bool,
        credit: CardCredit,
    ) -> Result<SyncSummary, CoreError> {
        let connection_id = run.connection_id;
        let (kind, name) = self.portal_connection(connection_id)?;
        // A live balance alone is worth storing (a card without bookings).
        let visa = kind == ConnectorKind::AmazonVisa;
        let balance_only = (visa || kind == ConnectorKind::Edenred) && balance.is_some();
        // Amex or verified unbounded Visa history: the portal's own list says there
        // is nothing in the period. A complete empty fetch, not an unreadable page.
        if parsed.is_empty()
            && !balance_only
            && !listed_empty
            && (holds.is_empty() || (!visa && balance.is_none()))
        {
            return Err(CoreError::InvalidInput {
                message: tr("Keine Umsätze erkannt.").into(),
            });
        }
        let reference = stored_account_ref(&*self.db()?, kind, connection_id)?;
        let mut fetch = fetch_into(&reference, &name, kind, parsed, holds, balance);
        credit.add_to(&mut fetch, &reference);
        let summary = run.store_portal(kind, fetch, unkeyed_capture)?;
        if kind != ConnectorKind::AmazonVisa
            && let Some(account) = self.portal_account(kind, connection_id)?
        {
            let db = self.db()?;
            let tx = db.unchecked_transaction()?;
            let n = resolve_holds(&tx, account, kind == ConnectorKind::AmericanExpress)?;
            let merged = if kind == ConnectorKind::AmericanExpress {
                merge_imported_split_parts(&tx, account)?
            } else {
                0
            };
            // a hold's category or a manual one next to the merged parts (#1662)
            crate::planning::enforce_split_rules(&tx)?;
            tx.commit()?;
            if n > 0 {
                crate::depot_debug::log(&format!("portal import: settled {n} pending charge(s)"));
            }
            if merged > 0 {
                crate::depot_debug::log(&format!(
                    "portal import: merged {merged} imported split booking(s)"
                ));
            }
        }
        Ok(summary)
    }

    /// Unlike a preview, a verified list with no postings still needs to
    /// check for stored holds before acknowledging the history request.
    fn portal_unlisted_holds(
        &self,
        connection_id: i64,
        json_bodies: &[String],
        verified: bool,
    ) -> Result<Vec<PortalHold>, CoreError> {
        let (kind, name) = self.portal_connection(connection_id)?;
        let c = parse_capture(json_bodies, kind);
        if !verified && c.posted.is_empty() {
            return Ok(Vec::new());
        }
        let listed = listed_portal_hold_ids(connection_id, &name, kind, c.pending);
        let db = self.db()?;
        let Some(account) = portal_hold_account(&db, kind, connection_id, verified)? else {
            if verified {
                return Err(CoreError::InvalidInput {
                    message: tr("Kartenzuordnung nicht eindeutig. Keine Daten übernommen.").into(),
                });
            }
            return Ok(Vec::new());
        };
        unlisted_portal_holds(&db, account, kind, &listed)
    }

    fn remember_visa_history(
        &self,
        connection_id: i64,
        target: &VisaPortalHistory,
    ) -> Result<Option<String>, CoreError> {
        use crate::connectors::history;
        let (kind, _) = self.portal_connection(connection_id)?;
        if kind != ConnectorKind::AmazonVisa {
            return Err(CoreError::InvalidInput {
                message: tr("Kartenzuordnung nicht eindeutig. Keine Daten übernommen.").into(),
            });
        }
        let bound = if !target.single_account {
            None
        } else if target.maximum {
            Some("max")
        } else if target.bootstrap() {
            Some("unverified")
        } else {
            target.since.as_deref()
        };
        let db = self.db()?;
        history::remember_visa_cutoff(
            &db,
            connection_id,
            bound,
            target.retry_marker.as_deref(),
            &target.session_id,
            (
                target.request.as_deref(),
                target.request_instance.as_deref(),
            ),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn import_visa_with_cutoff(
        &self,
        run: &ImportRun<'_>,
        json_bodies: Vec<String>,
        card_keys: Vec<String>,
        cards: Vec<PortalCard>,
        dom_rows_json: String,
        target: VisaPortalHistory,
        complete: bool,
    ) -> Result<VisaPortalImportResult, CoreError> {
        let connection_id = run.connection_id;
        let receipt = self.remember_visa_history(connection_id, &target)?;
        let check_holds = complete && receipt.is_some();
        let hold_bodies = check_holds.then(|| json_bodies.clone());
        let verified_empty_visa =
            check_holds && target.since.is_none() && (target.maximum || target.bootstrap());
        let summary = self.import_capture(
            run,
            json_bodies,
            card_keys,
            cards,
            dom_rows_json,
            verified_empty_visa,
        )?;
        let mut completion = None;
        let mut unlisted_holds = Vec::new();
        if summary.accounts_updated == 1
            && summary.warnings.is_empty()
            && summary.transactions_skipped_archived == 0
            && summary.new_accounts.is_empty()
            && let (Some(receipt), Some(bodies)) = (receipt, hold_bodies)
        {
            // The import is committed, but its retry marker remains durable
            // until the browser has finished checking for later bookings.
            let prepared = self
                .portal_connection(connection_id)
                .and_then(|(kind, name)| {
                    let listed = listed_portal_hold_ids(
                        connection_id,
                        &name,
                        kind,
                        parse_capture(&bodies, kind).pending,
                    );
                    let db = self.db()?;
                    let Some(account) = sole_visa_account(&db, connection_id)? else {
                        return Ok((None, Vec::new()));
                    };
                    if target.known_account.is_some_and(|id| id != account.0) {
                        return Ok((None, Vec::new()));
                    }
                    let holds = unlisted_portal_holds(&db, account.0, kind, &listed)?;
                    if !holds.is_empty() {
                        return Ok((None, holds));
                    }
                    Ok((
                        Some(VisaPortalCompletion {
                            receipt,
                            account_id: account.0,
                            account_created_ms: account.1,
                            listed_holds: listed.into_iter().collect(),
                            log_id: None,
                        }),
                        Vec::new(),
                    ))
                });
            match prepared {
                Ok((ready, holds)) => {
                    completion = ready;
                    unlisted_holds = holds;
                }
                Err(_) => crate::depot_debug::log("portal: Visa history not ready"),
            }
        }
        Ok(VisaPortalImportResult {
            summary,
            completion,
            unlisted_holds,
        })
    }
}

/// IDs of charges that were actually listed as pending in this capture.
fn listed_portal_hold_ids(
    connection_id: i64,
    name: &str,
    kind: ConnectorKind,
    pending: Vec<Parsed>,
) -> HashSet<String> {
    to_fetch(connection_id, name, kind, Vec::new(), pending, Some(0))
        .transactions
        .into_iter()
        .map(|t| t.external_id)
        .collect()
}

fn unlisted_portal_holds(
    db: &rusqlite::Connection,
    account: i64,
    kind: ConnectorKind,
    listed: &HashSet<String>,
) -> Result<Vec<PortalHold>, CoreError> {
    let mut q = db.prepare(&format!(
        "SELECT t.id, t.external_id, t.booking_date, t.amount_cents, t.counterparty FROM transactions t
          WHERE t.account_id = ?1 AND t.deleted_ms IS NULL AND {}
          ORDER BY t.booking_date, t.id",
        hold_sql(kind == ConnectorKind::AmericanExpress)
    ))?;
    let rows = q.query_map([account], |r| {
        Ok((
            r.get::<_, String>(1)?,
            PortalHold {
                id: r.get(0)?,
                booking_date: r.get(2)?,
                amount_cents: r.get(3)?,
                counterparty: r.get(4)?,
            },
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (ext, hold) = row?;
        let key = if ext.starts_with(HOLD_PREFIX) {
            ext
        } else {
            format!("{HOLD_PREFIX}{ext}")
        };
        if !listed.contains(&key) {
            out.push(hold);
        }
    }
    Ok(out)
}

/// Snapshot of the requested Visa portal period, before any bookings are imported.
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VisaPortalHistory {
    pub since: Option<String>,
    pub request: Option<String>,
    pub request_instance: Option<String>,
    pub retry_marker: Option<String>,
    pub session_id: String,
    /// Date this listing began, not the date of an unrelated stored booking.
    pub started_on: String,
    pub maximum: bool,
    pub single_account: bool,
    /// An incremental cutoff is only safe if the captured card has a known booking.
    pub known_account: Option<i64>,
}

impl VisaPortalHistory {
    fn bootstrap(&self) -> bool {
        self.single_account
            && self.request.is_none()
            && self.since.is_none()
            && !self.maximum
            && self.known_account.is_some()
    }
}

/// A list response together with the cursor of its GET (none for the initial page).
/// Failed/unreadable responses remain in the sequence as invalid bodies.
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VisaPortalPage {
    pub body: String,
    pub cursor: Option<String>,
}

/// Evidence from the captured list, independent of the portal's paging buttons.
#[derive(Debug, Clone, Default, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VisaPortalCoverage {
    pub reached: bool,
    pub exhausted: bool,
    /// The observed cursor chain cannot prove coverage; a new initial list
    /// request in a fresh document may establish independent evidence.
    pub restart_needed: bool,
}

/// Only a successfully stored and verified capture can prepare a completion.
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VisaPortalCompletion {
    pub receipt: String,
    pub account_id: i64,
    pub account_created_ms: i64,
    pub listed_holds: Vec<String>,
    pub log_id: Option<i64>,
}

/// The booking commit leaves its history request pending until finalisation.
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VisaPortalImportResult {
    pub summary: SyncSummary,
    pub completion: Option<VisaPortalCompletion>,
    /// Verified holds missed by the ordinary preview when no postings exist.
    pub unlisted_holds: Vec<PortalHold>,
}

/// Only the known Open Bank list shape can prove that another page is redundant.
/// A whole page must be older than the inclusive boundary, not just its last row.
fn visa_page_coverage(
    captures: &[VisaPortalPage],
    since: Option<&str>,
) -> Result<(VisaPortalCoverage, Vec<String>), &'static str> {
    let mut previous_oldest = None::<String>;
    let mut next_cursor = None::<String>;
    let mut seen_cursors = HashSet::new();
    let mut seen = HashMap::<String, String>::new();
    let mut pages = 0;
    let mut ordered = true;
    let mut pending_advertised = false;
    let mut pending_seen = false;
    let mut pending_unknown = false;
    let mut coverage = VisaPortalCoverage::default();
    for (i, capture) in captures.iter().enumerate() {
        // A terminal page is not a continuation token. If an unlock starts
        // another sequence without a provable link, keep the request pending.
        if (i > 0 && next_cursor.is_none()) || capture.cursor != next_cursor {
            return Err("cursor-gap");
        }
        let v: Value = serde_json::from_str(&capture.body).map_err(|_| "invalid-json")?;
        match v.get("hasMultipleCards").and_then(Value::as_bool) {
            Some(false) => {}
            None if i > 0 && v.get("hasMultipleCards").is_none() => {}
            Some(true) => return Err("multiple-cards"),
            _ => return Err("card-flag-unknown"),
        }
        let metadata = v
            .get("metadata")
            .and_then(Value::as_object)
            .ok_or("metadata-unknown")?;
        let pending_flag = metadata.get("hasPendingRecords").and_then(Value::as_bool);
        pending_advertised |= pending_flag == Some(true);
        pending_unknown |= pending_flag.is_none();
        next_cursor = match metadata.get("nextCursor") {
            None | Some(Value::Null) => None,
            Some(Value::String(cursor)) if cursor.is_empty() => None,
            Some(Value::String(cursor)) if seen_cursors.insert(cursor.clone()) => {
                Some(cursor.clone())
            }
            Some(Value::String(_)) => return Err("cursor-repeated"),
            _ => return Err("cursor-unknown"),
        };
        let rows = v
            .get("elements")
            .and_then(Value::as_array)
            .ok_or("elements-unknown")?;
        let mut older_page = !rows.is_empty();
        let mut oldest = None::<String>;
        let mut previous_row = None::<String>;
        let mut pending_on_page = false;
        for row in rows {
            let obj = row.as_object().ok_or("row-unknown")?;
            let parsed = parse_tx_object(obj, ConnectorKind::AmazonVisa).ok_or("row-unreadable")?;
            pending_on_page |= item_is_pending(obj, &parsed, ConnectorKind::AmazonVisa);
            let id = format!("id:{}", parsed.id.ok_or("row-id-missing")?);
            // Within a page even overlapping rows must be in descending order.
            ordered &= previous_row
                .as_ref()
                .is_none_or(|date| date >= &parsed.date);
            previous_row = Some(parsed.date.clone());
            older_page &= since.is_some_and(|date| parsed.date.as_str() < date);
            if let Some(date) = seen.get(&id) {
                // A page can repeat the last entries of an earlier one.
                ordered &= date == &parsed.date;
                continue;
            }
            ordered &= previous_oldest
                .as_ref()
                .is_none_or(|date| date >= &parsed.date);
            oldest =
                Some(oldest.map_or_else(|| parsed.date.clone(), |d| d.min(parsed.date.clone())));
            seen.insert(id, parsed.date);
        }
        if let Some(oldest) = oldest {
            previous_oldest = Some(oldest);
            pages += 1;
        } else {
            older_page = false; // a repeated/empty page is not proof of progress
        }
        pending_seen |= pending_on_page;
        let unambiguous = ordered
            && !pending_unknown
            && (!pending_advertised || pending_seen)
            && pending_flag == Some(false)
            && !pending_on_page;
        // A bounded period must reach its date; unbounded verification may
        // complete at a trustworthy end of the sequence (decided by the UI).
        coverage.exhausted = unambiguous && next_cursor.is_none();
        coverage.reached = unambiguous && since.is_some() && pages >= 2 && older_page;
    }
    Ok((coverage, seen.into_keys().collect()))
}

#[uniffi::export]
impl Vault {
    /// The portal is not the PSD2 route: its SMS unlock can expose more than 90 days.
    pub fn amazon_visa_portal_history(
        &self,
        connection_id: i64,
    ) -> Result<VisaPortalHistory, CoreError> {
        use crate::connectors::{HistoryRange, history};
        use crate::dates::{add_days, parse_iso, today};

        let (kind, _) = self.portal_connection(connection_id)?;
        let db = self.db()?;
        let request = history::pending(&db, connection_id)?;
        let mut target = VisaPortalHistory {
            since: None,
            request,
            request_instance: history::pending_instance(&db, connection_id)?,
            retry_marker: history::visa_retry_snapshot(&db, connection_id)?,
            session_id: uuid::Uuid::new_v4().to_string(),
            started_on: iso(today()),
            maximum: false,
            single_account: false,
            known_account: None,
        };
        if kind != ConnectorKind::AmazonVisa {
            return Ok(target);
        }
        let mut q = db.prepare(
            "SELECT a.id, a.archived_unix, a.created_ms,
                    (SELECT MAX(t.booking_date) FROM transactions t
                     WHERE t.account_id = a.id AND t.deleted_ms IS NULL
                       AND t.external_id NOT LIKE 'pending-%'),
                    (SELECT MIN(t.booking_date) FROM transactions t
                     WHERE t.account_id = a.id AND t.deleted_ms IS NULL
                       AND t.external_id LIKE 'pending-%')
               FROM accounts a WHERE a.connection_id = ?1 AND a.deleted_ms IS NULL",
        )?;
        type HistoryAccount = (i64, Option<i64>, i64, Option<String>, Option<String>);
        let accounts: Vec<HistoryAccount> = q
            .query_map([connection_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_, _>>()?;
        if accounts.len() > 1 || accounts.first().is_some_and(|a| a.1.is_some()) {
            return Ok(target);
        }
        target.single_account = true;
        let newest = accounts.first().and_then(|a| a.3.as_deref());
        let overlap = match accounts.first() {
            Some(a) => history::visa_verified_on(&db, connection_id, (a.0, a.2))?
                .and_then(|date| add_days(date, -10)),
            None => None,
        };
        let requested = match target.request.as_deref() {
            Some(value) => Some(HistoryRange::parse(value)),
            None if newest.is_none() && overlap.is_none() => Some(HistoryRange::parse(
                &Vault::setting_inner(&db, history::DAYS_BACK_KEY)?.unwrap_or_default(),
            )),
            None => None,
        };
        target.maximum = requested == Some(HistoryRange::Maximum);
        let start = match requested {
            Some(HistoryRange::Maximum) => None,
            Some(HistoryRange::Days { days }) => add_days(today(), -i64::from(days))
                .map(|from| overlap.map_or(from, |d| d.min(from))),
            None => overlap,
        };
        let oldest_hold = accounts
            .first()
            .and_then(|a| a.4.as_deref())
            .and_then(parse_iso)
            .and_then(|d| add_days(d, -10));
        target.since = start.map(|d| iso(oldest_hold.map_or(d, |h| h.min(d))));
        // Partial imports must not advance the cutoff beyond unproven history,
        // even after a new range is selected or the newest stored booking moves.
        if let Some(retry) = target
            .retry_marker
            .as_deref()
            .map(history::visa_retry_bound)
        {
            if retry == "max" {
                target.maximum = true;
                target.since = None;
            } else if retry == "unverified" && !target.maximum {
                target.since = None;
            } else if !target.maximum {
                target.since = Some(match target.since {
                    Some(date) => date.min(retry.to_owned()),
                    None => retry.to_owned(),
                });
            }
        }
        let unverified_retry = target
            .retry_marker
            .as_deref()
            .is_some_and(|marker| history::visa_retry_bound(marker) == "unverified");
        if target.request.is_none() && (newest.is_some() || unverified_retry) {
            target.known_account = accounts.first().map(|a| a.0);
        }
        Ok(target)
    }

    /// Check only captured list responses, not balances, statement lists or the DOM.
    pub fn amazon_visa_portal_history_coverage(
        &self,
        target: VisaPortalHistory,
        pages: Vec<VisaPortalPage>,
    ) -> Result<VisaPortalCoverage, CoreError> {
        if !target.single_account {
            return Ok(VisaPortalCoverage::default());
        }
        let (mut coverage, ids) = match visa_page_coverage(&pages, target.since.as_deref()) {
            Ok(result) => result,
            Err(reason) => {
                return Ok(VisaPortalCoverage {
                    restart_needed: matches!(
                        reason,
                        "cursor-gap" | "invalid-json" | "metadata-unknown" | "card-flag-unknown"
                    ),
                    ..VisaPortalCoverage::default()
                });
            }
        };
        if target.since.is_some()
            && (coverage.reached || coverage.exhausted)
            && let Some(account) = target.known_account
        {
            let db = self.db()?;
            let mut q = db.prepare(
                "SELECT EXISTS(SELECT 1 FROM transactions
                 WHERE account_id = ?1 AND external_id = ?2 AND deleted_ms IS NULL)",
            )?;
            let mut confirmed = false;
            for id in ids {
                if q.query_row(params![account, id], |r| r.get::<_, bool>(0))? {
                    confirmed = true;
                    break;
                }
            }
            coverage.reached &= confirmed;
            coverage.exhausted &= confirmed;
        }
        Ok(coverage)
    }

    /// Finalise only after the browser has reconciled the exact stored snapshot.
    /// Recheck account identity, pending charges and the request instance in
    /// the same transaction that clears the original retry obligation.
    pub fn finish_amazon_visa_portal_history(
        &self,
        connection_id: i64,
        target: VisaPortalHistory,
        completion: VisaPortalCompletion,
    ) -> Result<bool, CoreError> {
        use crate::connectors::history;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let Some(account) = sole_visa_account(&tx, connection_id)? else {
            return Ok(false);
        };
        if account != (completion.account_id, completion.account_created_ms)
            || target.known_account.is_some_and(|id| id != account.0)
        {
            return Ok(false);
        }
        let listed = completion.listed_holds.into_iter().collect();
        if !unlisted_portal_holds(&tx, account.0, ConnectorKind::AmazonVisa, &listed)?.is_empty() {
            return Ok(false);
        }
        let completed = history::finish_visa_cutoff(
            &tx,
            connection_id,
            &completion.receipt,
            target.request.as_deref(),
            target.request_instance.as_deref(),
        )?;
        if completed {
            history::record_visa_verified(&tx, connection_id, account, &target.started_on)?;
            if let Some(id) = completion.log_id {
                crate::sync_log::complete_partial_sync(&tx, connection_id, id)?;
            }
        }
        tx.commit()?;
        Ok(completed)
    }

    /// Store the absolute cutoff before the first booking can be committed.
    /// A possible completion is prepared only with complete coverage and no
    /// unmatched stored pending charges. The retry remains until finish.
    #[allow(clippy::too_many_arguments)]
    pub fn import_amazon_visa_portal_capture(
        self: Arc<Self>,
        connection_id: i64,
        json_bodies: Vec<String>,
        card_keys: Vec<String>,
        cards: Vec<PortalCard>,
        dom_rows_json: String,
        target: VisaPortalHistory,
        complete: bool,
    ) -> Result<VisaPortalImportResult, CoreError> {
        use crate::sync_log::SyncLogOutcome;
        let (mut result, log_id) = self.logged_import_with_outcome(
            connection_id,
            |run| {
                self.import_visa_with_cutoff(
                    run,
                    json_bodies,
                    card_keys,
                    cards,
                    dom_rows_json,
                    target,
                    complete,
                )
            },
            |result| {
                (
                    SyncLogOutcome::Partial,
                    result.summary.warnings.join(" / "),
                    result.summary.transactions_imported,
                )
            },
        );
        if let Ok(result) = &mut result
            && let Some(completion) = &mut result.completion
        {
            completion.log_id = log_id;
        }
        result
    }

    /// Web-portal sync: `json_bodies` are authenticated JSON responses captured in the
    /// embedded browser, `dom_rows_json` is `[[cell, …], …]` of the visible table.
    pub fn import_portal_capture(
        self: Arc<Self>,
        connection_id: i64,
        json_bodies: Vec<String>,
        dom_rows_json: String,
    ) -> Result<SyncSummary, CoreError> {
        self.import_portal_capture_cards(connection_id, json_bodies, vec![], vec![], dom_rows_json)
    }

    /// [`Self::import_portal_capture`] for a login with several cards (#243):
    /// `card_keys[i]` names the card `json_bodies[i]` belongs to ("" = unknown),
    /// `cards` labels the keys. Each card becomes an account (or goes to the stored
    /// account with its card digits / bookings); cards new to this login wait for
    /// the account selection.
    pub fn import_portal_capture_cards(
        self: Arc<Self>,
        connection_id: i64,
        json_bodies: Vec<String>,
        card_keys: Vec<String>,
        cards: Vec<PortalCard>,
        dom_rows_json: String,
    ) -> Result<SyncSummary, CoreError> {
        self.logged_import(connection_id, |run| {
            self.import_capture(run, json_bodies, card_keys, cards, dom_rows_json, false)
        })
    }
}

impl Vault {
    fn import_capture(
        &self,
        run: &ImportRun<'_>,
        json_bodies: Vec<String>,
        card_keys: Vec<String>,
        cards: Vec<PortalCard>,
        dom_rows_json: String,
        verified_empty_visa: bool,
    ) -> Result<SyncSummary, CoreError> {
        let connection_id = run.connection_id;
        let (kind, name) = self.portal_connection(connection_id)?;
        let visa = kind == ConnectorKind::AmazonVisa;
        let stored = if visa || card_keys.iter().any(|k| !k.trim().is_empty()) {
            self.portal_stored_cards(connection_id)?
        } else {
            Vec::new()
        };
        let distinct_keys: std::collections::HashSet<&str> = card_keys
            .iter()
            .take(json_bodies.len())
            .map(|k| k.trim())
            .filter(|k| !k.is_empty())
            .collect();
        let allow_unkeyed =
            !visa || (distinct_keys.len() <= 1 && cards.len() <= 1 && stored.len() <= 1);
        let verified_empty_visa = verified_empty_visa && visa && allow_unkeyed;
        let mut per_card = if allow_unkeyed && !verified_empty_visa {
            parse_cards(&json_bodies, &card_keys, kind)
        } else {
            parse_cards_with_ownership(
                &json_bodies,
                &card_keys,
                kind,
                allow_unkeyed,
                verified_empty_visa,
            )
        };
        // Explicitly keyed Visa positions and authorizations are sufficient.
        per_card.retain(|c| visa || !c.posted.is_empty() || cards.iter().any(|l| l.key == c.key));
        if per_card.iter().any(|c| !c.key.is_empty()) {
            crate::depot_debug::log(&format!(
                "portal import: {:?} cards={} named={} bodies={}",
                kind,
                per_card.len(),
                cards.len(),
                json_bodies.len()
            ));
            let base_ref = account_ref(kind, connection_id);
            let empty = verified_empty_visa
                && per_card
                    .iter()
                    .all(|c| c.posted.is_empty() && c.pending.is_empty() && c.balance.is_none());
            let fetch = cards_fetch(&base_ref, &name, per_card, &cards, &stored, visa);
            if empty
                && let Some(account) = stored.first()
                && fetch
                    .accounts
                    .iter()
                    .any(|a| a.external_ref != account.account_ref)
            {
                return Err(CoreError::InvalidInput {
                    message: tr("Kartenzuordnung nicht eindeutig. Keine Daten übernommen.").into(),
                });
            }
            let refs: Vec<String> = fetch
                .accounts
                .iter()
                .map(|a| a.external_ref.clone())
                .collect();
            let summary = run.store(kind, fetch)?;
            self.settle_holds(kind, connection_id, &refs)?;
            return Ok(summary);
        }
        if !allow_unkeyed {
            // A capture can contain recognizable data without identifying its card.
            // Neither guess an existing account nor create a duplicate unkeyed card.
            return Err(CoreError::InvalidInput {
                message: tr("Kartenzuordnung nicht eindeutig. Keine Daten übernommen.").into(),
            });
        }
        let capture = parse_capture(&json_bodies, kind);
        let balance = capture.balance.as_ref().map(|(_, c)| *c);
        match &capture.balance {
            Some((k, _)) => {
                crate::depot_debug::log(&format!("portal matched balance: key={}", safe_key(k)))
            }
            None => crate::depot_debug::log("portal matched balance: none"),
        }
        let mut keys = std::collections::BTreeSet::new();
        for b in &json_bodies {
            if let Ok(v) = serde_json::from_str::<Value>(b) {
                candidate_keys(&v, &mut keys);
            }
        }
        if !keys.is_empty() {
            crate::depot_debug::log(&format!(
                "portal candidate keys: {}",
                keys.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        let mut hints = std::collections::BTreeMap::new();
        for b in &json_bodies {
            if let Ok(v) = serde_json::from_str::<Value>(b) {
                value_hints(&v, &mut hints);
            }
        }
        if !hints.is_empty() {
            // code values, masked date shapes and amount signs only – never amounts or names
            crate::depot_debug::log(&format!(
                "portal value hints: {}",
                serde_json::to_string(&hints).unwrap_or_default()
            ));
        }
        let Capture {
            posted: mut parsed,
            pending,
            pending_listed,
            bookings_listed,
            period_empty,
            credit,
            ..
        } = capture;
        let from_json = parsed.len();
        // The visible table only when the JSON held no bookings at all (it may mix in pending rows).
        if parsed.is_empty() && pending.is_empty() && !bookings_listed {
            let rows: Vec<Vec<String>> = serde_json::from_str(&dom_rows_json).unwrap_or_default();
            parsed = parse_dom_rows(&rows, kind);
        }
        crate::depot_debug::log(&format!(
            "portal import: {:?} bodies={} json_txs={} total_txs={} pending={} pending_listed={} balance_found={}",
            kind,
            json_bodies.len(),
            from_json,
            parsed.len(),
            pending.len(),
            pending_listed,
            balance.is_some()
        ));
        let listed_empty = parsed.is_empty()
            && pending.is_empty()
            && ((kind == ConnectorKind::AmericanExpress && period_empty)
                || (verified_empty_visa && visa_empty_terminal_list(&json_bodies)));
        if visa
            && listed_empty
            && balance.is_none()
            && let Some(account) = stored.first()
            && account.account_ref != stored_account_ref(&*self.db()?, kind, connection_id)?
        {
            return Err(CoreError::InvalidInput {
                message: tr("Kartenzuordnung nicht eindeutig. Keine Daten übernommen.").into(),
            });
        }
        let unkeyed = cards.is_empty() && card_keys.iter().all(|key| key.trim().is_empty());
        self.import_parsed(run, parsed, pending, balance, listed_empty, unkeyed, credit)
    }
}

#[uniffi::export]
impl Vault {
    /// How many bookings `import_portal_capture` would extract right now (nothing is stored).
    pub fn preview_portal_capture(
        self: Arc<Self>,
        connection_id: i64,
        json_bodies: Vec<String>,
        dom_rows_json: String,
    ) -> Result<u32, CoreError> {
        let (kind, _) = self.portal_connection(connection_id)?;
        let c = parse_capture(&json_bodies, kind);
        // pending charges count only where they would be stored (as holds)
        let holds = if c.balance.is_some() || kind == ConnectorKind::AmazonVisa {
            c.pending.len()
        } else {
            0
        };
        let mut n = c.posted.len() + holds;
        if c.posted.is_empty() && c.pending.is_empty() && !c.bookings_listed {
            let rows: Vec<Vec<String>> = serde_json::from_str(&dom_rows_json).unwrap_or_default();
            n = parse_dom_rows(&rows, kind).len();
        }
        // Edenred: a card without bookings (new or used up) still brings its balance
        if n == 0
            && matches!(kind, ConnectorKind::Edenred | ConnectorKind::AmazonVisa)
            && c.balance.is_some()
        {
            n = 1;
        }
        // Amex: a period the portal lists as empty still completes the fetch, so the
        // sheet imports and closes instead of waiting with "0 erkannt" (like the Edenred
        // card without bookings above). Only when the table and the pending list are
        // empty too: a pending charge without a balance is no booking to close on.
        if n == 0
            && kind == ConnectorKind::AmericanExpress
            && c.period_empty
            && c.pending.is_empty()
        {
            n = 1;
        }
        Ok(n as u32)
    }

    /// 1-click CSV / PDF statement import (no API keys). `pdf_text_hint` is optional
    /// text extracted by PDFKit; the core falls back to its own extractor.
    pub fn import_statement(
        self: Arc<Self>,
        connection_id: i64,
        file_name: String,
        bytes: Vec<u8>,
        pdf_text_hint: String,
    ) -> Result<SyncSummary, CoreError> {
        self.logged_import(connection_id, |run| {
            let (kind, _) = self.portal_connection(connection_id)?;
            let parsed = parse_statement_bytes(&file_name, &bytes, &pdf_text_hint, kind);
            self.import_parsed(
                run,
                parsed,
                Vec::new(),
                None,
                false,
                false,
                CardCredit::default(),
            )
        })
    }

    /// Pending charges (#629) the captured portal pages no longer list as open and whose
    /// posted booking was not found: the posted booking may sit in an older billing
    /// period. Empty while the capture holds no posted bookings (portal not loaded yet).
    pub fn portal_open_holds(
        self: Arc<Self>,
        connection_id: i64,
        json_bodies: Vec<String>,
    ) -> Result<Vec<PortalHold>, CoreError> {
        self.portal_unlisted_holds(connection_id, &json_bodies, false)
    }

    /// Deletes pending charges the user gave up on (`portal_open_holds`); only holds of
    /// this connection's card. The deletion syncs. Returns the number deleted.
    pub fn discard_portal_holds(
        self: Arc<Self>,
        connection_id: i64,
        ids: Vec<i64>,
    ) -> Result<u32, CoreError> {
        let (kind, _) = self.portal_connection(connection_id)?;
        let db = self.db()?;
        let Some(account) = portal_hold_account(&db, kind, connection_id, false)? else {
            return Ok(0);
        };
        let tx = db.unchecked_transaction()?;
        let sql = format!(
            "SELECT 1 FROM transactions t WHERE t.id = ?1 AND t.account_id = ?2 AND t.deleted_ms IS NULL AND {}",
            hold_sql(kind == ConnectorKind::AmericanExpress)
        );
        let mut n = 0u32;
        for id in ids {
            if tx
                .query_row(&sql, params![id, account], |_| Ok(()))
                .optional()?
                .is_some()
            {
                crate::sync_merge::soft_delete_booking(&tx, id)?;
                n += 1;
            }
        }
        tx.commit()?;
        Ok(n)
    }
}

/// Sanitized keys-only structure dump of captured portal JSON (for debugging a changed portal).
pub fn portal_schema_dump(json_bodies: Vec<String>, dom_rows_json: String) -> String {
    let bodies: Vec<Value> = json_bodies
        .iter()
        .filter_map(|b| serde_json::from_str::<Value>(b).ok())
        .map(|v| schema_of(&v, 0))
        .collect();
    let dom: Vec<Vec<String>> = serde_json::from_str(&dom_rows_json).unwrap_or_default();
    let dom_shape: Vec<usize> = dom.iter().map(|r| r.len()).collect();
    let mut hints = std::collections::BTreeMap::new();
    for b in &json_bodies {
        if let Ok(v) = serde_json::from_str::<Value>(b) {
            value_hints(&v, &mut hints);
        }
    }
    serde_json::to_string_pretty(&serde_json::json!({
        "json_responses": bodies,
        "dom_row_cell_counts": dom_shape,
        "value_hints": hints,
    }))
    .unwrap_or_default()
}

/// Letters → `a`, digits → `9` (runs of letters collapsed): the shape of a value, not the value.
fn mask_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let m = if c.is_numeric() {
            '9'
        } else if c.is_alphabetic() {
            'a'
        } else {
            c
        };
        if !(m == 'a' && out.ends_with('a')) {
            out.push(m);
        }
    }
    out
}

/// Personal-data markers in key names: such fields are left out of the value hints.
const HINT_SKIP: &[&str] = &[
    "gender",
    "marital",
    "birth",
    "document",
    "aml",
    "nationality",
    "language",
    "name",
    "address",
    "email",
    "phone",
    "mobile",
    "tax",
    "login",
    "customer",
    "person",
    "occupation",
    "income",
    "residence",
    "country",
];
/// Booking-related key parts whose code values may be logged verbatim.
const HINT_VERBATIM: &[&str] = &[
    "transaction",
    "txn",
    "denial",
    "status",
    "category",
    "currency",
    "payment",
    "epp",
    "indicator",
    "creditdebit",
    "debitcredit",
];

/// JSON object keys can carry data themselves (maps keyed by card number,
/// account id, booking id or date). Only plain identifier-like names (ASCII
/// letters and `_ - . $ @`, at most 48 characters) are shown; anything with
/// digits or other characters is masked like a value.
fn safe_key(k: &str) -> String {
    let plain = !k.is_empty()
        && k.len() <= 48
        && k.chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '-' | '.' | '$' | '@'));
    if plain {
        k.to_string()
    } else {
        format!("<{}>", mask_text(k))
    }
}

/// Code values shown verbatim: short, letters-only enums (`BOOK`, `PDNG`,
/// `DBIT`, `D`, `SETTLED` …). Anything with digits (references, ids) or
/// longer than 16 characters is masked.
fn is_enum_value(s: &str) -> bool {
    !s.is_empty() && s.len() <= 16 && s.chars().all(|c| c.is_ascii_uppercase() || c == '_')
}

/// Value hints that are safe to share: the distinct values of code-like fields
/// (`…Code`, `…Status`, `…Type`, `…Indicator`; only letters-only enums of
/// booking-related keys, anything else is masked), masked shapes of date/time
/// fields and sign counts of amount/balance numbers. Keys go through [`safe_key`].
fn value_hints(
    v: &Value,
    out: &mut std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                let kl = norm_key(k);
                // customer-profile fields never appear, not even masked
                if HINT_SKIP.iter().any(|s| kl.contains(s)) {
                    continue;
                }
                let codeish = ["code", "status", "type", "indicator"]
                    .iter()
                    .any(|s| kl.ends_with(s));
                // only booking-related codes verbatim; any other code is masked
                let booking_code = HINT_VERBATIM.iter().any(|s| kl.contains(s));
                let dateish = kl.contains("date") || kl.contains("time");
                let moneyish = ["amount", "balance", "limit", "debt"]
                    .iter()
                    .any(|s| kl.contains(s));
                let hint = match x {
                    Value::String(s) if codeish => Some(if booking_code && is_enum_value(s) {
                        s.clone()
                    } else {
                        mask_text(s)
                    }),
                    Value::String(s) if dateish => Some(mask_text(s)),
                    Value::Number(n) if moneyish => Some(
                        match n.as_f64().unwrap_or(0.0) {
                            f if f < 0.0 => "negative",
                            f if f > 0.0 => "positive",
                            _ => "zero",
                        }
                        .to_string(),
                    ),
                    _ => None,
                };
                if let Some(h) = hint {
                    let set = out.entry(safe_key(k)).or_default();
                    if set.len() < 30 {
                        set.insert(h);
                    }
                }
                value_hints(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| value_hints(x, out)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn extreme_json_amounts_are_rejected_not_saturated() {
        use serde_json::json;
        assert_eq!(super::value_cents(&json!(12.5)), Some(1250));
        assert_eq!(super::value_cents(&json!(1e30)), None);
        assert_eq!(super::value_cents(&json!(-1e30)), None);
        assert_eq!(super::value_cents(&json!(9.3e16)), None);
    }

    #[test]
    fn json_amounts_round_from_their_text_not_from_f64() {
        use serde_json::json;
        // 1.005 * 100.0 is 100.4999… in f64
        assert_eq!(super::value_cents(&json!(1.005)), Some(101));
        assert_eq!(super::value_cents(&json!(-0.285)), Some(-29));
        assert_eq!(super::value_cents(&json!(42)), Some(4200));
        assert_eq!(super::value_cents(&json!(1e10)), Some(1_000_000_000_000));
    }

    #[test]
    fn candidate_keys_are_names_only() {
        // the debug log may name fields, never their amounts
        let v = serde_json::json!({
            "statement_balance_amount": 6266.06,
            "nested": [{"charges_amount": 36.88, "description": "x"}],
            "payment_due_amount": 0,
        });
        let mut keys = std::collections::BTreeSet::new();
        super::candidate_keys(&v, &mut keys);
        let joined = keys.into_iter().collect::<Vec<_>>().join(", ");
        assert_eq!(joined, "charges_amount, statement_balance_amount");
        assert!(!joined.contains("6266") && !joined.contains("36.88"));
    }

    #[test]
    fn edenred_operations_and_card_balance() {
        let cards = r#"{"data":[{"card_ref":"C1","account_ref":"A1","status":"active","wallets":[{"currency":"EUR","product_ref":"P","product_type":"meal","total_balance":4250}]},{"card_ref":"C0","account_ref":"A0","status":"expired","wallets":[{"currency":"EUR","product_ref":"P","product_type":"meal","total_balance":0}]}],"meta":{"status":"ok"}}"#;
        let ops = r#"{"data":[
            {"operation_ref":"OP1","date":"2026-11-12T11:30:00.000Z","currency":"EUR","status":"accepted","cleared_status":"cleared","type":"payment","outlet":{"name":"Kantine Musterhaus","ref":"O1"},"transaction_details":{"wallets":[{"amount":-740,"product_ref":"P","status":"ok"}]}},
            {"operation_ref":"OP2","date":"2026-11-01T00:00:00.000Z","currency":"EUR","status":"accepted","cleared_status":"cleared","type":"load","outlet":{"name":"","ref":""},"transaction_details":{"wallets":[{"amount":5000,"product_ref":"P","status":"ok"}]}},
            {"operation_ref":"OP3","date":"2026-11-13T12:00:00.000Z","currency":"EUR","status":"declined","cleared_status":"","type":"payment","outlet":{"name":"Bistro","ref":"O2"},"transaction_details":{"wallets":[{"amount":-990,"product_ref":"P","status":"ko"}]}}
        ],"meta":{"status":"ok"}}"#;
        let c = parse_capture(
            &[cards.to_string(), ops.to_string()],
            ConnectorKind::Edenred,
        );
        // a credit in cents, the sum of the cards' wallets
        assert_eq!(c.balance.map(|(_, b)| b), Some(4250));
        let got: Vec<(String, i64, String, Option<String>)> = c
            .posted
            .iter()
            .map(|p| (p.date.clone(), p.cents, p.text.clone(), p.id.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    "2026-11-12".to_string(),
                    -740,
                    "Kantine Musterhaus".to_string(),
                    Some("OP1".to_string())
                ),
                (
                    "2026-11-01".to_string(),
                    5000,
                    "load".to_string(),
                    Some("OP2".to_string())
                ),
            ]
        );
        // a balance of 0 counts (cards used up)
        let empty = r#"{"data":[{"card_ref":"C1","wallets":[{"total_balance":0}]}]}"#;
        let c = parse_capture(&[empty.to_string()], ConnectorKind::Edenred);
        assert_eq!(c.balance.map(|(_, b)| b), Some(0));
    }

    #[test]
    fn an_edenred_top_up_is_named_after_the_employer() {
        let cards = r#"{"data":[{"card_ref":"C1","status":"active","employer":{"name":"Beispiel GmbH"},"wallets":[{"currency":"EUR","total_balance":5000}]}]}"#;
        let ops = r#"{"data":[
            {"operation_ref":"OP1","date":"2026-10-24T08:00:00.000Z","status":"accepted","type":"topup","outlet":{"name":"Viel Spaß beim Shoppen!"},"transaction_details":{"wallets":[{"amount":5000}]}},
            {"operation_ref":"OP2","date":"2026-10-28T10:00:00.000Z","status":"accepted","type":"payment","outlet":{"name":"Drogerie, Musterstadt"},"transaction_details":{"wallets":[{"amount":-1135}]}}
        ]}"#;
        let names = |bodies: &[&str]| -> Vec<String> {
            let bodies: Vec<String> = bodies.iter().map(|b| b.to_string()).collect();
            parse_capture(&bodies, ConnectorKind::Edenred)
                .posted
                .iter()
                .map(|p| p.text.clone())
                .collect()
        };
        // the card list may come before or after the operations
        for order in [[cards, ops], [ops, cards]] {
            assert_eq!(names(&order), ["Beispiel GmbH", "Drogerie, Musterstadt"]);
        }
        // without an employer in the card list the portal's text stays
        assert_eq!(
            names(&[ops]),
            ["Viel Spaß beim Shoppen!", "Drogerie, Musterstadt"]
        );
    }

    #[test]
    fn declined_edenred_operations_never_come_back_from_the_table() {
        let declined = r#"{"data":[{"operation_ref":"OP3","date":"2026-11-13T12:00:00.000Z","status":"declined","outlet":{"name":"Bistro"},"transaction_details":{"wallets":[{"amount":-990}]}}]}"#;
        let empty = r#"{"data":[],"meta":{"status":"ok"}}"#;
        for (i, ops) in [declined, empty].into_iter().enumerate() {
            let dir = crate::test_support::TempDir::new(&format!("girocrab-edenred-declined-{i}"));
            let v = Vault::open(
                dir.join("v.db").to_string_lossy().to_string(),
                vec![3u8; 32],
            )
            .unwrap();
            let conn = v
                .add_bank_connection(ConnectorKind::Edenred, String::new(), "Edenred".into())
                .unwrap();
            let cards =
                r#"{"data":[{"card_ref":"C1","wallets":[{"total_balance":2500}]}]}"#.to_string();
            // the page (still) shows the declined payment in its table
            let rows = r#"[["13.11.2026","Bistro","-9,90"]]"#.to_string();
            let bodies = vec![ops.to_string(), cards];
            let c = parse_capture(&bodies, ConnectorKind::Edenred);
            assert!(c.bookings_listed, "case {i}");
            v.clone().import_portal_capture(conn, bodies, rows).unwrap();
            let n: i64 = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 0, "case {i}");
        }
    }

    #[test]
    fn edenred_takes_the_latest_balance() {
        let cards = |cents: i64| {
            format!(r#"{{"data":[{{"card_ref":"C1","wallets":[{{"total_balance":{cents}}}]}}]}}"#)
        };
        let other = r#"{"data":{"cardOrigin":"x"}}"#.to_string();
        let c = parse_capture(
            &[cards(4250), other.clone(), cards(3510), other],
            ConnectorKind::Edenred,
        );
        assert_eq!(c.balance.map(|(_, b)| b), Some(3510));
    }

    #[test]
    fn an_edenred_card_without_bookings_brings_its_balance() {
        let dir = crate::test_support::TempDir::new("girocrab-edenred-balance-only");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::Edenred, String::new(), "Edenred".into())
            .unwrap();
        let cards =
            r#"{"data":[{"card_ref":"C1","wallets":[{"total_balance":2500}]}]}"#.to_string();
        assert_eq!(
            v.clone()
                .preview_portal_capture(conn, vec![cards.clone()], "[]".into())
                .unwrap(),
            1
        );
        v.clone()
            .import_portal_capture(conn, vec![cards], "[]".into())
            .unwrap();
        let (balance, kind): (i64, String) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT balance_cents, kind FROM accounts WHERE deleted_ms IS NULL",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((balance, kind.as_str()), (2500, "payment_service"));
    }

    /// The portal account came from another device through the vault merge: its ref
    /// holds that device's connection id. A sync here keeps using it instead of
    /// opening a second account (Edenred fetched on iPad, then on the Mac).
    #[test]
    fn a_portal_account_from_another_device_is_reused() {
        let dir = crate::test_support::TempDir::new("girocrab-edenred-other-device");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::Edenred, String::new(), "Edenred".into())
            .unwrap();
        let capture = |cents: i64| {
            format!(r#"{{"data":[{{"card_ref":"C1","wallets":[{{"total_balance":{cents}}}]}}]}}"#)
        };
        v.clone()
            .import_portal_capture(conn, vec![capture(2500)], "[]".into())
            .unwrap();
        // the same account as the merge brings it from a device where the login has id 57
        let other = account_ref(ConnectorKind::Edenred, conn + 57);
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET external_ref = ?1 WHERE connection_id = ?2",
                params![other, conn],
            )
            .unwrap();

        v.clone()
            .import_portal_capture(conn, vec![capture(3000)], "[]".into())
            .unwrap();
        let rows: Vec<(String, i64)> = v
            .db()
            .unwrap()
            .prepare("SELECT external_ref, balance_cents FROM accounts WHERE deleted_ms IS NULL")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows, vec![(other, 3000)], "one account, updated in place");
    }

    #[test]
    fn amex_paid_statement_leaves_a_zero_balance() {
        // the last statement is paid by direct debit: nothing is owed any more
        let b = r#"{"cash_advance_balance_amount":0,"charges_amount":0,"debits_balance_amount":0,"disputed_amount":0,"last_statement_balance_amount":123.45,"payment_due_amount":0,"payments_credits_amount":-123.45,"remaining_statement_balance_amount":0,"statement_balance_amount":0,"total_amount":0,"total_debits_balance_amount":0,"total_payments_credits_amount":-123.45}"#;
        let (_, bal) =
            super::parse_json_bodies(&[b.to_string()], super::ConnectorKind::AmericanExpress);
        assert_eq!(bal, Some(0));
        // a lone zero outside a balance summary is still no balance
        let lone = r#"{"statement_balance_amount":0,"last_statement_balance_amount":123.45}"#;
        let (_, bal) =
            super::parse_json_bodies(&[lone.to_string()], super::ConnectorKind::AmericanExpress);
        assert_eq!(bal, Some(-12345));
    }

    #[test]
    fn amex_statement_balance_wins() {
        let b = r#"{"charges_amount":1702.24,"debits_balance_amount":1702.24,"total_debits_balance_amount":1702.24,"last_statement_balance_amount":5515.59,"statement_balance_amount":6879.3,"totalAmount":0}"#;
        let (_, bal) =
            super::parse_json_bodies(&[b.to_string()], super::ConnectorKind::AmericanExpress);
        assert_eq!(bal, Some(-687930));
    }
    use super::*;
    use crate::connectors::store_fetch;

    #[test]
    fn dates() {
        assert_eq!(parse_date("03.04.2025").as_deref(), Some("2025-04-03"));
        assert_eq!(parse_date("03/04/2025").as_deref(), Some("2025-04-03"));
        assert_eq!(
            parse_date("2025-04-03T10:00:00Z").as_deref(),
            Some("2025-04-03")
        );
        assert_eq!(parse_date("3. März 2025").as_deref(), Some("2025-03-03"));
        assert_eq!(parse_date("Mar 3, 2025").as_deref(), Some("2025-03-03"));
    }

    #[test]
    fn amex_csv_charges_become_negative() {
        let csv = "Datum,Beschreibung,Karteninhaber,Konto #,Betrag\n03/04/2025,\"REWE, BERLIN\",A B,-12345,\"23,50\"\n05/04/2025,PAYMENT RECEIVED,A B,-12345,\"-100,00\"\n";
        let p = parse_csv(csv, ConnectorKind::AmericanExpress);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].cents, p[0].text.as_str()), (-2350, "REWE, BERLIN"));
        assert_eq!(p[1].cents, 10000);
    }

    #[test]
    fn signed_csv_semicolon() {
        let csv = "Datum;Beschreibung;Betrag\n03.04.2025;Amazon;-19,99\n";
        let p = parse_csv(csv, ConnectorKind::AmazonVisa);
        assert_eq!(p[0].cents, -1999);
    }

    #[test]
    fn json_any_schema() {
        let b = r#"{"data":{"current_balance":"123,45","transactions":[{"charge_date":"2025-04-03","description":"REWE","amount":23.5,"identifier":"X1"},{"charge_date":"2025-04-04","description":"Refund","amount":-5.0}]}}"#;
        let (p, bal) = parse_json_bodies(&[b.to_string()], ConnectorKind::AmericanExpress);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].cents, -2350);
        assert_eq!(p[1].cents, 500);
        assert_eq!(bal, Some(-12345));
    }

    #[test]
    fn amex_portal_shape() {
        let b = r#"{"summary":{"total_balance":{"amount":"1.234,56"}},"transactions":[{"post_date":"2025-04-03","billing_amount":"23,50","extended_details":{"merchant":{"name":"REWE BERLIN"}},"reference_number":"R1"}],"pending_transactions":[{"charge_date":"2025-04-05","amount":9.9,"description":"PENDING SHOP","identifier":"P1"}]}"#;
        let (p, bal) = parse_json_bodies(&[b.to_string()], ConnectorKind::AmericanExpress);
        assert_eq!(p.len(), 1, "pending ignored while posted exist");
        assert_eq!(
            (p[0].cents, p[0].text.as_str(), p[0].id.as_deref()),
            (-2350, "REWE BERLIN", Some("R1"))
        );
        assert_eq!(bal, Some(-123456));
        // #629: pending charges are never regular bookings, not even without posted ones
        let only_pending = r#"{"pending_transactions":[{"charge_date":"2025-04-05","amount":9.9,"description":"X","identifier":"P1"}]}"#;
        assert!(
            parse_json_bodies(&[only_pending.to_string()], ConnectorKind::AmericanExpress)
                .0
                .is_empty()
        );
    }

    struct FinishedVisaImport {
        summary: SyncSummary,
        history_completed: bool,
    }

    impl Vault {
        #[allow(clippy::too_many_arguments)]
        fn import_and_finish_visa_for_test(
            self: Arc<Self>,
            connection_id: i64,
            json_bodies: Vec<String>,
            card_keys: Vec<String>,
            cards: Vec<PortalCard>,
            dom_rows_json: String,
            target: VisaPortalHistory,
            complete: bool,
        ) -> Result<FinishedVisaImport, CoreError> {
            let result = self.clone().import_amazon_visa_portal_capture(
                connection_id,
                json_bodies,
                card_keys,
                cards,
                dom_rows_json,
                target.clone(),
                complete,
            )?;
            let history_completed = match result.completion {
                Some(completion) => {
                    self.finish_amazon_visa_portal_history(connection_id, target, completion)?
                }
                None => false,
            };
            Ok(FinishedVisaImport {
                summary: result.summary,
                history_completed,
            })
        }
    }

    fn visa_capture(body: String, cursor: Option<&str>) -> VisaPortalPage {
        VisaPortalPage {
            body,
            cursor: cursor.map(str::to_owned),
        }
    }

    fn visa_demo_page(dates: &[&str], next: Option<&str>) -> String {
        serde_json::json!({
            "hasMultipleCards": false,
            "metadata": {"hasPendingRecords": false, "nextCursor": next},
            "elements": dates.iter().map(|date| serde_json::json!({
                "id": date, "date": date, "amount": -12,
                "transactionStatusCode": "LIQUIDATED"
            })).collect::<Vec<_>>()
        })
        .to_string()
    }

    #[test]
    fn visa_portal_history_only_stops_after_an_entire_older_page() {
        let newest = visa_demo_page(&["2026-12-19", "2026-12-10", "2026-12-09"], Some("p2"));
        let older = visa_demo_page(&["2026-12-08", "2026-12-07"], Some("p3"));
        let since = Some("2026-12-10");
        let first = visa_capture(newest.clone(), None);
        let later = |body: String| visa_capture(body, Some("p2"));
        let pair = |body: String| vec![first.clone(), later(body)];
        assert!(
            !visa_page_coverage(std::slice::from_ref(&first), since)
                .unwrap()
                .0
                .reached
        );
        assert!(
            visa_page_coverage(&pair(older.clone()), since)
                .unwrap()
                .0
                .reached
        );
        assert!(
            !visa_page_coverage(&pair(older.clone()), None)
                .unwrap()
                .0
                .reached
        );
        // Both dates are older than the cutoff: only the within-page order is wrong.
        let reversed = visa_demo_page(&["2026-12-07", "2026-12-08"], Some("p3"));
        assert!(
            !visa_page_coverage(&pair(reversed), since)
                .unwrap()
                .0
                .reached
        );
        // An overlapping last row is valid, in descending order.
        let overlap = visa_demo_page(&["2026-12-09", "2026-12-08"], Some("p3"));
        assert!(visa_page_coverage(&pair(overlap), since).unwrap().0.reached);
        let cross_page = visa_demo_page(&["2026-12-09", "2026-12-06"], Some("p3"));
        let unordered_first = visa_capture(
            visa_demo_page(&["2026-12-19", "2026-12-10", "2026-12-08"], Some("p2")),
            None,
        );
        assert!(
            !visa_page_coverage(&[unordered_first, later(cross_page)], since)
                .unwrap()
                .0
                .reached
        );
        let pending = older.replace("LIQUIDATED", "AUTHORIZED");
        assert!(!visa_page_coverage(&pair(pending), since).unwrap().0.reached);
        let multi = older.replace(r#""hasMultipleCards":false"#, r#""hasMultipleCards":true"#);
        assert!(visa_page_coverage(&pair(multi), since).is_err());
        let invalid = older.replace("2026-12-07", "invalid-date");
        assert!(visa_page_coverage(&pair(invalid), since).is_err());
        let with_hold = newest.replacen("LIQUIDATED", "AUTHORIZED", 1).replace(
            r#""hasPendingRecords":false"#,
            r#""hasPendingRecords":true"#,
        );
        let past_hold = vec![visa_capture(with_hold.clone(), None), later(older.clone())];
        assert!(visa_page_coverage(&past_hold, since).unwrap().0.reached);
        assert!(
            !visa_page_coverage(&past_hold, Some("2026-12-01"))
                .unwrap()
                .0
                .reached
        );
        let still_pending = older.replace(
            r#""hasPendingRecords":false"#,
            r#""hasPendingRecords":true"#,
        );
        let still_pending = vec![visa_capture(with_hold, None), later(still_pending)];
        let (coverage, _) = visa_page_coverage(&still_pending, since).unwrap();
        assert!(!coverage.reached && !coverage.exhausted);
        let not_seen = newest.replace(
            r#""hasPendingRecords":false"#,
            r#""hasPendingRecords":true"#,
        );
        let last = visa_demo_page(&["2026-12-08"], None);
        let (coverage, _) =
            visa_page_coverage(&[visa_capture(not_seen, None), later(last.clone())], since)
                .unwrap();
        assert!(!coverage.reached && !coverage.exhausted);
        let full = pair(last.clone());
        let (coverage, _) = visa_page_coverage(&full, since).unwrap();
        assert!(coverage.reached && coverage.exhausted);
        let (coverage, _) = visa_page_coverage(&full, None).unwrap();
        assert!(!coverage.reached && coverage.exhausted);
        let (coverage, _) = visa_page_coverage(&full, Some("2026-12-01")).unwrap();
        assert!(!coverage.reached && coverage.exhausted);
        let terminal_pending = last.replace(
            r#""hasPendingRecords":false"#,
            r#""hasPendingRecords":true"#,
        );
        let (coverage, _) = visa_page_coverage(&pair(terminal_pending), since).unwrap();
        assert!(!coverage.reached && !coverage.exhausted);
        assert!(visa_page_coverage(&pair("{}".into()), since).is_err());
    }

    #[test]
    fn visa_portal_history_requires_a_continuous_cursor_chain() {
        let first = visa_capture(visa_demo_page(&["2026-12-19"], Some("p2")), None);
        let second = visa_capture(visa_demo_page(&["2026-12-10"], Some("p3")), Some("p2"));
        let last = visa_capture(visa_demo_page(&["2026-12-01"], None), Some("p3"));
        let since = Some("2026-12-11");
        assert!(
            visa_page_coverage(&[first.clone(), second.clone(), last.clone()], since)
                .unwrap()
                .0
                .reached
        );
        // Ordered dates and a terminal cursor do not repair an omitted page.
        assert!(visa_page_coverage(&[first.clone(), last.clone()], since).is_err());
        let looped = visa_capture(visa_demo_page(&["2026-12-10"], Some("p2")), Some("p2"));
        assert!(visa_page_coverage(&[first.clone(), looped], since).is_err());
        assert!(visa_page_coverage(&[second, last.clone()], since).is_err());
        let gap = visa_capture("{}".into(), Some("p2"));
        assert!(visa_page_coverage(&[first, gap, last], since).is_err());
        // SMS unlock with no provable link to the terminal page.
        let terminal = visa_capture(visa_demo_page(&["2026-12-19"], None), None);
        let unlinked = visa_capture(visa_demo_page(&["2026-12-01"], None), Some("older"));
        assert!(visa_page_coverage(&[terminal, unlinked], since).is_err());
    }

    #[test]
    fn visa_portal_partial_import_preserves_the_original_cutoff() {
        use crate::dates::{days, today};
        let dir = crate::test_support::TempDir::new("girocrab-visa-retry");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        v.cancel_full_history(conn).unwrap();
        let old = iso(today() - days(60));
        let recent = iso(today() - days(1));
        let body = visa_demo_page(&[old.as_str()], None);
        v.clone()
            .import_portal_capture(conn, vec![body], "[]".into())
            .unwrap();
        let mut bootstrap = v.amazon_visa_portal_history(conn).unwrap();
        assert!(bootstrap.bootstrap());
        assert!(!bootstrap.maximum && bootstrap.since.is_none());
        let initial = visa_demo_page(&[old.as_str()], None);
        let proof = v
            .amazon_visa_portal_history_coverage(
                bootstrap.clone(),
                vec![visa_capture(initial.clone(), None)],
            )
            .unwrap();
        assert!(proof.exhausted && !proof.reached);
        // Model a previously verified listing, followed by a newer file import.
        bootstrap.started_on = old.clone();
        let result = v
            .clone()
            .import_and_finish_visa_for_test(
                conn,
                vec![initial],
                vec![],
                vec![],
                "[]".into(),
                bootstrap,
                true,
            )
            .unwrap();
        assert!(result.history_completed);
        let target = v.amazon_visa_portal_history(conn).unwrap();
        assert_eq!(target.since, Some(iso(today() - days(70))));
        let csv = format!("Datum;Beschreibung;Betrag\n{recent};Test shop;-123,45\n");
        v.clone()
            .import_statement(conn, "demo.csv".into(), csv.into_bytes(), String::new())
            .unwrap();
        let stale = v.amazon_visa_portal_history(conn).unwrap();
        assert_eq!(stale.since, target.since);
        let page = visa_demo_page(&[recent.as_str(), old.as_str()], Some("p2"));
        let older = visa_demo_page(&[iso(today() - days(80)).as_str()], None);
        let store = |target: VisaPortalHistory, complete| {
            let mut bodies = vec![page.clone()];
            if complete {
                let proof = v
                    .amazon_visa_portal_history_coverage(
                        target.clone(),
                        vec![
                            visa_capture(page.clone(), None),
                            visa_capture(older.clone(), Some("p2")),
                        ],
                    )
                    .unwrap();
                assert!(proof.reached);
                bodies.push(older.clone());
            }
            v.clone()
                .import_and_finish_visa_for_test(
                    conn,
                    bodies,
                    vec![],
                    vec![],
                    "[]".into(),
                    target,
                    complete,
                )
                .unwrap()
                .history_completed
        };
        assert!(!store(target.clone(), false));
        assert_eq!(
            v.amazon_visa_portal_history(conn).unwrap().since,
            target.since
        );
        // A sheet opened before the partial import cannot acknowledge it.
        assert!(!store(stale, true));
        let retry = v.amazon_visa_portal_history(conn).unwrap();
        assert_eq!(retry.since, target.since);
        assert!(retry.retry_marker.is_some());
        // Only a successful retry may advance the verified listing day.
        assert!(store(retry, true));
        let next = v.amazon_visa_portal_history(conn).unwrap();
        assert!(next.retry_marker.is_none());
        assert_eq!(next.since, Some(iso(today() - days(10))));
        let logs = v
            .list_sync_log(crate::sync_log::SyncLogFilter::default())
            .unwrap();
        use crate::sync_log::SyncLogOutcome::{Ok as Success, Partial};
        assert_eq!(
            logs.iter().map(|log| log.outcome).collect::<Vec<_>>(),
            vec![Success, Partial, Partial, Success, Success, Success],
        );
    }

    #[test]
    fn visa_verified_empty_maximum_can_complete_without_changing_balance() {
        use crate::connectors::HistoryRange;
        use crate::dates::today;
        let dir = crate::test_support::TempDir::new("girocrab-visa-empty-list");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        let booked = visa_demo_page(&[iso(today()).as_str()], None);
        v.clone()
            .import_portal_capture(conn, vec![booked], "[]".into())
            .unwrap();
        let balance = v.list_accounts().unwrap()[0].balance_cents;
        let empty = visa_demo_page(&[], None);
        let store = |bodies: Vec<String>, keys: Vec<String>, complete| {
            v.clone().import_and_finish_visa_for_test(
                conn,
                bodies,
                keys,
                vec![],
                "[]".into(),
                v.amazon_visa_portal_history(conn).unwrap(),
                complete,
            )
        };

        v.cancel_full_history(conn).unwrap();
        assert!(v.amazon_visa_portal_history(conn).unwrap().bootstrap());
        let bootstrap = store(vec![empty.clone()], vec![], true).unwrap();
        assert!(bootstrap.history_completed);
        assert_eq!(bootstrap.summary.transactions_imported, 0);

        // Neither an unreadable response nor an unverified empty list is sufficient.
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        assert!(store(vec!["{}".into()], vec![], true).is_err());
        assert!(store(vec![empty.clone()], vec![], false).is_err());
        assert!(
            store(
                vec![empty.clone(), empty.clone()],
                vec!["a".into(), "b".into()],
                true,
            )
            .is_err()
        );
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        let target = v.amazon_visa_portal_history(conn).unwrap();
        let coverage = v
            .amazon_visa_portal_history_coverage(target, vec![visa_capture(empty.clone(), None)])
            .unwrap();
        assert!(coverage.exhausted && !coverage.reached);
        let result = store(vec![empty.clone()], vec![], true).unwrap();
        assert!(result.history_completed);
        assert_eq!(result.summary.transactions_imported, 0);
        assert_eq!(v.pending_full_history(conn).unwrap(), None);
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, balance);

        // A keyed empty list must still follow the existing card mapping.
        let base = account_ref(ConnectorKind::AmazonVisa, conn);
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET external_ref = ?1 WHERE connection_id = ?2",
                params![format!("{base}-demo"), conn],
            )
            .unwrap();
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        // An empty capture cannot identify an existing keyed account without
        // a matching key or label. Do not create a second account.
        assert!(store(vec![empty.clone()], vec![], true).is_err());
        assert!(store(vec![empty.clone()], vec!["other".into()], true).is_err());
        assert_eq!(v.list_accounts().unwrap().len(), 1);
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        let keyed = store(vec![empty.clone()], vec!["demo".into()], true).unwrap();
        assert!(keyed.history_completed);
        assert_eq!(v.list_accounts().unwrap().len(), 1);
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, balance);

        // Exhaustion cannot establish a bounded date cutoff.
        v.request_full_history(conn, HistoryRange::Days { days: 90 })
            .unwrap();
        assert!(store(vec![empty], vec!["demo".into()], true).is_err());
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Days { days: 90 })
        );
    }

    #[test]
    fn visa_prepared_import_keeps_retry_until_final_handoff() {
        use crate::connectors::HistoryRange;
        use crate::dates::{days, today};
        use crate::sync_log::{SyncLogFilter, SyncLogOutcome};
        let dir = crate::test_support::TempDir::new("girocrab-visa-late-retry");
        let path = dir.join("v.db").to_string_lossy().to_string();
        let v = Vault::open(path.clone(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        let body = visa_demo_page(&[iso(today() - days(1)).as_str()], None);
        v.clone()
            .import_portal_capture(conn, vec![body.clone()], "[]".into())
            .unwrap();
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        let target = v.amazon_visa_portal_history(conn).unwrap();
        let result = v
            .clone()
            .import_amazon_visa_portal_capture(
                conn,
                vec![body.clone()],
                vec![],
                vec![],
                "[]".into(),
                target.clone(),
                true,
            )
            .unwrap();
        let prepared = result.completion.unwrap();
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        let logs = v.list_sync_log(SyncLogFilter::default()).unwrap();
        assert_eq!(logs.len(), 2);
        assert_eq!(Some(logs[0].id), prepared.log_id);
        assert_eq!(logs[0].outcome, SyncLogOutcome::Partial);
        assert_eq!(logs[1].outcome, SyncLogOutcome::Ok);
        let first_partial_id = logs[0].id;

        // Simulate process termination or lock between storing and close.
        drop(v);
        let v = Vault::open(path, vec![3; 32]).unwrap();
        let retry = v.amazon_visa_portal_history(conn).unwrap();
        assert!(retry.maximum && retry.retry_marker.is_some());

        // A more recent user choice must not be overwritten by the old sheet.
        v.request_full_history(conn, HistoryRange::Days { days: 90 })
            .unwrap();
        assert!(
            !v.finish_amazon_visa_portal_history(conn, target, prepared)
                .unwrap()
        );
        let next = v.amazon_visa_portal_history(conn).unwrap();
        assert!(!next.maximum && next.retry_marker.is_none());
        assert_eq!(next.since, Some(iso(today() - days(90))));

        // A new verified import is still pending until finalisation succeeds.
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        let target = v.amazon_visa_portal_history(conn).unwrap();
        let prepared = v
            .clone()
            .import_amazon_visa_portal_capture(
                conn,
                vec![body],
                vec![],
                vec![],
                "[]".into(),
                target.clone(),
                true,
            )
            .unwrap()
            .completion
            .unwrap();
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        let pending = serde_json::json!({"elements": [
            {"id":"late-hold", "date":iso(today()), "amount":-9,
             "transactionStatusCode":"AUTHORIZED"}
        ]});
        v.clone()
            .import_portal_capture(conn, vec![pending.to_string()], "[]".into())
            .unwrap();
        assert!(
            !v.finish_amazon_visa_portal_history(conn, target.clone(), prepared.clone())
                .unwrap()
        );
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        // Resolve the new hold before the same prepared snapshot may finish.
        let holds = v.portal_unlisted_holds(conn, &[], true).unwrap();
        assert_eq!(holds.len(), 1);
        v.clone()
            .discard_portal_holds(conn, holds.into_iter().map(|hold| hold.id).collect())
            .unwrap();
        let completed_id = prepared.log_id.unwrap();
        assert!(
            v.finish_amazon_visa_portal_history(conn, target, prepared)
                .unwrap()
        );
        assert_eq!(v.pending_full_history(conn).unwrap(), None);
        let logs = v.list_sync_log(SyncLogFilter::default()).unwrap();
        assert_eq!(logs.len(), 4);
        assert_eq!(logs[0].outcome, SyncLogOutcome::Ok); // ordinary capture
        assert_eq!(logs[1].id, completed_id);
        assert_eq!(logs[1].outcome, SyncLogOutcome::Ok);
        assert_eq!(logs[2].id, first_partial_id);
        assert_eq!(logs[2].outcome, SyncLogOutcome::Partial);
    }

    #[test]
    fn visa_reloaded_target_can_finish_but_older_receipt_cannot() {
        use crate::connectors::HistoryRange;
        use crate::dates::today;
        let dir = crate::test_support::TempDir::new("girocrab-visa-reloaded-target");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        let body = visa_demo_page(&[iso(today()).as_str()], None);
        v.clone()
            .import_portal_capture(conn, vec![body.clone()], "[]".into())
            .unwrap();
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        let first = v.amazon_visa_portal_history(conn).unwrap();
        let cached = v.amazon_visa_portal_history(conn).unwrap();
        let prepare = |target: VisaPortalHistory| {
            v.clone()
                .import_amazon_visa_portal_capture(
                    conn,
                    vec![body.clone()],
                    vec![],
                    vec![],
                    "[]".into(),
                    target,
                    true,
                )
                .unwrap()
                .completion
                .unwrap()
        };
        let old = prepare(first.clone());
        let fresh = v.amazon_visa_portal_history(conn).unwrap();
        assert_eq!(fresh.request_instance, cached.request_instance);
        assert_ne!(fresh.retry_marker, cached.retry_marker);
        assert_ne!(fresh.session_id, cached.session_id);
        let new = prepare(fresh.clone());
        assert_ne!(new.receipt, old.receipt);
        assert!(
            !v.finish_amazon_visa_portal_history(conn, first, old)
                .unwrap()
        );
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        assert!(
            v.finish_amazon_visa_portal_history(conn, fresh, new)
                .unwrap()
        );
        assert_eq!(v.pending_full_history(conn).unwrap(), None);
    }

    #[test]
    fn visa_portal_keeps_request_while_stored_holds_remain_unmatched() {
        use crate::connectors::HistoryRange;
        use crate::dates::{days, today};
        let dir = crate::test_support::TempDir::new("girocrab-visa-hold-retry");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        let body = serde_json::json!({"elements": [
            {"id":"demo-booked", "date":iso(today() - days(60)), "amount":-12,
             "transactionStatusCode":"LIQUIDATED"},
            {"id":"demo-hold", "date":iso(today() - days(40)), "amount":-99,
             "transactionStatusCode":"AUTHORIZED"}
        ]});
        v.clone()
            .import_portal_capture(conn, vec![body.to_string()], "[]".into())
            .unwrap();
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        let target = v.amazon_visa_portal_history(conn).unwrap();
        let empty_page = visa_demo_page(&[], None);
        let empty = v
            .clone()
            .import_amazon_visa_portal_capture(
                conn,
                vec![empty_page.clone()],
                vec![],
                vec![],
                "[]".into(),
                target.clone(),
                true,
            )
            .unwrap();
        assert!(empty.completion.is_none());
        assert_eq!(empty.unlisted_holds.len(), 1);
        assert!(
            v.clone()
                .portal_open_holds(conn, vec![empty_page])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        let page = visa_demo_page(&[iso(today()).as_str()], None);
        let store = |target| {
            v.clone()
                .import_and_finish_visa_for_test(
                    conn,
                    vec![page.clone()],
                    vec![],
                    vec![],
                    "[]".into(),
                    target,
                    true,
                )
                .unwrap()
                .history_completed
        };
        assert!(!store(target));
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        let holds = v
            .clone()
            .portal_open_holds(conn, vec![page.clone()])
            .unwrap();
        assert_eq!(holds.len(), 1);
        v.clone()
            .discard_portal_holds(conn, holds.into_iter().map(|hold| hold.id).collect())
            .unwrap();
        assert!(store(v.amazon_visa_portal_history(conn).unwrap()));
        assert_eq!(v.pending_full_history(conn).unwrap(), None);
        assert!(
            v.amazon_visa_portal_history(conn)
                .unwrap()
                .retry_marker
                .is_none()
        );
    }

    #[test]
    fn visa_verified_holds_use_the_actual_keyed_account() {
        use crate::connectors::HistoryRange;
        use crate::dates::{days, today};
        let dir = crate::test_support::TempDir::new("girocrab-visa-keyed-hold");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        let fixtures = serde_json::json!({"elements": [
            {"id":"demo-booked", "date":iso(today() - days(60)), "amount":-12,
             "transactionStatusCode":"LIQUIDATED"},
            {"id":"demo-hold", "date":iso(today() - days(40)), "amount":-99,
             "transactionStatusCode":"AUTHORIZED"}
        ]});
        v.clone()
            .import_portal_capture(conn, vec![fixtures.to_string()], "[]".into())
            .unwrap();
        let base = account_ref(ConnectorKind::AmazonVisa, conn);
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET external_ref = ?1 WHERE connection_id = ?2",
                params![format!("{base}-demo"), conn],
            )
            .unwrap();
        let page = visa_demo_page(&[iso(today()).as_str()], None);
        let bodies = vec![page];
        let holds = v.clone().portal_open_holds(conn, bodies.clone()).unwrap();
        assert_eq!(holds.len(), 1);
        let verified = v.portal_unlisted_holds(conn, &bodies, true).unwrap();
        assert_eq!(verified, holds);
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        let target = v.amazon_visa_portal_history(conn).unwrap();
        let result = v
            .clone()
            .import_and_finish_visa_for_test(
                conn,
                bodies.clone(),
                vec!["demo".into()],
                vec![],
                "[]".into(),
                target,
                true,
            )
            .unwrap();
        assert!(!result.history_completed);
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        assert_eq!(
            v.clone()
                .discard_portal_holds(conn, vec![holds[0].id])
                .unwrap(),
            1
        );
        let retry = v.amazon_visa_portal_history(conn).unwrap();
        let result = v
            .clone()
            .import_and_finish_visa_for_test(
                conn,
                bodies,
                vec!["demo".into()],
                vec![],
                "[]".into(),
                retry,
                true,
            )
            .unwrap();
        assert!(result.history_completed);
        assert_eq!(v.pending_full_history(conn).unwrap(), None);
    }

    #[test]
    fn visa_base_hold_recovery_survives_another_card_account() {
        use crate::dates::{days, today};
        let dir = crate::test_support::TempDir::new("girocrab-visa-base-hold");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let kind = ConnectorKind::AmazonVisa;
        let conn = v
            .add_bank_connection(kind, String::new(), "Test card".into())
            .unwrap();
        let fixtures = serde_json::json!({"elements": [
            {"id":"demo-booked", "date":iso(today() - days(60)), "amount":-12,
             "transactionStatusCode":"LIQUIDATED"},
            {"id":"demo-hold", "date":iso(today() - days(40)), "amount":-99,
             "transactionStatusCode":"AUTHORIZED"}
        ]});
        v.clone()
            .import_portal_capture(conn, vec![fixtures.to_string()], "[]".into())
            .unwrap();
        let reference = format!("{}-other", account_ref(kind, conn));
        let base = v.portal_account(kind, conn).unwrap().unwrap();
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name)
                 SELECT connection_id, group_id, ?1, 'Other test card' FROM accounts WHERE id = ?2",
                params![reference, base],
            )
            .unwrap();
        let bodies = vec![visa_demo_page(&[iso(today()).as_str()], None)];
        let preview = || v.clone().portal_open_holds(conn, bodies.clone()).unwrap();
        let holds = preview();
        assert_eq!(holds.len(), 1);
        assert!(v.portal_unlisted_holds(conn, &bodies, true).is_err());
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET archived_unix = 1 WHERE connection_id = ?1 AND id != ?2",
                params![conn, base],
            )
            .unwrap();
        assert_eq!(preview(), holds);
        assert!(v.portal_unlisted_holds(conn, &bodies, true).is_err());
        assert_eq!(
            v.clone()
                .discard_portal_holds(conn, vec![holds[0].id])
                .unwrap(),
            1
        );
        assert!(preview().is_empty());
    }

    #[test]
    fn visa_unavailable_account_does_not_create_maximum_retry() {
        use crate::connectors::HistoryRange;
        use crate::dates::{days, today};
        let dir = crate::test_support::TempDir::new("girocrab-visa-unavailable");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        let page = visa_demo_page(&[iso(today() - days(3)).as_str()], None);
        v.clone()
            .import_portal_capture(conn, vec![page.clone()], "[]".into())
            .unwrap();
        v.request_full_history(conn, HistoryRange::Days { days: 90 })
            .unwrap();
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET archived_unix = 1 WHERE connection_id = ?1",
                [conn],
            )
            .unwrap();
        let target = v.amazon_visa_portal_history(conn).unwrap();
        assert!(!target.single_account && !target.maximum && target.since.is_none());
        let result = v.clone().import_and_finish_visa_for_test(
            conn,
            vec![page],
            vec![],
            vec![],
            "[]".into(),
            target,
            false,
        );
        assert!(!result.is_ok_and(|r| r.history_completed));
        assert!(
            v.amazon_visa_portal_history(conn)
                .unwrap()
                .retry_marker
                .is_none()
        );
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET archived_unix = NULL WHERE connection_id = ?1",
                [conn],
            )
            .unwrap();
        let target = v.amazon_visa_portal_history(conn).unwrap();
        assert!(!target.maximum);
        assert_eq!(target.since, Some(iso(today() - days(90))));
    }

    #[test]
    fn visa_explicit_choice_replaces_retry_without_reviving_stale_history() {
        use crate::connectors::HistoryRange;
        use crate::dates::{days, today};
        let dir = crate::test_support::TempDir::new("girocrab-visa-change-retry");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        let page = visa_demo_page(&[iso(today() - days(1)).as_str()], None);
        let store = |target, complete| {
            v.clone()
                .import_and_finish_visa_for_test(
                    conn,
                    vec![page.clone()],
                    vec![],
                    vec![],
                    "[]".into(),
                    target,
                    complete,
                )
                .unwrap()
                .history_completed
        };
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        let max = v.amazon_visa_portal_history(conn).unwrap();
        assert!(!store(max.clone(), false));
        assert!(v.amazon_visa_portal_history(conn).unwrap().maximum);
        v.request_full_history(conn, HistoryRange::Days { days: 90 })
            .unwrap();
        let bounded = v.amazon_visa_portal_history(conn).unwrap();
        assert_eq!(bounded.since, Some(iso(today() - days(90))));
        assert!(!store(max, true));
        let after_stale = v.amazon_visa_portal_history(conn).unwrap();
        assert!(!after_stale.maximum);
        assert!(after_stale.retry_marker.is_none());
        assert!(!store(bounded.clone(), false));
        v.cancel_full_history(conn).unwrap();
        assert!(!store(bounded, true));
        let next = v.amazon_visa_portal_history(conn).unwrap();
        assert!(next.request.is_none() && next.retry_marker.is_none());
        assert!(next.bootstrap());
        assert!(!next.maximum && next.since.is_none());
        let failed = v.clone().import_and_finish_visa_for_test(
            conn,
            vec![],
            vec![],
            vec![],
            "[]".into(),
            next,
            false,
        );
        assert!(failed.is_err());
        let retry = v.amazon_visa_portal_history(conn).unwrap();
        assert!(retry.bootstrap() && !retry.maximum);
        let marker = retry.retry_marker.unwrap();
        assert_eq!(
            crate::connectors::history::visa_retry_bound(&marker),
            "unverified"
        );
        let logs = v
            .list_sync_log(crate::sync_log::SyncLogFilter::default())
            .unwrap();
        assert_eq!(logs[0].outcome, crate::sync_log::SyncLogOutcome::Error);
    }

    #[test]
    fn visa_portal_history_period_and_request_lifecycle() {
        use crate::connectors::HistoryRange;
        use crate::dates::{days, today};
        let dir = crate::test_support::TempDir::new("girocrab-visa-history");
        let v = Vault::open(dir.join("v.db").to_string_lossy().to_string(), vec![3; 32]).unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "Test card".into())
            .unwrap();
        for n in [90, 365, 730] {
            v.request_full_history(conn, HistoryRange::Days { days: n })
                .unwrap();
            let target = v.amazon_visa_portal_history(conn).unwrap();
            assert_eq!(target.since, Some(iso(today() - days(i64::from(n)))));
        }
        let target = v.amazon_visa_portal_history(conn).unwrap();
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        let finish = |request: String, instance: Option<String>| {
            crate::connectors::history::finish_visa(
                &v.db().unwrap(),
                conn,
                &request,
                instance.as_deref(),
            )
            .unwrap();
        };
        finish(target.request.unwrap(), target.request_instance);
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        let first_max = v.amazon_visa_portal_history(conn).unwrap();
        assert!(first_max.since.is_none() && first_max.maximum);
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        let second_max = v.amazon_visa_portal_history(conn).unwrap();
        assert_ne!(first_max.request_instance, second_max.request_instance);
        finish("max".into(), first_max.request_instance);
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        finish("max".into(), second_max.request_instance.clone());
        assert_eq!(v.pending_full_history(conn).unwrap(), None);
        assert_eq!(
            v.amazon_visa_portal_history(conn).unwrap().request_instance,
            second_max.request_instance
        );
        // A request from a pre-instance vault is also superseded by a new save.
        v.set_setting(format!("sync.history.instance.{conn}"), String::new())
            .unwrap();
        v.set_setting(format!("sync.history.{conn}"), "max".into())
            .unwrap();
        let legacy = v.amazon_visa_portal_history(conn).unwrap();
        assert!(legacy.request_instance.is_none());
        v.request_full_history(conn, HistoryRange::Maximum).unwrap();
        finish("max".into(), legacy.request_instance);
        assert_eq!(
            v.pending_full_history(conn).unwrap(),
            Some(HistoryRange::Maximum)
        );
        let current = v.amazon_visa_portal_history(conn).unwrap();
        finish("max".into(), current.request_instance);
        assert_eq!(v.pending_full_history(conn).unwrap(), None);
        v.set_setting("sync.days_back".into(), "365".into())
            .unwrap();
        assert_eq!(
            v.amazon_visa_portal_history(conn).unwrap().since,
            Some(iso(today() - days(365)))
        );

        let body = serde_json::json!({"elements": [
            {"id": "T1", "date": iso(today() - days(3)), "amount": -12,
             "transactionStatusCode": "LIQUIDATED"},
            {"id": "T2", "date": iso(today()), "amount": -1,
             "transactionStatusCode": "AUTHORIZED"}
        ]});
        v.clone()
            .import_portal_capture(conn, vec![body.to_string()], "[]".into())
            .unwrap();
        let bootstrap = v.amazon_visa_portal_history(conn).unwrap();
        assert!(bootstrap.bootstrap());
        let db = v.db().unwrap();
        let account = sole_visa_account(&db, conn).unwrap().unwrap();
        use crate::connectors::history;
        let listed_on = iso(today() - days(3));
        history::record_visa_verified(&db, conn, account, &listed_on).unwrap();
        drop(db);
        let target = v.amazon_visa_portal_history(conn).unwrap();
        assert_eq!(target.since, Some(iso(today() - days(13))));
        assert!(target.known_account.is_some());
        // A different card with no known booking cannot use the old account's cutoff.
        let page = |id: &str| {
            serde_json::json!({
                "hasMultipleCards": false,
                "metadata": {"hasPendingRecords": false},
                "elements": [{"id": id, "date": iso(today() - days(20)), "amount": -12}]
            })
            .to_string()
        };
        let unlinked = v
            .amazon_visa_portal_history_coverage(
                target.clone(),
                vec![
                    visa_capture(page("T1"), None),
                    visa_capture(page("older"), Some("unlinked")),
                ],
            )
            .unwrap();
        assert!(unlinked.restart_needed && !unlinked.reached && !unlinked.exhausted);
        // Initial transport/shape failures never prove coverage, but one
        // fresh document can independently establish the full cursor chain.
        for broken in [
            "{}",
            "not JSON",
            r#"{"hasMultipleCards":false,"elements":[]}"#,
            r#"{"hasMultipleCards":null,"elements":[]}"#,
        ] {
            let proof = v
                .amazon_visa_portal_history_coverage(
                    target.clone(),
                    vec![visa_capture(broken.into(), None)],
                )
                .unwrap();
            assert!(proof.restart_needed && !proof.reached && !proof.exhausted);
        }
        let multiple = v
            .amazon_visa_portal_history_coverage(
                target.clone(),
                vec![visa_capture(r#"{"hasMultipleCards":true}"#.into(), None)],
            )
            .unwrap();
        assert!(!multiple.restart_needed && !multiple.reached && !multiple.exhausted);
        let other = v
            .amazon_visa_portal_history_coverage(
                target.clone(),
                vec![visa_capture(page("other"), None)],
            )
            .unwrap();
        assert!(!other.reached && !other.exhausted);
        let known = serde_json::json!({
            "hasMultipleCards": false,
            "metadata": {"hasPendingRecords": false, "nextCursor":"p2"},
            "elements": [{"id":"T1", "date":iso(today() - days(3)), "amount":-12}]
        });
        assert!(
            v.amazon_visa_portal_history_coverage(
                target,
                vec![
                    visa_capture(known.to_string(), None),
                    visa_capture(page("older"), Some("p2")),
                ],
            )
            .unwrap()
            .reached
        );
    }

    #[test]
    fn openbank_portal_shape() {
        let b = r#"{"movements":[{"operationDate":"2025-04-03","amount":{"value":-19.99,"currency":"EUR"},"concept":"AMAZON.DE"},{"bookingDate":"2025-04-04","amount":50,"merchantName":"Einzahlung"}]}"#;
        let (p, _) = parse_json_bodies(&[b.to_string()], ConnectorKind::AmazonVisa);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].cents, p[0].text.as_str()), (-1999, "AMAZON.DE"));
        assert_eq!(p[1].cents, 5000);
    }

    #[test]
    fn openbank_card_transactions_shape() {
        // shape of kunden.openbankpay.com …/cards/transactions (invented values)
        let page1 = r#"{"elements":[{"id":"T1","date":"2025-04-03","dateTime":"2025-04-03T10:15:00Z","description":"BEISPIEL SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"merchantDetails":{"id":"M1","name":"Beispiel Shop"},"transactionStatusCode":"LIQUIDATED"},{"id":"T2","date":"2025-04-04","description":"GUTSCHRIFT","amounts":[{"currency":"EUR","totalAmount":50}]}],"hasMultipleCards":false,"metadata":{"hasPendingRecords":false,"nextCursor":"c1"}}"#;
        // next page overlaps by one booking
        let page2 = r#"{"elements":[{"id":"T2","date":"2025-04-04","description":"GUTSCHRIFT","amounts":[{"currency":"EUR","totalAmount":50}]},{"id":"T3","date":"2025-03-30","description":"ANDERER SHOP","amounts":[{"currency":"EUR","totalAmount":-5.5}]}],"metadata":{"hasPendingRecords":false}}"#;
        let position = r#"{"cards":[{"currentBalance":-123.45,"availableAmount":856.56,"currentAmountAuthorized":143.44,"limit":1000}]}"#;
        let (p, bal) = parse_json_bodies(
            &[page1.into(), page2.into(), position.into()],
            ConnectorKind::AmazonVisa,
        );
        assert_eq!(p.len(), 3, "overlapping page deduplicated by id");
        assert_eq!(
            (
                p[0].date.as_str(),
                p[0].cents,
                p[0].text.as_str(),
                p[0].id.as_deref()
            ),
            ("2025-04-03", -1999, "BEISPIEL SHOP", Some("T1"))
        );
        assert_eq!(p[1].cents, 5000);
        assert_eq!(p[2].cents, -550);
        assert_eq!(bal, Some(-12345));
    }

    #[test]
    fn openbank_explicit_authorization_status_is_not_a_posted_booking() {
        let body = r#"{"elements":[{"id":"T1","date":"2025-04-03","description":"BEISPIEL SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"transactionStatusCode":"AUTHORIZED"},{"id":"T2","date":"2025-04-04","description":"BEISPIEL SHOP","amounts":[{"currency":"EUR","totalAmount":-5.50}],"transactionStatusCode":"LIQUIDATED"}]}"#;
        let capture = parse_capture(&[body.into()], ConnectorKind::AmazonVisa);
        assert_eq!(capture.pending.len(), 1);
        assert_eq!(capture.pending[0].id.as_deref(), Some("T1"));
        assert_eq!(capture.posted.len(), 1);
        assert_eq!(capture.posted[0].id.as_deref(), Some("T2"));
    }

    #[test]
    fn openbank_current_balance_wins_over_statements() {
        let statement = r#"{"statementBalanceAmount":456.78}"#;
        let position = r#"{"cards":[{"currentBalance":-123.45,"availableAmount":856.56,"currentAmountAuthorized":143.44,"limit":1000,"statementBalanceAmount":456.78}]}"#;
        let kind = ConnectorKind::AmazonVisa;
        for bodies in [
            vec![statement.into(), position.into()],
            vec![position.into(), statement.into()],
            vec![position.into()],
        ] {
            assert_eq!(parse_json_bodies(&bodies, kind).1, Some(-12345));
        }
        assert_eq!(parse_json_bodies(&[statement.into()], kind).1, None);
    }

    #[test]
    fn openbank_ignores_statement_current_balance() {
        // Shape of a paid statement in the Open Bank statements list, with invented values.
        // Its composeData.currentBalance is the amount at the old closing date.
        let statement = r#"{"elements":[{"statementDate":"2025-03-24","statementStatus":"PAID","composeData":{"documentDate":"2025-03-25","settlementPeriod":"2025-03-24","currentBalance":456.78,"availableBalance":543.22,"creditLimit":1000}}]}"#;
        let position = r#"{"cards":[{"currentBalance":-123.45,"availableAmount":856.56,"currentAmountAuthorized":143.44,"limit":1000}]}"#;
        let composed = r#"{"composeData":{"currentBalance":456.78,"availableBalance":543.22}}"#;
        let detail = r#"{"documentDate":"2025-03-25","settlementPeriod":"2025-03-24","currentBalance":456.78,"availableBalance":543.22}"#;
        let kind = ConnectorKind::AmazonVisa;
        for body in [statement, composed, detail] {
            assert_eq!(parse_json_bodies(&[body.into()], kind).1, None);
            assert_eq!(
                parse_json_bodies(&[position.into(), body.into()], kind).1,
                Some(-12345)
            );
            assert_eq!(
                parse_json_bodies(&[body.into(), position.into()], kind).1,
                Some(-12345)
            );
        }
        let combined = format!(r#"{{"statementList":{statement},"position":{position}}}"#);
        assert_eq!(parse_json_bodies(&[combined], kind).1, Some(-12345));
    }

    #[test]
    fn openbank_current_balance_updates_and_accepts_zero() {
        let position = r#"{"cards":[{"currentBalance":-123.45,"availableAmount":856.56,"currentAmountAuthorized":143.44,"limit":1000}]}"#;
        let paid = r#"{"cards":[{"currentBalance":0,"availableAmount":1000,"currentAmountAuthorized":0,"limit":1000}]}"#;
        let incomplete = r#"{"cards":[{"currentBalance":null,"availableAmount":1000,"currentAmountAuthorized":0,"limit":1000}]}"#;
        let credit = r#"{"cards":[{"currentBalance":12.34,"availableAmount":1012.34,"currentAmountAuthorized":-12.34,"limit":1000}]}"#;
        let placeholder = r#"{"currentBalance":0}"#;
        let kind = ConnectorKind::AmazonVisa;
        assert_eq!(
            parse_json_bodies(
                &[position.into(), incomplete.into(), placeholder.into()],
                kind,
            )
            .1,
            Some(-12345)
        );
        assert_eq!(
            parse_json_bodies(&[position.into(), paid.into(), incomplete.into()], kind).1,
            Some(0)
        );
        assert_eq!(parse_json_bodies(&[incomplete.into()], kind).1, None);
        assert_eq!(
            parse_json_bodies(&[paid.into(), credit.into()], kind).1,
            Some(1234)
        );
    }

    #[test]
    fn openbank_credit_metadata_stays_with_its_live_overview() {
        let kind = ConnectorKind::AmazonVisa;
        let old = r#"{"statementDate":"2025-03-24","statementStatus":"PAID","composeData":{"currentBalance":999,"availableAmount":1,"currentAmountAuthorized":999,"limit":1000}}"#;
        let stray = r#"{"currentBalance":777,"limit":999}"#;
        let position = r#"{"cards":[{"currentBalance":-123.45,"availableAmount":856.56,"currentAmountAuthorized":143.44,"limit":1000,"lastStmtBalance":700,"statementBalance":800,"totalCycleAmountToDate":900}]}"#;
        let zero = r#"{"cards":[{"currentBalance":-990,"availableAmount":0,"currentAmountAuthorized":1000,"limit":1000}]}"#;
        let invalid = r#"{"cards":[{"currentBalance":null,"availableAmount":false,"currentAmountAuthorized":null,"limit":-1}]}"#;
        // Observe through the existing import and account APIs, so this test
        // also builds on the unmodified base for Fix-Proof.
        let dir = crate::test_support::TempDir::new("girocrab-openbank-credit");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(kind, String::new(), "Amazon Visa".into())
            .unwrap();
        let tx = r#"{"elements":[{"id":"T1","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}]}]}"#;
        let fetch = |mut bodies: Vec<String>| {
            bodies.push(tx.into());
            v.clone()
                .import_portal_capture(conn, bodies, "[]".into())
                .unwrap();
            let accounts = v.list_accounts().unwrap();
            assert_eq!(accounts.len(), 1);
            let a = &accounts[0];
            (
                a.balance_cents,
                a.available_credit_cents,
                a.credit_limit_cents,
            )
        };
        assert_eq!(fetch(vec![stray.into(), old.into()]), (-1999, None, None));
        assert_eq!(
            fetch(vec![
                stray.into(),
                position.into(),
                old.into(),
                invalid.into()
            ]),
            (-12345, Some(85656), Some(100000))
        );
        assert_eq!(
            fetch(vec![position.into(), zero.into(), old.into()]),
            (-99000, Some(0), Some(100000))
        );
    }

    /// Card overview with invented amounts; `None` = the portal sends null.
    fn visa_position(balance: &str, used: Option<&str>, available: Option<&str>) -> String {
        let (used, available) = (used.unwrap_or("null"), available.unwrap_or("null"));
        format!(
            r#"{{"cards":[{{"currentBalance":{balance},"currentAmountAuthorized":{used},"availableAmount":{available},"limit":1000}}]}}"#
        )
    }

    fn visa_authorization(amount: &str) -> String {
        format!(
            r#"{{"elements":[{{"id":"H1","date":"2025-04-04","description":"MUSTER SHOP","amounts":[{{"currency":"EUR","totalAmount":{amount}}}],"transactionStatusCode":"AUTHORIZED"}}]}}"#
        )
    }

    // #3916: some portals send the open amount as a positive number.
    #[test]
    fn openbank_open_amount_is_a_debt_whatever_sign_the_portal_sends() {
        let kind = ConnectorKind::AmazonVisa;
        let dir = crate::test_support::TempDir::new("girocrab-openbank-sign");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(kind, String::new(), "Amazon Visa".into())
            .unwrap();
        let tx = r#"{"elements":[{"id":"T1","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-123.45}]}]}"#;
        let fetch = || {
            let position = visa_position("123.45", Some("123.45"), Some("876.55"));
            v.clone()
                .import_portal_capture(conn, vec![position, tx.into()], "[]".into())
                .unwrap();
            let accounts = v.list_accounts().unwrap();
            assert_eq!(accounts.len(), 1);
            accounts[0].clone()
        };
        let account = fetch();
        assert_eq!(account.balance_cents, -12345);

        // A vault that already holds the wrong sign, with a note of the user's.
        {
            let db = v.db().unwrap();
            db.execute("UPDATE accounts SET balance_cents = 12345", [])
                .unwrap();
            db.execute("UPDATE transactions SET note = 'eigene Notiz'", [])
                .unwrap();
        }
        assert_eq!(fetch().balance_cents, -12345);
        let bookings: Vec<String> = v
            .db()
            .unwrap()
            .prepare("SELECT note FROM transactions WHERE deleted_ms IS NULL")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(bookings, ["eigene Notiz"]);

        let days = v.balance_history(vec![account.id], 2).unwrap();
        assert_eq!(days.last().unwrap().balance_cents, -12345);
        let wealth = v
            .wealth_history(vec![], vec![], vec![], vec![account.id], 2)
            .unwrap();
        let today = wealth.last().unwrap();
        assert_eq!(
            (
                today.card_credit_cents,
                today.liabilities_cents,
                today.net_cents
            ),
            (0, -12345, -12345)
        );
    }

    #[test]
    fn openbank_credit_needs_evidence() {
        let balance = |bodies: &[String]| parse_json_bodies(bodies, ConnectorKind::AmazonVisa).1;
        for sent in ["12.34", "-12.34"] {
            // Nothing used: a real credit, whichever way it is sent.
            let credit = visa_position(sent, Some("-12.34"), Some("1012.34"));
            assert_eq!(balance(&[credit]), Some(1234));
            // A credit with larger authorizations: 7.66 used - 20 pending = -12.34.
            let outweighed = visa_position(sent, Some("7.66"), Some("992.34"));
            let hold = visa_authorization("-20");
            assert_eq!(balance(&[outweighed.clone(), hold.clone()]), Some(1234));
            assert_eq!(balance(&[hold, outweighed.clone()]), Some(1234));
            // Without the matching authorizations it stays unclear: owed.
            assert_eq!(balance(std::slice::from_ref(&outweighed)), Some(-1234));
            let other = visa_authorization("-19");
            assert_eq!(balance(&[outweighed, other]), Some(-1234));
            // A debt with a larger refund pending: -7.66 used + 20 refund = 12.34.
            let refunded = visa_position(sent, Some("-7.66"), Some("1007.66"));
            let refund = visa_authorization("20");
            assert_eq!(balance(&[refunded, refund]), Some(-1234));
            // Booked debt plus authorizations: 32.34 used - 20 pending = 12.34.
            let owed = visa_position(sent, Some("32.34"), Some("967.66"));
            assert_eq!(balance(&[owed, visa_authorization("-20")]), Some(-1234));
            // One of the two used figures is missing: the other one decides.
            let no_used = visa_position(sent, None, Some("1012.34"));
            assert_eq!(balance(&[no_used]), Some(1234));
            let no_available = visa_position(sent, Some("-12.34"), None);
            assert_eq!(balance(&[no_available]), Some(1234));
            // They disagree, or both are missing: owed.
            let disagree = visa_position(sent, Some("-12.34"), Some("900"));
            assert_eq!(balance(&[disagree]), Some(-1234));
            assert_eq!(balance(&[visa_position(sent, None, None)]), Some(-1234));
        }
        let paid = visa_position("0", Some("20"), Some("980"));
        assert_eq!(balance(&[paid]), Some(0));
    }

    #[test]
    fn openbank_credit_evidence_comes_from_the_newest_list() {
        let balance = |bodies: &[&str]| {
            let bodies: Vec<String> = bodies.iter().map(|b| b.to_string()).collect();
            parse_json_bodies(&bodies, ConnectorKind::AmazonVisa).1
        };
        let row = |id: &str, amount: &str, status: &str| {
            format!(
                r#"{{"id":"{id}","date":"2025-04-04","description":"MUSTER SHOP","amounts":[{{"currency":"EUR","totalAmount":{amount}}}],"transactionStatusCode":"{status}"}}"#
            )
        };
        let first = |rows: &str, next: &str| {
            format!(
                r#"{{"elements":[{rows}],"hasMultipleCards":false,"metadata":{{"nextCursor":{next}}}}}"#
            )
        };
        let more =
            |rows: &str| format!(r#"{{"elements":[{rows}],"metadata":{{"nextCursor":null}}}}"#);
        let hold = row("H1", "-20", "AUTHORIZED");
        let posted = row("T1", "-10", "LIQUIDATED");
        for sent in ["10", "-10"] {
            // 10 used - 20 pending = -10: a credit, but only while the 20 are pending.
            let position = visa_position(sent, Some("10"), Some("990"));
            let position = position.as_str();
            for next in ["null", r#""c1""#] {
                let old = first(&hold, next);
                assert_eq!(balance(&[&old, position]), Some(1000));
                // Released or posted under another id: the reloaded list lacks it.
                for rows in [posted.as_str(), ""] {
                    let new = first(rows, "null");
                    assert_eq!(balance(&[&old, position, &new, position]), Some(-1000));
                }
            }
            // All pages of one list count, a row repeated by the next page once.
            let part = row("H1", "-15", "AUTHORIZED");
            let rest = format!("{part},{}", row("H2", "-5", "AUTHORIZED"));
            let (page1, page2) = (first(&part, r#""c1""#), more(&rest));
            assert_eq!(balance(&[&page1, &page2, position]), Some(1000));
            // The statement list in between is not a transaction list.
            let statements =
                r#"{"elements":[{"statementDate":"2025-03-24","statementStatus":"PAID"}]}"#;
            assert_eq!(balance(&[&page1, statements, &page2, position]), Some(1000));
        }
    }

    #[test]
    fn openbank_list_pages_are_told_from_reloads() {
        let balance = |bodies: &[&str]| {
            let bodies: Vec<String> = bodies.iter().map(|b| b.to_string()).collect();
            parse_json_bodies(&bodies, ConnectorKind::AmazonVisa).1
        };
        // (id, day, amount, status); every page carries the card flag.
        let page = |rows: &[(&str, u32, &str, &str)], next: &str| {
            let rows: Vec<String> = rows
                .iter()
                .map(|(id, day, amount, status)| {
                    format!(
                        r#"{{"id":"{id}","date":"2025-04-{day:02}","description":"MUSTER SHOP","amounts":[{{"currency":"EUR","totalAmount":{amount}}}],"transactionStatusCode":"{status}"}}"#
                    )
                })
                .collect();
            format!(
                r#"{{"elements":[{}],"hasMultipleCards":false,"metadata":{{"nextCursor":{next}}}}}"#,
                rows.join(",")
            )
        };
        let (open, booked, next) = ("AUTHORIZED", "LIQUIDATED", r#""c1""#);
        for sent in ["10", "-10"] {
            // 10 used - 20 pending = -10: a credit.
            let credit = visa_position(sent, Some("10"), Some("990"));
            // -10 used + 20 refund pending = 10: a debt.
            let debt = visa_position(sent, Some("-10"), Some("1010"));

            // Older pages belong to the list although they carry the flag too.
            let page1 = page(&[("H1", 4, "-15", open), ("T1", 3, "-1", booked)], next);
            let page2 = page(&[("H2", 2, "-5", open), ("T2", 1, "-1", booked)], "null");
            assert_eq!(balance(&[&page1, &page2, &credit]), Some(1000));
            let refund = page(&[("R", 4, "20", open), ("T1", 3, "-1", booked)], next);
            let older = page(&[("T2", 1, "-1", booked)], "null");
            assert_eq!(balance(&[&refund, &older, &debt]), Some(-1000));
            assert_eq!(balance(&[&refund, &page(&[], "null"), &debt]), Some(-1000));

            // A reload shows T1 again, but no longer H1.
            let stale = page(&[("H1", 4, "-20", open), ("T1", 3, "-1", booked)], next);
            let reload = page(&[("T1", 3, "-1", booked), ("T2", 1, "-1", booked)], next);
            assert_eq!(balance(&[&stale, &credit]), Some(1000));
            assert_eq!(balance(&[&stale, &reload, &credit]), Some(-1000));
            // Unchanged, it is the same evidence.
            assert_eq!(balance(&[&stale, &stale, &credit]), Some(1000));

            // The refund was read as booked in an earlier list, now it is pending.
            for next in ["null", next] {
                let before = page(&[("R", 4, "20", booked)], next);
                let now = page(&[("R", 4, "20", open)], "null");
                assert_eq!(balance(&[&before, &now, &debt]), Some(-1000));
            }
        }
    }

    #[test]
    fn openbank_derived_history_requires_local_fresh_credit_observation() {
        let dir = crate::test_support::TempDir::new("girocrab-openbank-credit-freshness");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let kind = ConnectorKind::AmazonVisa;
        let conn = v
            .add_bank_connection(kind, String::new(), "Amazon Visa".into())
            .unwrap();
        let booking = Parsed {
            date: "2025-04-03".into(),
            text: "MUSTER SHOP".into(),
            cents: -2000,
            id: Some("T1".into()),
            ..Default::default()
        };
        // The portal only accepts credit metadata alongside a reported balance.
        // Exercise the derived-balance persistence contract using a fetch result
        // with issuer credit metadata, rather than an incomplete portal overview.
        let fetch = |limit: Option<i64>| {
            let mut data = to_fetch(
                conn,
                "Amazon Visa",
                kind,
                vec![booking.clone()],
                vec![],
                None,
            );
            CardCredit {
                available: Some(75_000),
                limit,
            }
            .add_to(&mut data, &account_ref(kind, conn));
            store_fetch(&v, kind, conn, data).unwrap();
        };
        fetch(Some(100_000));
        let a = v.list_accounts().unwrap().remove(0);
        assert!(a.balance_derived);
        assert_eq!(a.balance_cents, -2000);
        assert_eq!(a.available_credit_cents, Some(75_000));
        assert_eq!(a.credit_limit_cents, Some(100_000));
        let history = || v.balance_history_with_visa(vec![a.id], 2, false).unwrap();
        assert_eq!(history().contributions.len(), 1);
        assert_eq!(history().contributions[0].used_cents, 25_000);

        // A later booking date or a newer synced fetch time is not evidence that
        // the locally cached issuer amounts were read again.
        let today = crate::dates::today();
        let yesterday = crate::dates::iso(today - crate::dates::days(1));
        let key = format!("amazon_visa.credit_observation_date.{}", a.id);
        {
            let db = v.db().unwrap();
            Vault::set_setting_inner(&db, &key, &yesterday).unwrap();
            db.execute(
                "UPDATE accounts SET balance_date = ?2, last_fetch_unix = strftime('%s','now')
                   WHERE id = ?1",
                rusqlite::params![a.id, crate::dates::iso(today)],
            )
            .unwrap();
        }
        let stale = history();
        assert!(stale.contributions.is_empty());
        assert_eq!(stale.points.last().unwrap().balance_cents, -2000);

        // Old vaults without an observation date also fall back to booked history.
        Vault::set_setting_inner(&v.db().unwrap(), &key, "").unwrap();
        assert!(history().contributions.is_empty());
        fetch(Some(100_000));
        assert_eq!(history().contributions.len(), 1);

        // A partial report must not renew the date using a retained credit limit.
        fetch(None);
        let partial = v.list_accounts().unwrap().remove(0);
        assert!(partial.balance_derived);
        assert_eq!(partial.available_credit_cents, Some(75_000));
        assert_eq!(partial.credit_limit_cents, Some(100_000));
        assert!(history().contributions.is_empty());
        fetch(Some(100_000));
        assert_eq!(history().contributions.len(), 1);
    }

    #[test]
    fn openbank_reclassifies_an_old_authorization_without_duplicating_it() {
        let dir = crate::test_support::TempDir::new("girocrab-openbank-authorization");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let kind = ConnectorKind::AmazonVisa;
        let conn = v
            .add_bank_connection(kind, String::new(), "Amazon Visa".into())
            .unwrap();
        let old = r#"{"elements":[{"id":"T1","date":"2025-04-03","description":"BEISPIEL SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}]}]}"#;
        let pending = r#"{"elements":[{"id":"T1","date":"2025-04-03","description":"BEISPIEL SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"transactionStatusCode":"AUTHORIZED"}]}"#;
        let position = r#"{"cards":[{"currentBalance":-123.45,"availableAmount":856.56,"currentAmountAuthorized":143.44,"limit":1000}]}"#;
        v.clone()
            .import_portal_capture(conn, vec![old.into(), position.into()], "[]".into())
            .unwrap();
        let old_id: i64 = {
            let db = v.db().unwrap();
            db.execute(
                "UPDATE transactions SET note = 'Beispielnotiz' WHERE external_id = 'id:T1'",
                [],
            )
            .unwrap();
            db.query_row(
                "SELECT id FROM transactions WHERE external_id = 'id:T1'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        // A peer still has the old booked identity. Both merge directions must
        // retain only the hold, not revive the obsolete booking.
        let peer_path = dir.join("peer.db").to_string_lossy().to_string();
        v.write_snapshot(peer_path.clone()).unwrap();
        for _ in 0..2 {
            v.clone()
                .import_portal_capture(conn, vec![pending.into(), position.into()], "[]".into())
                .unwrap();
        }
        let peer = Vault::open(peer_path, vec![3u8; 32]).unwrap();
        v.merge_peer_snapshot(peer.file_path()).unwrap();
        peer.merge_peer_snapshot(v.file_path()).unwrap();
        let peer_live: String = peer
            .db()
            .unwrap()
            .query_row(
                "SELECT group_concat(external_id) FROM transactions WHERE deleted_ms IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(peer_live, format!("{HOLD_PREFIX}id:T1"));
        let accounts = v.list_accounts().unwrap();
        assert_eq!(accounts[0].balance_cents, -12345);
        assert_eq!(accounts[0].available_credit_cents, Some(85656));
        assert_eq!(accounts[0].credit_limit_cents, Some(100000));
        let db = v.db().unwrap();
        let (id, ext, note): (i64, String, String) = db
            .query_row(
                "SELECT id, external_id, note FROM transactions WHERE deleted_ms IS NULL",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_ne!(id, old_id);
        let withdrawn: bool = db
            .query_row(
                "SELECT deleted_ms = -advanzia_hold_ms AND advanzia_hold_ms < 0
               FROM transactions WHERE id = ?1",
                [old_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(withdrawn);
        assert_eq!(ext, format!("{HOLD_PREFIX}id:T1"));
        assert_eq!(note, "Beispielnotiz");
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM transactions WHERE deleted_ms IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn openbank_repairs_existing_duplicate_and_revives_it_when_posted() {
        let dir = crate::test_support::TempDir::new("girocrab-openbank-duplicate");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let kind = ConnectorKind::AmazonVisa;
        let conn = v
            .add_bank_connection(kind, String::new(), "Amazon Visa".into())
            .unwrap();
        let position = r#"{"cards":[{"currentBalance":-123.45,"availableAmount":856.56,"currentAmountAuthorized":143.44,"limit":1000}]}"#;
        let old = r#"{"elements":[
            {"id":"T1","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}]},
            {"id":"T2","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}]},
            {"id":"T3","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}]},
            {"id":"T4","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}]}
        ]}"#;
        let pending = r#"{"elements":[
            {"id":"T1","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"transactionStatusCode":"AUTHORIZED"},
            {"id":"T2","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"transactionStatusCode":"AUTHORIZED"},
            {"id":"T3","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"transactionStatusCode":"LIQUIDATED"},
            {"id":"T4","date":"2025-04-04","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"transactionStatusCode":"LIQUIDATED"}
        ]}"#;
        v.clone()
            .import_portal_capture(conn, vec![old.into(), position.into()], "[]".into())
            .unwrap();
        // Reproduce a vault that already imported both forms before the repair.
        {
            let db = v.db().unwrap();
            db.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                    amount_cents, currency, counterparty, booking_text)
                 SELECT account_id, 'pending-hold-portal-' || external_id, booking_date,
                    value_date, amount_cents, currency, counterparty, 'Kartenumsatz (vorgemerkt)'
                   FROM transactions WHERE external_id IN ('id:T1', 'id:T2', 'id:T4')",
                [],
            )
            .unwrap();
            // A checked booking and synced field stamps are not independent
            // bookings. Preserve them on the surviving authorization.
            db.execute(
                "UPDATE transactions SET checked = 1, checked_ms = 100, note_ms = 100,
                        text_ms = 100, date_ms = 100, amount_ms = 100,
                        splits_ms = 100, tags_ms = 100, salary_flag = 0
                   WHERE external_id = 'id:T1'",
                [],
            )
            .unwrap();
            db.execute(
                "UPDATE transactions SET note = 'Geschützte Notiz' WHERE external_id = 'id:T2'",
                [],
            )
            .unwrap();
            db.execute(
                "UPDATE transactions SET note = 'Andere Notiz'
                   WHERE external_id = 'pending-hold-portal-id:T2'",
                [],
            )
            .unwrap();
        }
        let live_ids = || {
            let db = v.db().unwrap();
            let mut q = db
                .prepare("SELECT external_id FROM transactions WHERE deleted_ms IS NULL ORDER BY external_id")
                .unwrap();
            let rows = q.query_map([], |r| r.get::<_, String>(0)).unwrap();
            rows.collect::<Result<Vec<_>, _>>().unwrap()
        };
        for _ in 0..2 {
            v.clone()
                .import_portal_capture(conn, vec![pending.into(), position.into()], "[]".into())
                .unwrap();
            assert_eq!(
                live_ids(),
                [
                    "id:T2",
                    "id:T3",
                    "id:T4",
                    "pending-hold-portal-id:T1",
                    "pending-hold-portal-id:T2"
                ]
            );
        }
        {
            let db = v.db().unwrap();
            let reversible: bool = db
                .query_row(
                    "SELECT advanzia_hold_ms < 0 AND deleted_ms = -advanzia_hold_ms
                       FROM transactions WHERE external_id = 'id:T1'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(reversible);
            let preserved: bool = db
                .query_row(
                    "SELECT checked = 1 AND checked_ms = 100 AND note_ms = 100
                            AND text_ms = 100 AND date_ms = 100 AND amount_ms = 100
                            AND splits_ms = 100 AND tags_ms = 100 AND salary_flag = 0
                       FROM transactions WHERE external_id = 'pending-hold-portal-id:T1'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(preserved);
            db.execute(
                "UPDATE transactions SET note = 'Testnotiz' WHERE external_id = 'pending-hold-portal-id:T1'",
                [],
            )
            .unwrap();
        }
        // The bank can subsequently post under the very same id. Despite the
        // old row preceding the hold, it must revive, not disappear forever.
        let posted = pending.replace(
            r#""id":"T1","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"transactionStatusCode":"AUTHORIZED""#,
            r#""id":"T1","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}],"transactionStatusCode":"LIQUIDATED""#,
        );
        for _ in 0..2 {
            v.clone()
                .import_portal_capture(conn, vec![posted.clone(), position.into()], "[]".into())
                .unwrap();
        }
        assert_eq!(
            live_ids(),
            [
                "id:T1",
                "id:T2",
                "id:T3",
                "id:T4",
                "pending-hold-portal-id:T2"
            ]
        );
        // T4 was already booked before the repair could withdraw its old
        // copy. It must not be reported as a missing authorization either.
        assert!(
            v.clone()
                .portal_open_holds(conn, vec![posted, position.into()])
                .unwrap()
                .is_empty()
        );
        let db = v.db().unwrap();
        let booking_date: String = db
            .query_row(
                "SELECT booking_date FROM transactions WHERE external_id = 'id:T4'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(booking_date, "2025-04-04");
        let note: String = db
            .query_row(
                "SELECT note FROM transactions WHERE external_id = 'id:T1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(note, "Testnotiz");
        let note: String = db
            .query_row(
                "SELECT note FROM transactions WHERE external_id = 'id:T2'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(note, "Geschützte Notiz");
        let note: String = db
            .query_row(
                "SELECT note FROM transactions WHERE external_id = 'pending-hold-portal-id:T2'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(note, "Andere Notiz");
    }

    #[test]
    fn openbank_reported_balance_is_the_displayed_balance() {
        let dir = crate::test_support::TempDir::new("girocrab-openbank-balance");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let kind = ConnectorKind::AmazonVisa;
        let conn = v
            .add_bank_connection(kind, String::new(), "Amazon Visa".into())
            .unwrap();
        let tx = r#"{"elements":[{"id":"T1","date":"2025-04-03","description":"BEISPIEL SHOP","amounts":[{"currency":"EUR","totalAmount":-19.99}]}]}"#;
        let statement = r#"{"statementBalanceAmount":456.78}"#;
        let position = r#"{"cards":[{"currentBalance":-123.45,"availableAmount":856.56,"currentAmountAuthorized":143.44,"limit":1000}]}"#;
        let paid = r#"{"cards":[{"currentBalance":0,"availableAmount":1000,"currentAmountAuthorized":0,"limit":1000}]}"#;
        for (body, expected) in [
            (statement, -1999), // no live balance yet: derived from bookings
            (position, -12345),
            (statement, -12345), // no usable balance this time: keep the bank value
            (paid, 0),
            (statement, 0),
            (paid, 0),
        ] {
            v.clone()
                .import_portal_capture(
                    conn,
                    vec![tx.into(), statement.into(), body.into()],
                    "[]".into(),
                )
                .unwrap();
            let accounts = v.list_accounts().unwrap();
            assert_eq!(accounts.len(), 1);
            assert_eq!(accounts[0].balance_cents, expected);
            assert_eq!(accounts[0].transaction_count, 1);
            let history = v.balance_history(vec![accounts[0].id], 3).unwrap();
            assert_eq!(history.last().unwrap().balance_cents, expected);
        }
    }

    #[test]
    fn openbank_positionless_authorizations_and_exact_posting() {
        let dir = crate::test_support::TempDir::new("girocrab-openbank-positionless");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(
                ConnectorKind::AmazonVisa,
                String::new(),
                "Amazon Visa".into(),
            )
            .unwrap();
        let hold = r#"{"elements":[{"id":"A","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-20}],"transactionStatusCode":"AUTHORIZED"}]}"#;
        assert_eq!(
            v.clone()
                .preview_portal_capture(conn, vec![hold.into()], "[]".into())
                .unwrap(),
            1
        );
        v.clone()
            .import_portal_capture(conn, vec![hold.into()], "[]".into())
            .unwrap();
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, 0);
        let db = v.db().unwrap();
        db.execute(
            "UPDATE transactions SET note = 'Beispielnotiz', note_ms = 100
               WHERE external_id = 'pending-hold-portal-id:A'",
            [],
        )
        .unwrap();
        let hold_id: i64 = db
            .query_row(
                "SELECT id FROM transactions WHERE external_id = 'pending-hold-portal-id:A'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let tag = Vault::ensure_tag(&db, "Einkauf").unwrap();
        drop(db);
        v.set_booking_tags(hold_id, vec![tag]).unwrap();
        // Same date/amount and merchant, different bank identity. A remains open.
        let other = hold
            .replace(r#""id":"A""#, r#""id":"B""#)
            .replace("AUTHORIZED", "LIQUIDATED");
        v.clone()
            .import_portal_capture(conn, vec![hold.into(), other], "[]".into())
            .unwrap();
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, -2000);
        let count: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM transactions WHERE deleted_ms IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 2);
        // The bank settles A for a higher amount on another day; no old booked row.
        let booked = hold
            .replace("AUTHORIZED", "LIQUIDATED")
            .replace("-20", "-25")
            .replace("2025-04-03", "2025-04-04");
        v.clone()
            .import_portal_capture(conn, vec![booked.clone()], "[]".into())
            .unwrap();
        v.clone()
            .import_portal_capture(conn, vec![booked.clone()], "[]".into())
            .unwrap();
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, -4500);
        assert!(
            v.clone()
                .portal_open_holds(conn, vec![booked])
                .unwrap()
                .is_empty()
        );
        let db = v.db().unwrap();
        let row: (i64, String, String) = db
            .query_row(
                "SELECT amount_cents, booking_date, note FROM transactions
               WHERE external_id = 'id:A' AND deleted_ms IS NULL",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (-2500, "2025-04-04".into(), "Beispielnotiz".into()));
        let tagged: Vec<String> = db
            .prepare(
                "SELECT t.external_id FROM transaction_tags g JOIN transactions t
                    ON t.id = g.transaction_id
                  WHERE t.deleted_ms IS NULL AND g.tag_id = ?1",
            )
            .unwrap()
            .query_map([tag], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(tagged, ["id:A"]);
        let live: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM transactions WHERE deleted_ms IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(live, 2);
    }

    /// The bank may post another amount than it authorised, and rules can match amounts: the
    /// posted booking gets the category of the rule that fits it, not the one of its hold.
    #[test]
    fn a_posted_booking_does_not_inherit_the_rule_result_of_its_hold() {
        use crate::models::{MatchKind, Rule, RuleField};
        let rule = |category_id, tag_id, min_amount_cents, max_amount_cents| Rule {
            id: 0,
            name: "r".into(),
            category_id,
            field: RuleField::Any,
            match_kind: MatchKind::Keyword,
            pattern: "MUSTER SHOP".into(),
            case_sensitive: false,
            min_amount_cents,
            max_amount_cents,
            account_ids: Vec::new(),
            priority: 10,
            enabled: true,
            match_count: 0,
            tag_ids: vec![tag_id],
        };
        // unstamped as after a fetch, stamped as after "apply rule"
        let posted = [0, 100].map(|stamp| {
            let dir = crate::test_support::TempDir::new("girocrab-openbank-rule-hold");
            let v = Vault::open(
                dir.join("v.db").to_string_lossy().to_string(),
                vec![3u8; 32],
            )
            .unwrap();
            let conn = v
                .add_bank_connection(
                    ConnectorKind::AmazonVisa,
                    String::new(),
                    "Amazon Visa".into(),
                )
                .unwrap();
            let category = |name: &str| {
                v.create_category(name.into(), None, String::new(), String::new())
                    .unwrap()
            };
            let tag = |name| Vault::ensure_tag(&v.db().unwrap(), name).unwrap();
            let (small, large, manual) = (tag("Small"), tag("Large"), tag("Manuell"));
            v.save_rule(rule(category("Small"), small, Some(-2200), None))
                .unwrap();
            v.save_rule(rule(category("Large"), large, None, Some(-2201)))
                .unwrap();
            let stored = || -> String {
                v.db()
                    .unwrap()
                    .query_row(
                        "SELECT c.name || '/' || t.category_source || t.amount_cents
                           FROM transactions t JOIN categories c ON c.id = t.category_id
                          WHERE t.deleted_ms IS NULL",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap()
            };
            let hold = r#"{"elements":[{"id":"A","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{"currency":"EUR","totalAmount":-20}],"transactionStatusCode":"AUTHORIZED"}]}"#;
            v.clone()
                .import_portal_capture(conn, vec![hold.into()], "[]".into())
                .unwrap();
            assert_eq!(stored(), "Small/rule-2000");
            let hold_id = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT id FROM transactions WHERE external_id = 'pending-hold-portal-id:A'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap();
            v.set_booking_tags(hold_id, vec![small, manual]).unwrap();
            v.db()
                .unwrap()
                .execute("UPDATE transactions SET category_ms = ?1", [stamp])
                .unwrap();
            let booked = hold
                .replace("AUTHORIZED", "LIQUIDATED")
                .replace("-20", "-25");
            v.clone()
                .import_portal_capture(conn, vec![booked], "[]".into())
                .unwrap();
            let db = v.db().unwrap();
            let entries: Vec<(String, String)> = db
                .prepare(
                    "SELECT t.external_id, g.name FROM transactions t
                      JOIN transaction_tags x ON x.transaction_id = t.id
                      JOIN tags g ON g.id = x.tag_id
                      WHERE t.deleted_ms IS NULL ORDER BY g.name",
                )
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(
                entries,
                [
                    ("id:A".to_string(), "Large".to_string()),
                    ("id:A".to_string(), "Manuell".to_string()),
                    ("id:A".to_string(), "Small".to_string()),
                ]
            );
            drop(db);
            stored()
        });
        assert_eq!(posted, ["Large/rule-2500"; 2]);
    }

    #[test]
    fn openbank_removed_split_without_tags_does_not_block_settlement() {
        use crate::models::TransactionSplitInput;

        for tagged in [false, true] {
            let dir = crate::test_support::TempDir::new("girocrab-openbank-removed-split");
            let v = Vault::open(
                dir.join("v.db").to_string_lossy().to_string(),
                vec![3u8; 32],
            )
            .unwrap();
            let conn = v
                .add_bank_connection(
                    ConnectorKind::AmazonVisa,
                    String::new(),
                    "Amazon Visa".into(),
                )
                .unwrap();
            let hold = visa_authorization("-20");
            v.clone()
                .import_portal_capture(conn, vec![hold.clone()], "[]".into())
                .unwrap();
            let db = v.db().unwrap();
            let id: i64 = db
                .query_row("SELECT id FROM transactions", [], |r| r.get(0))
                .unwrap();
            let tag = tagged.then(|| Vault::ensure_tag(&db, "Einkauf").unwrap());
            drop(db);
            if let Some(tag) = tag {
                v.set_booking_tags(id, vec![tag]).unwrap();
            }
            // Legacy or merged data can have split history on a hold; the current UI
            // refuses new splits on pending bookings. Build that history in the fixture.
            let parts = [-1200, -800].map(|amount_cents| TransactionSplitInput {
                uuid: None,
                category_id: None,
                amount_cents,
                note: String::new(),
            });
            crate::planning::store_splits(&v.db().unwrap(), id, &parts).unwrap();
            v.set_transaction_splits(id, vec![]).unwrap();
            let hidden: i64 = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT COUNT(*) FROM hidden_part_tags WHERE transaction_id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(hidden > 0);
            let booked = hold.replace("AUTHORIZED", "LIQUIDATED");
            for _ in 0..2 {
                v.clone()
                    .import_portal_capture(conn, vec![booked.clone()], "[]".into())
                    .unwrap();
                let live: i64 = v
                    .db()
                    .unwrap()
                    .query_row(
                        "SELECT COUNT(*) FROM transactions WHERE deleted_ms IS NULL",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(live, if tagged { 2 } else { 1 });
            }
        }
    }

    #[test]
    fn openbank_existing_tagged_hold_is_settled_without_losing_posted_edits() {
        for (cleared, already_present) in [(false, false), (true, false), (false, true)] {
            let dir = crate::test_support::TempDir::new("girocrab-openbank-tagged-pair");
            let v = Vault::open(
                dir.join("v.db").to_string_lossy().to_string(),
                vec![3u8; 32],
            )
            .unwrap();
            let conn = v
                .add_bank_connection(
                    ConnectorKind::AmazonVisa,
                    String::new(),
                    "Amazon Visa".into(),
                )
                .unwrap();
            let hold = visa_authorization("-20");
            let booked = hold.replace("AUTHORIZED", "LIQUIDATED");
            let sync = |body: &str| {
                v.clone()
                    .import_portal_capture(conn, vec![body.into()], "[]".into())
                    .unwrap()
            };
            let id = |external: &str| {
                v.db()
                    .unwrap()
                    .query_row(
                        "SELECT id FROM transactions WHERE external_id = ?1 AND deleted_ms IS NULL",
                        [external],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap()
            };
            let tag = |name| Vault::ensure_tag(&v.db().unwrap(), name).unwrap();
            let (a, b, shared) = (tag("Erster"), tag("Zweiter"), tag("Gemeinsam"));
            sync(&hold);
            let hold_id = id("pending-hold-portal-id:H1");
            v.set_booking_tags(hold_id, vec![a, shared]).unwrap();
            let pdf = b"%PDF-1.4 Beleg".to_vec();
            let receipt = v
                .attach_document_to_booking(hold_id, "beleg.pdf".into(), pdf)
                .unwrap();
            sync(&booked);
            assert_eq!(id("pending-hold-portal-id:H1"), hold_id);
            let posted = id("id:H1");
            v.set_booking_tags(posted, vec![b, shared]).unwrap();
            if cleared {
                v.set_booking_tags(posted, vec![]).unwrap();
            }
            // The tag hand-over must not bypass the receipt protection.
            sync(&booked);
            assert_eq!(id("pending-hold-portal-id:H1"), hold_id);
            v.link_document(receipt, Some(posted)).unwrap();
            let snapshot = dir.join("before.db").to_string_lossy().to_string();
            if already_present {
                // A peer's posting edit is newer than our posting but older than the hold.
                v.db()
                    .unwrap()
                    .execute(
                        "UPDATE transactions SET tags_ms = CASE id WHEN ?1 THEN 300 ELSE 200 END
                          WHERE id IN (?1, ?2)",
                        [hold_id, posted],
                    )
                    .unwrap();
            }
            v.write_snapshot(snapshot.clone()).unwrap();
            if already_present {
                v.set_booking_tags(posted, vec![a, b, shared]).unwrap();
                v.db()
                    .unwrap()
                    .execute(
                        "UPDATE transactions SET tags_ms = 100 WHERE id = ?1",
                        [posted],
                    )
                    .unwrap();
            }

            let check = || {
                let db = v.db().unwrap();
                let live: Vec<i64> = db
                    .prepare("SELECT id FROM transactions WHERE deleted_ms IS NULL")
                    .unwrap()
                    .query_map([], |r| r.get(0))
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap();
                assert_eq!(live, [posted]);
                let mut tags: Vec<i64> = crate::tags::tags_for_bookings(&db, &[posted])
                    .unwrap()
                    .remove(&posted)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|t| t.id)
                    .collect();
                tags.sort_unstable();
                let mut expected = if cleared { vec![] } else { vec![a, b, shared] };
                expected.sort_unstable();
                assert_eq!(tags, expected);
                if already_present {
                    let stamp: i64 = db
                        .query_row(
                            "SELECT tags_ms FROM transactions WHERE id = ?1",
                            [posted],
                            |r| r.get(0),
                        )
                        .unwrap();
                    assert_eq!(
                        stamp, 300,
                        "the newer hold edit survives without a tag insert"
                    );
                }
                let documents: i64 = db
                    .query_row(
                        "SELECT COUNT(*) FROM booking_documents WHERE booking_id = ?1",
                        [posted],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(documents, 1);
            };
            sync(&booked);
            check();
            sync(&booked);
            check();
            // The device that missed the hand-over still has the old pair and old tag set.
            v.merge_other_vault(snapshot, vec![3u8; 32]).unwrap();
            check();
        }
    }

    #[test]
    fn openbank_balance_only_capture_and_grouped_amounts() {
        let dir = crate::test_support::TempDir::new("girocrab-openbank-position-only");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(
                ConnectorKind::AmazonVisa,
                String::new(),
                "Amazon Visa".into(),
            )
            .unwrap();
        let grouped = r#"{"currentBalance":"-1.234.567","availableAmount":"765.433","currentAmountAuthorized":"1.234.567","limit":"2.000.000"}"#;
        let zero = r#"{"currentBalance":0,"availableAmount":1000,"currentAmountAuthorized":0,"limit":1000}"#;
        assert_eq!(
            v.clone()
                .preview_portal_capture(conn, vec![grouped.into()], "[]".into())
                .unwrap(),
            1
        );
        v.clone()
            .import_portal_capture(conn, vec![grouped.into()], "[]".into())
            .unwrap();
        let a = v.list_accounts().unwrap().remove(0);
        assert_eq!(
            (a.balance_cents, a.credit_limit_cents),
            (-123456700, Some(200000000))
        );
        // A later keyed overview wins over the earlier unkeyed one.
        v.clone()
            .import_portal_capture_cards(
                conn,
                vec![grouped.into(), zero.into()],
                vec![String::new(), "a".into()],
                vec![],
                "[]".into(),
            )
            .unwrap();
        let a = v.list_accounts().unwrap().remove(0);
        assert_eq!(
            (a.balance_cents, a.available_credit_cents),
            (0, Some(100000))
        );
        assert_eq!(
            v.clone()
                .preview_portal_capture(conn, vec!["{}".into()], "[]".into())
                .unwrap(),
            0
        );
        assert!(
            v.clone()
                .import_portal_capture(conn, vec!["{}".into()], "[]".into())
                .is_err()
        );
    }

    #[test]
    fn openbank_keyed_balances_are_per_account() {
        let dir = crate::test_support::TempDir::new("girocrab-openbank-card-balances");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let kind = ConnectorKind::AmazonVisa;
        let conn = v
            .add_bank_connection(kind, String::new(), "Amazon Visa".into())
            .unwrap();
        let account = |r: &str, number: &str| RemoteAccount {
            external_ref: r.into(),
            name: "Amazon Visa".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: number.into(),
            currency: "EUR".into(),
            kind: AccountKind::CreditCard,
            balance_cents: 0,
            balance_date: "2025-04-03".into(),
        };
        store_fetch(
            &v,
            kind,
            conn,
            FetchResult {
                accounts: vec![account("card-a", "11111"), account("card-b", "22222")],
                balances_reported: vec!["card-a".into()],
                available_credits: vec![("card-a".into(), 100000)],
                credit_limits: vec![("card-a".into(), 100000)],
                ..Default::default()
            },
        )
        .unwrap();
        let cards = || {
            vec![
                PortalCard {
                    key: "a".into(),
                    name: "Visa A".into(),
                    number: "11111".into(),
                },
                PortalCard {
                    key: "b".into(),
                    name: "Visa B".into(),
                    number: "22222".into(),
                },
            ]
        };
        let booking = |id: &str| {
            format!(
                r#"{{"elements":[{{"id":"{id}","date":"2025-04-03","description":"MUSTER SHOP","amounts":[{{"currency":"EUR","totalAmount":-20}}],"transactionStatusCode":"LIQUIDATED"}}]}}"#
            )
        };
        let stray = r#"{"currentBalance":-999,"availableAmount":1,"currentAmountAuthorized":999,"limit":1000}"#;
        v.clone()
            .import_portal_capture_cards(
                conn,
                vec![booking("A1"), booking("B1"), stray.into()],
                vec!["a".into(), "b".into(), String::new()],
                cards(),
                "[]".into(),
            )
            .unwrap();
        let balances = || {
            let accounts = v.list_accounts().unwrap();
            let a = accounts
                .iter()
                .find(|a| a.account_number == "11111")
                .unwrap();
            let b = accounts
                .iter()
                .find(|a| a.account_number == "22222")
                .unwrap();
            (
                (a.balance_cents, a.available_credit_cents, a.balance_derived),
                (b.balance_cents, b.available_credit_cents, b.balance_derived),
            )
        };
        assert_eq!(balances(), ((0, Some(100000), false), (-2000, None, true)));
        let position = r#"{"currentBalance":-123.45,"availableAmount":876.55,"currentAmountAuthorized":123.45,"limit":1000}"#;
        v.clone()
            .import_portal_capture_cards(
                conn,
                vec![position.into(), booking("B2")],
                vec!["a".into(), "b".into()],
                cards(),
                "[]".into(),
            )
            .unwrap();
        assert_eq!(
            balances(),
            ((-12345, Some(87655), false), (-4000, None, true))
        );
    }

    #[test]
    fn schema_dump_value_hints_hold_no_values() {
        let d = portal_schema_dump(
            vec![r#"{"elements":[{"date":"2025-04-03","transactionStatusCode":"SETTLED","denialCode":"Karte gesperrt 12","amounts":[{"totalAmount":-19.99}],"description":"SECRET SHOP"}]}"#.into()],
            "[]".into(),
        );
        assert!(d.contains("SETTLED") && d.contains("9999-99-99") && d.contains("negative"));
        assert!(
            !d.contains("SECRET")
                && !d.contains("19.99")
                && !d.contains("gesperrt")
                && !d.contains("2025")
        );
    }

    #[test]
    fn value_hints_leave_out_profile_fields() {
        let d = portal_schema_dump(
            vec![r#"{"genderTCode":"OTHER","maritalStatus":"SINGLE","documentType":"DA","productTypeCode":"ABC","transactionTypeCode":"D"}"#.into()],
            "[]".into(),
        );
        assert!(!d.contains("OTHER") && !d.contains("SINGLE") && !d.contains("\"DA\""));
        assert!(!d.contains("\"ABC\""), "non-booking codes are masked");
        assert!(d.contains("\"D\""), "booking codes stay readable");
    }

    #[test]
    fn schema_dump_masks_values() {
        let d = portal_schema_dump(
            vec![r#"{"transactions":[{"description":"SECRET SHOP","amount":12.3}]}"#.into()],
            "[]".into(),
        );
        assert!(d.contains("description") && d.contains("amount"));
        assert!(!d.contains("SECRET") && !d.contains("12.3"));
    }

    #[test]
    fn pdf_lines() {
        let t = "Abrechnung vom 15.04.2025\n03.04. REWE BERLIN 23,50\n05.04. 06.04. Zahlung erhalten 100,00 CR\n";
        let p = parse_statement_text(t, ConnectorKind::AmericanExpress);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].date.as_str(), p[0].cents), ("2025-04-03", -2350));
        assert_eq!(p[1].cents, 10000);
    }

    #[test]
    fn pdf_lines_without_year_before_the_statement_date() {
        let dates = |t: &str| -> Vec<String> {
            parse_statement_text(t, ConnectorKind::AmericanExpress)
                .into_iter()
                .map(|p| p.date)
                .collect()
        };
        assert_eq!(
            dates("Abrechnung vom 05.01.2026\n28.12. Hotel 120,00\n03.01. Taxi 12,00\n"),
            ["2025-12-28", "2026-01-03"]
        );
        // A period names its start first; the end date decides.
        assert_eq!(
            dates("Zeitraum 01.12.2025 - 05.01.2026\n28.12. Hotel 120,00\n03.01. Taxi 12,00\n"),
            ["2025-12-28", "2026-01-03"]
        );
        assert_eq!(
            dates("Abrechnung vom 15.12.2025\n01.12. Hotel 120,00\n15.12. Taxi 12,00\n"),
            ["2025-12-01", "2025-12-15"]
        );
        assert_eq!(
            dates("Abrechnung vom 05.01.2026\n28.12. Hotel 120,00\nZinsänderung ab 01.04.2099\n"),
            ["2025-12-28"]
        );
    }

    #[test]
    fn dom_rows() {
        let rows = vec![vec!["03.04.2025".into(), "REWE".into(), "23,50 €".into()]];
        let p = parse_dom_rows(&rows, ConnectorKind::AmazonVisa);
        assert_eq!((p[0].cents, p[0].text.as_str()), (2350, "REWE"));
    }
}

#[cfg(test)]
mod privacy_tests {
    use super::*;

    #[test]
    fn data_carrying_keys_are_masked() {
        assert_eq!(
            safe_key("statement_balance_amount"),
            "statement_balance_amount"
        );
        assert_eq!(safe_key("4871780012341234"), "<9999999999999999>");
        assert_eq!(safe_key("2026-11-07"), "<9999-99-99>");
        assert_eq!(
            safe_key("DE89370400440532013000"),
            format!("<a{}>", "9".repeat(20))
        );
    }

    #[test]
    fn schema_dump_hides_ids_in_keys_and_values() {
        let d = portal_schema_dump(
            vec![r#"{"cards":{"4871780012341234":{"transactionStatus":"BOOKED","transactionReferenceCode":"AB12CD34EF"}}}"#.into()],
            "[]".into(),
        );
        assert!(!d.contains("4871780012341234"), "{d}");
        assert!(!d.contains("AB12CD34EF"), "{d}");
        assert!(
            d.contains("BOOKED"),
            "letters-only status stays readable: {d}"
        );
    }
}

/// #629: pending card charges of the web portal become holds that are settled by
/// their posted booking or discarded by the user, never dropped silently. Invented data.
#[cfg(test)]
mod hold_tests {
    use super::*;

    const KIND: ConnectorKind = ConnectorKind::AmericanExpress;

    fn vault() -> (Arc<Vault>, i64, crate::test_support::TempDir) {
        let dir = crate::test_support::TempDir::new("girocrab-portal-holds");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![7u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(KIND, "Karte".into(), "max".into())
            .unwrap();
        (v, conn, dir)
    }

    /// external ids of the live bookings, by date.
    fn ids(v: &Vault) -> Vec<String> {
        let db = v.db().unwrap();
        let mut q = db
            .prepare(
                "SELECT external_id FROM transactions WHERE deleted_ms IS NULL
                  ORDER BY booking_date, external_id",
            )
            .unwrap();
        q.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn posted(id: &str, date: &str, amount: &str, text: &str) -> String {
        format!(
            r#"{{"post_date":"{date}","billing_amount":"{amount}","description":"{text}","reference_number":"{id}"}}"#
        )
    }

    fn pending(id: &str, date: &str, amount: &str, text: &str) -> String {
        format!(
            r#"{{"charge_date":"{date}","amount":"{amount}","description":"{text}","identifier":"{id}"}}"#
        )
    }

    fn body(posted: &[String], pending: Option<&[String]>) -> String {
        let mut b = format!(
            r#"{{"summary":{{"total_balance":{{"amount":"50,00"}}}},"transactions":[{}]"#,
            posted.join(",")
        );
        if let Some(p) = pending {
            b.push_str(&format!(r#","pending_transactions":[{}]"#, p.join(",")));
        }
        b.push('}');
        b
    }

    /// CodeRabbit (#1853): merging the same imported parts on two devices gives the same part
    /// UUIDs, so a refund link to a part survives the sync of the split vector.
    #[test]
    fn imported_split_parts_get_the_same_uuids_on_every_device() {
        let uuids = |reverse: bool| {
            let (v, _, _dir) = vault();
            let account = v
                .create_offline_account(
                    "Karte".into(),
                    crate::models::AccountKind::Cash,
                    "EUR".into(),
                    0,
                )
                .unwrap();
            let db = v.db().unwrap();
            // the account key is synced, so it is the same on every device
            db.execute(
                "UPDATE accounts SET external_ref='offline-shared' WHERE id=?1",
                [account],
            )
            .unwrap();
            db.execute_batch(&format!(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, purpose) VALUES
                   ({account}, 'id:REF1234567---1', '2026-01-02', -1000, '');"
            ))
            .unwrap();
            // the imported parts arrive in either order on the two devices
            let mut parts = [("mm-1", -400), ("mm-2", -600)];
            if reverse {
                parts.reverse();
            }
            for (ext, cents) in parts {
                db.execute(
                    "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, purpose)
                     VALUES (?1, ?2, '2026-01-02', ?3, 'EREF: REF1234567')",
                    params![account, ext, cents],
                )
                .unwrap();
            }
            assert_eq!(merge_imported_split_parts(&db, account).unwrap(), 1);
            // each amount keeps its UUID, whatever the order
            db.prepare("SELECT amount_cents, uuid FROM transaction_splits ORDER BY amount_cents")
                .unwrap()
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        let first = uuids(false);
        assert_eq!(first.len(), 2);
        assert_eq!(first, uuids(true));
    }

    /// #1662: the booking the imported parts merge into keeps no category of its own, also not
    /// one set by hand: the parts carry the categories.
    #[test]
    fn merged_parts_take_the_place_of_a_category_set_by_hand() {
        let (v, _, _dir) = vault();
        let account = v
            .create_offline_account(
                "Karte".into(),
                crate::models::AccountKind::Cash,
                "EUR".into(),
                0,
            )
            .unwrap();
        let category = v
            .create_category("Hand".into(), None, "tag".into(), "#123456".into())
            .unwrap();
        let db = v.db().unwrap();
        db.execute_batch(&format!(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, purpose) VALUES
               ({account}, 'id:REF1234567---1', '2026-01-02', -1000, ''),
               ({account}, 'mm-1', '2026-01-02', -400, 'EREF: REF1234567'),
               ({account}, 'mm-2', '2026-01-02', -600, 'EREF: REF1234567');"
        ))
        .unwrap();
        let bank: i64 = db
            .query_row(
                "SELECT id FROM transactions WHERE external_id = 'id:REF1234567---1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        drop(db);
        v.set_transaction_category(bank, Some(category)).unwrap();
        let db = v.db().unwrap();
        assert_eq!(merge_imported_split_parts(&db, account).unwrap(), 1);
        let (own, source): (Option<i64>, String) = db
            .query_row(
                "SELECT category_id, category_source FROM transactions WHERE id = ?1",
                [bank],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((own, source.as_str()), (None, "none"));
        let parts: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM transaction_splits WHERE transaction_id = ?1",
                [bank],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(parts, 2);
    }

    fn sync(v: &Arc<Vault>, conn: i64, body: &str) -> Result<SyncSummary, CoreError> {
        v.clone()
            .import_portal_capture(conn, vec![body.to_string()], "[]".into())
    }

    fn open_holds(v: &Arc<Vault>, conn: i64, body: &str) -> Vec<String> {
        v.clone()
            .portal_open_holds(conn, vec![body.to_string()])
            .unwrap()
            .into_iter()
            .map(|h| format!("{} {}", h.booking_date, h.amount_cents))
            .collect()
    }

    fn sql(v: &Vault, sql: &str) {
        v.db().unwrap().execute_batch(sql).unwrap();
    }

    /// Two parts of an imported split booking (#871), as the database import stores them.
    fn imported_parts(v: &Vault, reference: &str, a: i64, b: i64, checked: bool) {
        sql(
            v,
            &format!(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                        currency, counterparty, counterparty_iban, purpose, booking_text, note, checked, category_id)
                 SELECT a.id, 'mm-' || x.k, '2026-01-05', '2026-01-05', x.c, 'EUR', 'SHOP', '',
                        'SHOP, CITY EREF: {reference}', '', x.n, {checked},
                        (SELECT min(id) FROM categories WHERE deleted_ms IS NULL)
                   FROM accounts a, (SELECT 'aaaa' k, {a} c, 'Teil eins' n UNION ALL SELECT 'bbbb', {b}, '') x",
                checked = i64::from(checked)
            ),
        );
    }

    fn split_lines(v: &Vault, external_id: &str) -> Vec<(i64, String)> {
        let db = v.db().unwrap();
        let mut q = db
            .prepare(
                "SELECT s.amount_cents, s.note FROM transaction_splits s JOIN transactions t ON t.id = s.transaction_id
                  WHERE t.external_id = ?1 ORDER BY s.id",
            )
            .unwrap();
        q.query_map([external_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn imported_split_parts_become_a_split_booking() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        sync(&v, conn, &body(std::slice::from_ref(&old), None)).unwrap();
        imported_parts(&v, "AT260000000000000000001", -4996, -3999, true);
        let whole = posted(
            "AT260000000000000000001---0005---20260105",
            "2026-01-05",
            "89,95",
            "SHOP   CITY",
        );
        let b = body(&[old, whole], None);
        sync(&v, conn, &b).unwrap();
        let bank = "id:AT260000000000000000001---0005---20260105";
        assert_eq!(
            ids(&v),
            ["id:R1", bank],
            "the parts are gone, the booking is there once"
        );
        assert_eq!(
            split_lines(&v, bank),
            [(-4996, "Teil eins".to_string()), (-3999, String::new())]
        );
        let (cat, checked): (Option<i64>, bool) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT category_id, checked FROM transactions WHERE external_id = ?1",
                [bank],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (cat, checked),
            (None, true),
            "shown by its parts, checked like them"
        );
        // idempotent: a further sync changes nothing
        sync(&v, conn, &b).unwrap();
        assert_eq!(split_lines(&v, bank).len(), 2);
    }

    #[test]
    fn imported_parts_that_do_not_add_up_stay() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        sync(&v, conn, &body(std::slice::from_ref(&old), None)).unwrap();
        imported_parts(&v, "AT260000000000000000001", -5000, -3999, false);
        let whole = posted(
            "AT260000000000000000001---0005---20260105",
            "2026-01-05",
            "89,95",
            "SHOP   CITY",
        );
        sync(&v, conn, &body(&[old, whole], None)).unwrap();
        assert_eq!(ids(&v).len(), 4, "not certain: nothing merged");
        assert!(split_lines(&v, "id:AT260000000000000000001---0005---20260105").is_empty());
    }

    /// A linked receipt (#590) on one part keeps the whole group: without
    /// that part the others can add up by chance.
    #[test]
    fn a_linked_receipt_on_one_part_keeps_the_whole_group() {
        for amount in ["89,95", "79,95"] {
            let (v, conn, _dir) = vault();
            let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
            sync(&v, conn, &body(std::slice::from_ref(&old), None)).unwrap();
            let reference = "AT260000000000000000001";
            imported_parts(&v, reference, -5000, -3995, false);
            sql(
                &v,
                &format!(
                    "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                            currency, counterparty, counterparty_iban, purpose, booking_text)
                     SELECT id, 'mm-cccc', '2026-01-05', '2026-01-05', 1000, 'EUR', 'SHOP', '',
                            'SHOP, CITY EREF: {reference}', ''
                       FROM accounts"
                ),
            );
            let refund: i64 = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT id FROM transactions WHERE external_id = 'mm-cccc'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            v.attach_document_link(refund, "https://archiv.example/9".into(), "Bon".into())
                .unwrap();
            // -89,95 is the sum without the linked part, -79,95 the group's:
            // merged, the part would be deleted under its receipt
            let whole = posted(
                "AT260000000000000000001---0005---20260105",
                "2026-01-05",
                amount,
                "SHOP   CITY",
            );
            sync(&v, conn, &body(&[old, whole], None)).unwrap();
            assert!(
                split_lines(&v, "id:AT260000000000000000001---0005---20260105").is_empty(),
                "{amount}"
            );
            assert_eq!(ids(&v).len(), 5, "nothing merged");
        }
    }

    /// So does a linked receipt on a part that stays for a reason of its own
    /// (a stored document).
    #[test]
    fn a_linked_receipt_next_to_a_document_keeps_the_whole_group() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        sync(&v, conn, &body(std::slice::from_ref(&old), None)).unwrap();
        let reference = "AT260000000000000000001";
        imported_parts(&v, reference, -5000, -3995, false);
        sql(
            &v,
            &format!(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                        currency, counterparty, counterparty_iban, purpose, booking_text)
                 SELECT id, 'mm-cccc', '2026-01-05', '2026-01-05', 1000, 'EUR', 'SHOP', '',
                        'SHOP, CITY EREF: {reference}', ''
                   FROM accounts"
            ),
        );
        let refund: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT id FROM transactions WHERE external_id = 'mm-cccc'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        v.attach_document_link(refund, "https://archiv.example/9".into(), "Bon".into())
            .unwrap();
        v.attach_document_to_booking(refund, "r.pdf".into(), b"%PDF-1.4 receipt".to_vec())
            .unwrap();
        let whole = posted(
            "AT260000000000000000001---0005---20260105",
            "2026-01-05",
            "89,95",
            "SHOP   CITY",
        );
        sync(&v, conn, &body(&[old, whole], None)).unwrap();
        assert!(split_lines(&v, "id:AT260000000000000000001---0005---20260105").is_empty());
    }

    /// Wherever a booking hands over to another, what a twin fold paired
    /// with it goes along (#590): settled hold, converted copy, merged parts.
    #[test]
    fn a_pairing_follows_every_hand_over() {
        let reference = "AT260000000000000000001";
        for case in ["settled", "converted", "parts"] {
            let (v, conn, _dir) = vault();
            let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
            sync(&v, conn, &body(std::slice::from_ref(&old), None)).unwrap();
            let db = v.db().unwrap();
            let account: i64 = db
                .query_row("SELECT id FROM accounts", [], |r| r.get(0))
                .unwrap();
            let add = |ext: &str, cents: i64, purpose: &str| {
                db.execute(
                    "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                            currency, counterparty, counterparty_iban, purpose, booking_text)
                     VALUES (?1, ?2, '2026-01-05', '2026-01-05', ?3, 'EUR', 'SHOP', '', ?4, 'Kartenumsatz')",
                    params![account, ext, cents, purpose],
                )
                .unwrap();
                db.last_insert_rowid()
            };
            let twin = add("of-a-twin", -1, "");
            let paired = |copy: i64| {
                db.execute(
                    "INSERT INTO folded_bookings(booking_id, copy_id) VALUES (?1, ?2)",
                    params![twin, copy],
                )
                .unwrap();
            };
            match case {
                "settled" => {
                    let (hold, post) = (add("hold", -500, ""), add("post", -500, ""));
                    paired(hold);
                    hand_over(&db, hold, post).unwrap();
                }
                "converted" => {
                    paired(add("id:P7", -500, ""));
                    convert_legacy_copies(&db, account).unwrap();
                }
                _ => {
                    let purpose = format!("SHOP EREF: {reference}");
                    paired(add("mm-aaaa", -5000, &purpose));
                    add("mm-bbbb", -3995, &purpose);
                    add(&format!("id:{reference}---0005---20260105"), -8995, "");
                    assert_eq!(merge_imported_split_parts(&db, account).unwrap(), 1);
                }
            }
            let live: bool = db
                .query_row(
                    "SELECT t.deleted_ms IS NULL FROM folded_bookings f
                       JOIN transactions t ON t.id = f.copy_id",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(live, "{case}");
        }
    }

    #[test]
    fn eref_references() {
        assert_eq!(
            eref_of("HM.COM E-COMMERCE, HAMBURG EREF: AT262510045000010029820"),
            Some("AT262510045000010029820")
        );
        assert_eq!(eref_of("X EREF: AT2600000001, MORE"), Some("AT2600000001"));
        assert_eq!(eref_of("EREF: NOTPROVIDED"), Some("NOTPROVIDED"));
        assert_eq!(eref_of("EREF: 123"), None);
        assert_eq!(eref_of("no reference"), None);
    }

    #[test]
    fn amex_pending_charges_in_the_posted_list_are_recognised() {
        // Amex lists open charges in a plain `transactions` list (no `pending…` key)
        let b = body(
            &[
                posted("AT000000000000000000001", "2026-01-02", "10,00", "SHOP A"),
                posted("P0000000000000000000001", "2026-01-05", "1,87", "SHOP B"),
                posted("10000000000000000000001", "2026-01-03", "-24,09", "ZAHLUNG"),
            ],
            None,
        );
        let c = parse_capture(std::slice::from_ref(&b), KIND);
        assert_eq!(
            c.pending
                .iter()
                .map(|p| p.id.as_deref())
                .collect::<Vec<_>>(),
            [Some("P0000000000000000000001")]
        );
        assert_eq!(c.posted.len(), 2);
        // other portals: a `P…` id is just an id
        let c = parse_capture(&[b], ConnectorKind::AmazonVisa);
        assert!(c.pending.is_empty());
        // an explicit status counts everywhere
        let s = r#"{"items":[{"date":"2026-01-05","amount":-5,"description":"X","id":"T1","status":"PENDING"}]}"#;
        let c = parse_capture(&[s.to_string()], ConnectorKind::AmazonVisa);
        assert_eq!(c.pending.len(), 1);
    }

    #[test]
    fn a_charge_pending_in_this_sync_is_never_offered_for_discarding() {
        // regression: it was stored as `id:P…`, turned into a hold and reported unresolved
        let (v, conn, _dir) = vault();
        let b = body(
            &[
                posted("AT1", "2026-01-02", "10,00", "SHOP A"),
                posted("P0000000000000000000001", "2026-01-05", "4,05", "SHOP B"),
            ],
            None,
        );
        sync(&v, conn, &b).unwrap();
        assert_eq!(
            ids(&v),
            [
                "id:AT1",
                &format!("{HOLD_PREFIX}id:P0000000000000000000001")
            ]
        );
        assert!(
            open_holds(&v, conn, &b).is_empty(),
            "still open, nothing to ask"
        );
        // a vault hit before the fix (tombstoned `id:P…` + hold) heals on the next sync
        sync(&v, conn, &b).unwrap();
        assert!(open_holds(&v, conn, &b).is_empty());
        assert_eq!(ids(&v).len(), 2);
    }

    #[test]
    fn capture_separates_pending_and_notes_the_list() {
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        let c = parse_capture(&[body(std::slice::from_ref(&old), None)], KIND);
        assert_eq!(
            (c.posted.len(), c.pending.len(), c.pending_listed),
            (1, 0, false)
        );
        let c = parse_capture(&[body(std::slice::from_ref(&old), Some(&[]))], KIND);
        assert!(c.pending_listed, "an empty pending list counts as listed");
        let p = pending("P1", "2026-01-05", "1,87", "SHOP B");
        let c = parse_capture(&[body(&[old], Some(&[p]))], KIND);
        assert_eq!((c.posted.len(), c.pending.len()), (1, 1));
        assert_eq!(c.pending[0].id.as_deref(), Some("P1"));
    }

    #[test]
    fn pending_charge_is_a_hold_until_its_posted_booking_arrives() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        let p = pending("P1", "2026-01-05", "1,87", "SHOP B");
        let day1 = body(std::slice::from_ref(&old), Some(&[p]));
        sync(&v, conn, &day1).unwrap();
        assert_eq!(ids(&v), ["id:R1", &format!("{HOLD_PREFIX}id:P1")]);
        assert!(
            open_holds(&v, conn, &day1).is_empty(),
            "still listed as pending"
        );
        sql(
            &v,
            "UPDATE transactions SET note = 'Notiz', checked = 1 WHERE external_id LIKE 'pending-%';
             -- older than the generic 14-day expiry of pending rows: must not matter
             UPDATE transactions SET imported_unix = imported_unix - 30 * 86400;",
        );
        // neither listed nor posted (the posting is in another billing period)
        let day3 = body(std::slice::from_ref(&old), Some(&[]));
        sync(&v, conn, &day3).unwrap();
        assert_eq!(ids(&v).len(), 2, "never dropped silently");
        assert_eq!(open_holds(&v, conn, &day3), ["2026-01-05 -187"]);
        // the older period holds the posting: a day before the charge, longer text
        let older = body(
            &[old, posted("AT9", "2026-01-04", "1,87", "SHOP B   CITY")],
            Some(&[]),
        );
        sync(&v, conn, &older).unwrap();
        assert_eq!(ids(&v), ["id:R1", "id:AT9"]);
        assert!(open_holds(&v, conn, &older).is_empty());
        let (note, checked): (String, bool) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT note, checked FROM transactions WHERE external_id = 'id:AT9'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((note.as_str(), checked), ("Notiz", true));
    }

    #[test]
    fn an_older_posting_with_the_same_amount_does_not_settle_a_hold() {
        let (v, conn, _dir) = vault();
        // posted before the charge was even pending: a different purchase
        let same = posted("AT1", "2026-01-05", "1,87", "SHOP B");
        sync(&v, conn, &body(std::slice::from_ref(&same), Some(&[]))).unwrap();
        let p = pending("P1", "2026-01-05", "1,87", "SHOP B");
        sync(&v, conn, &body(&[same], Some(&[p]))).unwrap();
        assert_eq!(ids(&v).len(), 2);
    }

    #[test]
    fn a_reduced_pre_authorisation_settles_by_merchant() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        let p = pending("P1", "2026-01-05", "100,00", "ARAL STATION 12");
        sync(&v, conn, &body(std::slice::from_ref(&old), Some(&[p]))).unwrap();
        let b = body(
            &[
                old,
                posted("AT9", "2026-01-06", "72,54", "ARAL PAYBACK   CITY"),
            ],
            Some(&[]),
        );
        sync(&v, conn, &b).unwrap();
        assert_eq!(ids(&v), ["id:R1", "id:AT9"]);
        assert!(open_holds(&v, conn, &b).is_empty());
    }

    #[test]
    fn two_fitting_merchant_postings_settle_nothing() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        let p = pending("P1", "2026-01-05", "100,00", "ARAL STATION 12");
        sync(&v, conn, &body(std::slice::from_ref(&old), Some(&[p]))).unwrap();
        let b = body(
            &[
                old,
                posted("AT8", "2026-01-05", "40,00", "ARAL STATION 12"),
                posted("AT9", "2026-01-06", "72,54", "ARAL STATION 12"),
            ],
            Some(&[]),
        );
        sync(&v, conn, &b).unwrap();
        assert_eq!(
            open_holds(&v, conn, &b),
            ["2026-01-05 -10000"],
            "ambiguous: ask the user"
        );
    }

    /// What the hold hands over keeps the time it was entered: the time of the hand-over would beat
    /// what the user entered on the posting on another device in between.
    #[test]
    fn a_settled_hold_does_not_beat_an_edit_made_on_another_device() {
        let (a, _, dir) = vault();
        let (hold, post) = {
            let db = a.db().unwrap();
            db.execute_batch(
                "INSERT INTO account_groups(id, name) VALUES (900, 'G');
                 INSERT INTO accounts(id, group_id, external_ref, name, kind) VALUES (900, 900, 'k', 'K', 'credit_card');
                 INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents)
                 VALUES (901, 900, 'hold', '2026-01-05', -500), (902, 900, 'post', '2026-01-05', -500);",
            )
            .unwrap();
            (901, 902)
        };
        let create = |name: &str| {
            a.create_category(name.into(), None, String::new(), String::new())
                .unwrap()
        };
        let (old, new) = (create("Alt"), create("Neu"));
        a.set_transaction_category(hold, Some(old)).unwrap();
        a.update_transaction_note(hold, "Alt".into()).unwrap();
        a.set_transaction_checked(hold, true).unwrap();
        let path = dir.path().join("b.db").to_string_lossy().into_owned();
        a.write_snapshot(path.clone()).unwrap();
        let b = Vault::open(path.clone(), vec![7u8; 32]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
        b.set_transaction_category(post, Some(new)).unwrap();
        b.update_transaction_note(post, "Neu".into()).unwrap();
        b.set_transaction_checked(post, true).unwrap();
        b.set_transaction_checked(post, false).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));

        hand_over(&a.db().unwrap(), hold, post).unwrap();
        a.merge_other_vault(path, vec![7u8; 32]).unwrap();
        let kept: (String, String, bool) = a
            .db()
            .unwrap()
            .query_row(
                "SELECT c.name, t.note, t.checked FROM transactions t
                   JOIN categories c ON c.id = t.category_id WHERE t.id = ?1",
                [post],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(kept, ("Neu".into(), "Neu".into(), false));
    }

    /// A hold with a receipt stays open next to its posting until the receipt is moved there. What
    /// the user cleared on the posting by then must not come back from the hold.
    #[test]
    fn a_settled_hold_does_not_refill_what_was_cleared_on_the_posting() {
        let (v, conn, _dir) = vault();
        let p = pending("P1", "2026-01-05", "10,00", "SHOP B");
        sync(&v, conn, &body(&[], Some(&[p]))).unwrap();
        let id = |external: &str| -> i64 {
            v.db()
                .unwrap()
                .query_row(
                    "SELECT id FROM transactions WHERE external_id = ?1",
                    [external],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let hold = id(&format!("{HOLD_PREFIX}id:P1"));
        let receipt = v
            .attach_document_to_booking(hold, "beleg.pdf".into(), b"%PDF-1.4 Beleg".to_vec())
            .unwrap();
        let b = body(&[posted("AT9", "2026-01-06", "10,00", "SHOP B")], Some(&[]));
        sync(&v, conn, &b).unwrap();
        let post = id("id:AT9");
        assert_eq!(ids(&v).len(), 2, "the hold with a receipt stays");

        let category = v
            .create_category("Einkauf".into(), None, String::new(), String::new())
            .unwrap();
        for booking in [hold, post] {
            v.set_transaction_category(booking, Some(category)).unwrap();
            v.update_transaction_note(booking, "Notiz".into()).unwrap();
            v.set_transaction_checked(booking, true).unwrap();
        }
        v.set_transaction_category(post, None).unwrap();
        v.update_transaction_note(post, String::new()).unwrap();
        v.set_transaction_checked(post, false).unwrap();
        v.link_document(receipt, Some(post)).unwrap();
        sync(&v, conn, &b).unwrap();
        assert_eq!(ids(&v), ["id:AT9"], "the hold is settled");
        let left: (Option<i64>, String, bool) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT category_id, note, checked FROM transactions WHERE id = ?1",
                [post],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(left, (None, String::new(), false));
    }

    /// Tags like category, note and check mark: the hold's go to the posting, also when a rule tagged
    /// that before; a posting whose tags the user cleared stays without.
    #[test]
    fn a_settled_hold_hands_over_its_tags() {
        // tags set by hand on the hold and on the posting, and what is left
        for (on_hold, on_post, expected) in [
            (Some(vec!["Urlaub"]), None, vec!["Karte", "Shop", "Urlaub"]),
            (
                Some(vec!["Urlaub"]),
                Some(vec!["Arbeit"]),
                vec!["Arbeit", "Urlaub"],
            ),
            (Some(vec!["Urlaub"]), Some(vec![]), vec![]),
        ] {
            let (v, conn, _dir) = vault();
            let tag = |name: &str| Vault::ensure_tag(&v.db().unwrap(), name).unwrap();
            let id = |external: &str| -> i64 {
                v.db()
                    .unwrap()
                    .query_row(
                        "SELECT id FROM transactions WHERE external_id = ?1",
                        [external],
                        |r| r.get(0),
                    )
                    .unwrap()
            };
            for (pattern, name) in [("SHOP", "Karte"), ("CITY", "Shop")] {
                v.save_rule(crate::models::Rule {
                    id: 0,
                    name: name.into(),
                    category_id: 0,
                    field: crate::models::RuleField::Any,
                    match_kind: crate::models::MatchKind::Keyword,
                    pattern: pattern.into(),
                    case_sensitive: false,
                    min_amount_cents: None,
                    max_amount_cents: None,
                    account_ids: Vec::new(),
                    priority: 10,
                    enabled: true,
                    match_count: 0,
                    tag_ids: vec![tag(name)],
                })
                .unwrap();
            }
            let set = |booking: i64, names: &[&str]| {
                let tags = names.iter().map(|n| tag(n)).collect();
                v.set_booking_tags(booking, tags).unwrap();
            };
            let p = pending("P1", "2026-01-05", "10,00", "SHOP B");
            sync(&v, conn, &body(&[], Some(&[p]))).unwrap();
            let hold = id(&format!("{HOLD_PREFIX}id:P1"));
            if let Some(names) = &on_hold {
                set(hold, names);
            }
            // a receipt keeps the hold open beside the posting
            let receipt = on_post.as_ref().map(|_| {
                v.attach_document_to_booking(hold, "beleg.pdf".into(), b"%PDF-1.4 Beleg".to_vec())
                    .unwrap()
            });
            let b = body(
                &[posted("AT9", "2026-01-06", "10,00", "SHOP B CITY")],
                Some(&[]),
            );
            sync(&v, conn, &b).unwrap();
            let post = id("id:AT9");
            if let (Some(names), Some(receipt)) = (&on_post, receipt) {
                set(post, names);
                v.link_document(receipt, Some(post)).unwrap();
                sync(&v, conn, &b).unwrap();
            }
            assert_eq!(ids(&v), ["id:AT9"], "the hold is settled");
            let mut names: Vec<String> = crate::tags::tags_for_bookings(&v.db().unwrap(), &[post])
                .unwrap()
                .remove(&post)
                .unwrap_or_default()
                .into_iter()
                .map(|t| t.name)
                .collect();
            names.sort();
            assert_eq!(names, expected, "{on_hold:?}, {on_post:?}");
        }
    }

    #[test]
    fn merchant_keys() {
        assert_eq!(
            merchant_key("ARAL PAYBACK PAY  BOCHUM").as_deref(),
            Some("aral")
        );
        assert_eq!(merchant_key("LIDL 2038").as_deref(), Some("lidl"));
        assert_eq!(merchant_key("DM-DROGERIE").as_deref(), Some("dmdrogerie"));
        assert_eq!(merchant_key("H&M").as_deref(), None);
        assert_eq!(merchant_key("").as_deref(), None);
    }

    #[test]
    fn discarding_removes_only_holds() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        let p = pending("P1", "2026-01-05", "1,87", "SHOP B");
        sync(&v, conn, &body(std::slice::from_ref(&old), Some(&[p]))).unwrap();
        let gone = body(&[old], Some(&[]));
        let all: Vec<i64> = v
            .db()
            .unwrap()
            .prepare("SELECT id FROM transactions")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(v.clone().discard_portal_holds(conn, all).unwrap(), 1);
        assert_eq!(ids(&v), ["id:R1"]);
        assert!(open_holds(&v, conn, &gone).is_empty());
        // deleted holds stay deleted, the posted booking still arrives later
        sync(&v, conn, &gone).unwrap();
        assert_eq!(ids(&v), ["id:R1"]);
    }

    #[test]
    fn open_holds_wait_for_posted_bookings() {
        let (v, conn, _dir) = vault();
        let p = pending("P1", "2026-01-05", "1,87", "SHOP B");
        sync(
            &v,
            conn,
            &body(&[posted("R1", "2026-01-02", "10,00", "SHOP A")], Some(&[p])),
        )
        .unwrap();
        // login page / summary only: nothing posted captured yet, no verdict
        assert!(open_holds(&v, conn, &body(&[], Some(&[]))).is_empty());
    }

    /// The portal's transaction list of a period without charges is a complete fetch:
    /// the sheet imports it (nothing new) instead of waiting with "0 erkannt".
    #[test]
    fn an_empty_amex_period_completes_the_fetch() {
        let (v, conn, _dir) = vault();
        sync(
            &v,
            conn,
            &body(&[posted("R1", "2026-11-21", "31,82", "SHOP A")], None),
        )
        .unwrap();
        let last_sync = |v: &Vault| -> Option<i64> {
            v.db()
                .unwrap()
                .query_row(
                    "SELECT last_sync_unix FROM bank_connections WHERE id = ?1",
                    [conn],
                    |r| r.get(0),
                )
                .unwrap()
        };
        sql(&v, "UPDATE bank_connections SET last_sync_unix = 1");
        let empty = r#"{"status":"success","total_count":0,"transactions":[]}"#;
        assert_eq!(
            v.clone()
                .preview_portal_capture(conn, vec![empty.into()], "[]".into())
                .unwrap(),
            1,
            "an empty period counts, so the sheet imports and closes"
        );
        let summary = sync(&v, conn, empty).expect("an empty period is no error");
        assert_eq!(summary.transactions_imported, 0);
        assert!(last_sync(&v) > Some(1), "the fetch is recorded");
        assert_eq!(ids(&v).len(), 1, "earlier bookings stay");
        // a summary with an empty array but without the list's own fields is no verdict,
        // nor is a page past the end of a list that has charges
        for no_verdict in [
            r#"{"summary":{},"transactions":[]}"#,
            r#"{"status":"success","total_count":42,"transactions":[]}"#,
        ] {
            assert_eq!(
                v.clone()
                    .preview_portal_capture(conn, vec![no_verdict.into()], "[]".into())
                    .unwrap(),
                0,
                "{no_verdict}"
            );
            assert!(sync(&v, conn, no_verdict).is_err(), "{no_verdict}");
        }
        // the file import keeps rejecting a statement without bookings
        assert!(
            v.clone()
                .import_statement(conn, "leer.csv".into(), Vec::new(), String::new())
                .is_err()
        );
    }

    /// An empty period is a verdict only when no other source holds a booking: the
    /// visible table is still read, and a pending charge without a balance (nothing to
    /// store it with) keeps the fetch from completing.
    #[test]
    fn an_empty_amex_period_does_not_hide_other_sources() {
        let (v, conn, _dir) = vault();
        let empty = r#"{"status":"success","total_count":0,"transactions":[]}"#;
        let table = r#"[["13.11.2026","Bistro","-9,90"]]"#;
        assert_eq!(
            v.clone()
                .preview_portal_capture(conn, vec![empty.into()], table.into())
                .unwrap(),
            1
        );
        let summary = v
            .clone()
            .import_portal_capture(conn, vec![empty.into()], table.into())
            .unwrap();
        assert_eq!(summary.transactions_imported, 1, "the table row is stored");

        let p = pending("P1", "2026-12-08", "1,87", "SHOP B");
        let pending_only = format!(
            r#"{{"status":"success","total_count":0,"transactions":[],"pending_transactions":[{p}]}}"#
        );
        assert_eq!(
            v.clone()
                .preview_portal_capture(conn, vec![pending_only.clone()], "[]".into())
                .unwrap(),
            0
        );
        assert!(
            sync(&v, conn, &pending_only).is_err(),
            "the hold is not dropped"
        );
    }

    /// Stored holds survive a fetch of an empty period: they are matched or discarded
    /// via the sheet (`portal_open_holds`), never by this import.
    #[test]
    fn an_empty_amex_period_keeps_stored_holds() {
        let (v, conn, _dir) = vault();
        let p = pending("P1", "2026-12-08", "1,87", "SHOP B");
        sync(
            &v,
            conn,
            &body(&[posted("R1", "2026-11-21", "31,82", "SHOP A")], Some(&[p])),
        )
        .unwrap();
        let before = ids(&v);
        assert_eq!(before.len(), 2, "one booking, one hold");
        sync(
            &v,
            conn,
            r#"{"status":"success","total_count":0,"transactions":[]}"#,
        )
        .unwrap();
        assert_eq!(ids(&v), before);
    }

    #[test]
    fn holds_need_a_reported_balance() {
        let (v, conn, _dir) = vault();
        let p = pending("P1", "2026-01-05", "1,87", "SHOP B");
        let no_balance = format!(r#"{{"pending_transactions":[{p}]}}"#);
        assert_eq!(
            v.clone()
                .preview_portal_capture(conn, vec![no_balance.clone()], "[]".into())
                .unwrap(),
            0
        );
        assert!(sync(&v, conn, &no_balance).is_err(), "nothing to store");
        assert!(ids(&v).is_empty());
    }

    #[test]
    fn hold_never_adopts_an_imported_row() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        sync(&v, conn, &body(std::slice::from_ref(&old), Some(&[]))).unwrap();
        sql(
            &v,
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                    currency, counterparty, counterparty_iban, purpose, booking_text)
             SELECT id, 'mm-0123456789abcdef', '2026-01-05', '2026-01-05', -187, 'EUR', 'SHOP B', '', '', ''
               FROM accounts",
        );
        let p = pending("P1", "2026-01-05", "1,87", "SHOP B");
        let b = body(&[old], Some(&[p]));
        sync(&v, conn, &b).unwrap();
        sync(&v, conn, &b).unwrap();
        let ids = ids(&v);
        assert!(
            ids.contains(&"mm-0123456789abcdef".to_string())
                && ids.contains(&format!("{HOLD_PREFIX}id:P1")),
            "imported row and hold side by side: {ids:?}"
        );
    }

    /// A pre-#629 copy that carries a linked receipt (#590) is not handed
    /// over to the hold of its charge: the hand-over deletes the copy, and
    /// the receipt would be left on a deleted booking.
    #[test]
    fn a_pre_629_copy_with_a_linked_receipt_keeps_it() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        sync(&v, conn, &body(std::slice::from_ref(&old), Some(&[]))).unwrap();
        sql(
            &v,
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                    currency, counterparty, counterparty_iban, purpose, booking_text)
             SELECT id, 'id:P3', '2026-01-07', '2026-01-07', -500, 'EUR', 'SHOP', '', '', 'Kartenumsatz'
               FROM accounts;",
        );
        let copy: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT id FROM transactions WHERE external_id = 'id:P3'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        v.attach_document_link(copy, "https://archiv.example/3".into(), "Bon".into())
            .unwrap();
        // P3 is still pending: its hold arrives next to the copy
        let b = body(&[old], Some(&[pending("P3", "2026-01-07", "5,00", "SHOP")]));
        sync(&v, conn, &b).unwrap();
        let on_live_booking: bool = v
            .db()
            .unwrap()
            .query_row(
                "SELECT t.deleted_ms IS NULL FROM document_links l
                   JOIN transactions t ON t.id = l.booking_id",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(on_live_booking);
        assert_eq!(v.list_documents_for_booking(copy).unwrap().len(), 1);
    }

    #[test]
    fn pre_629_copies_are_settled_like_holds() {
        let (v, conn, _dir) = vault();
        let old = posted("R1", "2026-01-02", "10,00", "SHOP A");
        sync(&v, conn, &body(std::slice::from_ref(&old), Some(&[]))).unwrap();
        // what versions before #629 stored for a pending-only capture
        sql(
            &v,
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                    currency, counterparty, counterparty_iban, purpose, booking_text, note, checked)
             SELECT id, 'id:P1', '2026-01-05', '2026-01-05', -187, 'EUR', 'SHOP', '', '', 'Kartenumsatz', 'Notiz', 1
               FROM accounts;
             INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                    currency, counterparty, counterparty_iban, purpose, booking_text)
             SELECT id, 'id:P2', '2026-01-06', '2026-01-06', -999, 'EUR', 'SHOP', '', '', 'Kartenumsatz'
               FROM accounts;
             INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                    currency, counterparty, counterparty_iban, purpose, booking_text)
             SELECT id, 'id:P3', '2026-01-07', '2026-01-07', -500, 'EUR', 'SHOP', '', '', 'Kartenumsatz'
               FROM accounts;",
        );
        let copy = "SELECT id FROM transactions WHERE external_id = 'id:P2'";
        let copy: i64 = v.db().unwrap().query_row(copy, [], |r| r.get(0)).unwrap();
        let tag = v.create_tag("Urlaub".into(), String::new()).unwrap().id;
        v.set_booking_tags(copy, vec![tag]).unwrap();
        // P1 posts under a new id; P2 is gone without a posting; P3 is still pending
        let b = body(
            &[old, posted("AT9", "2026-01-07", "1,87", "SHOP   CITY")],
            Some(&[pending("P3", "2026-01-07", "5,00", "SHOP")]),
        );
        sync(&v, conn, &b).unwrap();
        assert_eq!(
            ids(&v),
            [
                "id:R1",
                &format!("{HOLD_PREFIX}id:P2"),
                "id:AT9",
                &format!("{HOLD_PREFIX}id:P3")
            ],
            "P1 settled, P3 merged into its hold"
        );
        assert_eq!(open_holds(&v, conn, &b), ["2026-01-06 -999"]);
        // the open copy P2 became a hold (shown as pending); the old row is a tombstone
        let db = v.db().unwrap();
        let (text, old_deleted): (String, bool) = db
            .query_row(
                "SELECT h.booking_text, o.deleted_ms IS NOT NULL FROM transactions h, transactions o
                  WHERE h.external_id = 'pending-hold-portal-id:P2' AND o.external_id = 'id:P2'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (text.as_str(), old_deleted),
            ("Kartenumsatz (vorgemerkt)", true)
        );
        let tagged: i64 = db
            .query_row(
                "SELECT count(*) FROM transaction_tags x JOIN transactions h ON h.id = x.transaction_id
                  WHERE h.external_id = 'pending-hold-portal-id:P2'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tagged, 1, "with its tag");
        drop(db);
        let note: String = v
            .db()
            .unwrap()
            .query_row(
                "SELECT note FROM transactions WHERE external_id = 'id:AT9'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(note, "Notiz");
    }
}

/// Several cards and partner cards behind one portal login (#243).
#[cfg(test)]
mod card_tests {
    use super::*;
    use crate::connectors::store_fetch;

    #[test]
    fn amex_partner_cards_are_named() {
        // bookings carry `supplementary_index`; names come from the card-member list
        let b = r#"{"card_member_totals":[
                {"supplementary_index":"00","embossed_name":"MAX MUSTERMANN","account_number":"XXXX-XXXXXX-11111"},
                {"supplementary_index":"01","embossed_name":"ERIKA MUSTERMANN","account_number":"XXXX-XXXXXX-22222"}],
            "transactions":[
                {"charge_date":"2026-11-02","amount":12.5,"description":"REWE","identifier":"T1","supplementary_index":"00"},
                {"charge_date":"2026-11-03","amount":7,"description":"BÄCKER","identifier":"T2","supplementary_index":"01"},
                {"charge_date":"2026-11-04","amount":3,"description":"KIOSK","identifier":"T3","supplementary_index":"02"},
                {"charge_date":"2026-11-05","amount":4,"description":"CAFE","identifier":"T4","embossed_name":"Erika Mustermann"},
                {"charge_date":"2026-11-06","amount":5,"description":"BAR","identifier":"T5"}]}"#;
        let (p, _) = parse_json_bodies(&[b.to_string()], ConnectorKind::AmericanExpress);
        let cards: Vec<Option<&str>> = p.iter().map(|t| t.card.as_deref()).collect();
        assert_eq!(
            cards,
            vec![
                Some("Max Mustermann"),
                Some("Erika Mustermann"),
                Some("Karte 02"),
                Some("Erika Mustermann"),
                None,
            ]
        );
    }

    #[test]
    fn card_label_is_the_name_without_card_number() {
        let o = serde_json::json!({"first_name":"MAX","last_name":"MUSTERMANN","display_account_number":"374912345612345"});
        assert_eq!(
            card_label(o.as_object().unwrap()).as_deref(),
            Some("Max Mustermann")
        );
    }

    #[test]
    fn portal_import_names_card_and_backfills_old_bookings() {
        let dir = crate::test_support::TempDir::new("girocrab-amex-cards");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmericanExpress, String::new(), "Amex".into())
            .unwrap();
        let body = |card: &str| {
            format!(
                r#"{{"transactions":[{{"charge_date":"2026-11-03","amount":19.99,"description":"PAYPAL *HAENDLER 1234567890","identifier":"T1"{card}}}]}}"#
            )
        };
        // first sync: no card fields yet (as before #243)
        v.clone()
            .import_portal_capture(conn, vec![body("")], "[]".into())
            .unwrap();
        // later sync with the card: the existing row gets it, no second row
        v.clone()
            .import_portal_capture(
                conn,
                vec![body(r#","embossed_name":"ERIKA MUSTERMANN""#)],
                "[]".into(),
            )
            .unwrap();
        let rows: Vec<String> = {
            let db = v.db().unwrap();
            let mut st = db
                .prepare("SELECT booking_text FROM transactions WHERE deleted_ms IS NULL AND counterparty LIKE 'PAYPAL%'")
                .unwrap();
            st.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(rows, vec!["Kartenumsatz · Erika Mustermann".to_string()]);
        assert_eq!(
            crate::merchants::payment_method(&rows[0], "", AccountKind::CreditCard, -1999, false),
            "Erika Mustermann"
        );
    }

    #[test]
    fn a_paid_statement_brings_the_stored_card_balance_to_zero() {
        let dir = crate::test_support::TempDir::new("girocrab-amex-paid");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmericanExpress, String::new(), "Amex".into())
            .unwrap();
        let summary = |statement: f64, last: f64, payments: f64| {
            format!(
                r#"{{"cash_advance_balance_amount":0,"debits_balance_amount":0,"last_statement_balance_amount":{last},"remaining_statement_balance_amount":{statement},"statement_balance_amount":{statement},"total_payments_credits_amount":{payments}}}"#
            )
        };
        let tx = r#"{"transactions":[{"charge_date":"2026-10-03","amount":10,"description":"REWE","identifier":"A1"}]}"#;
        let paid = r#"{"transactions":[{"charge_date":"2026-11-12","amount":-123.45,"description":"ZAHLUNG/ÜBERWEISUNG ERHALTEN BESTEN DANK","identifier":"A2"}]}"#;
        // stored and shown: a card stored with 0 shows its open amount, here
        // nothing after the payment (the older charge is outside the fetch)
        let balance = |v: &Vault| -> (i64, i64) {
            let stored = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT balance_cents FROM accounts WHERE deleted_ms IS NULL",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            (stored, v.list_accounts().unwrap()[0].balance_cents)
        };
        // a statement of 123.45 is open
        v.clone()
            .import_portal_capture(
                conn,
                vec![tx.into(), summary(123.45, 123.45, 0.0)],
                "[]".into(),
            )
            .unwrap();
        assert_eq!(balance(&v), (-12345, -12345));
        // paid by direct debit: nothing is owed any more
        v.clone()
            .import_portal_capture(
                conn,
                vec![paid.into(), summary(0.0, 123.45, -123.45)],
                "[]".into(),
            )
            .unwrap();
        assert_eq!(balance(&v), (0, 0));
    }

    #[test]
    fn second_card_gets_its_own_account_after_the_choice() {
        let dir = crate::test_support::TempDir::new("girocrab-amex-two-cards");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(ConnectorKind::AmericanExpress, String::new(), "Amex".into())
            .unwrap();
        let tx = |id: &str, text: &str| {
            format!(
                r#"{{"transactions":[{{"charge_date":"2026-11-03","amount":10,"description":"{text}","identifier":"{id}"}}]}}"#
            )
        };
        let rows = |v: &Vault, account_ref: &str| -> Vec<String> {
            let db = v.db().unwrap();
            let mut q = db
                .prepare(
                    "SELECT t.external_id FROM transactions t JOIN accounts a ON a.id = t.account_id
                      WHERE a.external_ref = ?1 AND t.deleted_ms IS NULL ORDER BY t.external_id",
                )
                .unwrap();
            q.query_map([account_ref], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let base = account_ref(ConnectorKind::AmericanExpress, conn);
        // before: one card, no card keys
        v.clone()
            .import_portal_capture(conn, vec![tx("A1", "REWE")], "[]".into())
            .unwrap();
        // now both cards; the business card's responses come first
        let cards = vec![
            PortalCard {
                key: "aaaa".into(),
                name: "American Express® Card".into(),
                number: "11111".into(),
            },
            PortalCard {
                key: "bbbb".into(),
                name: "Amazon Business American Express® Card".into(),
                number: "22222".into(),
            },
        ];
        v.clone()
            .import_portal_capture_cards(
                conn,
                vec![tx("B1", "OFFICE"), tx("A1", "REWE"), tx("A2", "BAKERY")],
                vec!["bbbb".into(), "aaaa".into(), "aaaa".into()],
                cards.clone(),
                "[]".into(),
            )
            .unwrap();
        // the stored card keeps its account, the new card waits for the choice
        assert_eq!(rows(&v, &base), vec!["id:A1", "id:A2"]);
        let new_ref = format!("{base}-bbbb");
        assert!(rows(&v, &new_ref).is_empty());
        let choices = v.connection_account_choices(conn).unwrap();
        let new_card = choices.iter().find(|c| c.account_ref == new_ref).unwrap();
        assert!(new_card.pending && new_card.existing_connection.is_empty());
        assert_eq!(
            (new_card.name.as_str(), new_card.number.as_str()),
            ("Amazon Business American Express® Card", "22222")
        );
        assert_eq!(
            v.pending_account_selection_connections().unwrap(),
            vec![conn]
        );
        // ticked: its bookings are imported into its own account
        v.clone()
            .set_connection_account_choices(conn, vec![base.clone(), new_ref.clone()])
            .unwrap();
        assert_eq!(rows(&v, &new_ref), vec!["id:B1"]);
        assert_eq!(rows(&v, &base), vec!["id:A1", "id:A2"]);
        // a later sync with both cards asks nothing and imports into both
        v.clone()
            .import_portal_capture_cards(
                conn,
                vec![tx("A3", "CAFE"), tx("B2", "PAPER")],
                vec!["aaaa".into(), "bbbb".into()],
                cards,
                "[]".into(),
            )
            .unwrap();
        assert_eq!(rows(&v, &new_ref), vec!["id:B1", "id:B2"]);
        assert_eq!(rows(&v, &base), vec!["id:A1", "id:A2", "id:A3"]);
        assert!(
            v.pending_account_selection_connections()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn one_card_key_keeps_the_single_account() {
        let groups = parse_cards(
            &[
                r#"{"transactions":[{"charge_date":"2026-11-03","amount":1,"description":"X","identifier":"1"}]}"#.into(),
                r#"{"profile":{"x":1}}"#.into(),
            ],
            &["aaaa".into(), String::new()],
            ConnectorKind::AmericanExpress,
        );
        assert_eq!(groups.len(), 1);
    }

    #[test]
    fn cards_go_to_the_stored_accounts_with_their_digits() {
        let dir = crate::test_support::TempDir::new("girocrab-amex-stored-cards");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![3u8; 32],
        )
        .unwrap();
        let conn = v
            .add_bank_connection(
                ConnectorKind::AmericanExpress,
                String::new(),
                "American Express".into(),
            )
            .unwrap();
        // two card accounts of this login from elsewhere (e.g. a MoneyMoney import)
        let stored = |r: &str, number: &str| RemoteAccount {
            external_ref: r.into(),
            name: "American Express".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: number.into(),
            currency: "EUR".into(),
            kind: AccountKind::CreditCard,
            balance_cents: 0,
            balance_date: "2026-11-01".into(),
        };
        store_fetch(
            &v,
            ConnectorKind::AmericanExpress,
            conn,
            FetchResult {
                accounts: vec![
                    stored("mm:green", "3742-XXXXXX-11111"),
                    stored("mm:business", "3799-XXXXXX-22222"),
                ],
                ..Default::default()
            },
        )
        .unwrap();
        let tx = |id: &str| {
            format!(
                r#"{{"transactions":[{{"charge_date":"2026-11-03","amount":10,"description":"SHOP {id}","identifier":"{id}"}}]}}"#
            )
        };
        let bodies = vec![tx("A1"), tx("B1")];
        let keys = vec!["aaaa".to_string(), "bbbb".to_string()];
        // a capture without card names cannot be placed: held back, nothing stored
        v.clone()
            .import_portal_capture_cards(conn, bodies.clone(), keys.clone(), vec![], "[]".into())
            .unwrap();
        assert_eq!(
            v.pending_account_selection_connections().unwrap(),
            vec![conn]
        );
        // with the switcher's names each card finds its account; the held-back
        // entries of the first try disappear, no account is added
        let cards = vec![
            PortalCard {
                key: "aaaa".into(),
                name: "American Express® Card".into(),
                number: "11111".into(),
            },
            PortalCard {
                key: "bbbb".into(),
                name: "Amazon Business American Express® Card".into(),
                number: "22222".into(),
            },
        ];
        v.clone()
            .import_portal_capture_cards(conn, bodies, keys, cards, "[]".into())
            .unwrap();
        assert!(
            v.pending_account_selection_connections()
                .unwrap()
                .is_empty()
        );
        let choices = v.connection_account_choices(conn).unwrap();
        assert_eq!(
            choices
                .iter()
                .map(|c| c.account_ref.as_str())
                .collect::<Vec<_>>(),
            vec!["mm:green", "mm:business"]
        );
        let db = v.db().unwrap();
        let on = |id: &str| -> String {
            db.query_row(
                "SELECT a.external_ref FROM transactions t JOIN accounts a ON a.id = t.account_id
                  WHERE t.external_id = ?1",
                [format!("id:{id}")],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(
            (on("A1"), on("B1")),
            ("mm:green".into(), "mm:business".into())
        );
    }
}
