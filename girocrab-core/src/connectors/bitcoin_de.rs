//! Bitcoin.de: crypto balances, EUR valuations and account ledger entries via
//! the official Bitcoin.de Trading API v4 (<https://www.bitcoin.de/en/api/tapi/doc>).
//!
//! Authentication uses the user's own read-only API key (`ctx.login_name`, header
//! `X-API-KEY`) and API secret (`ctx.secret`, HMAC-SHA256 in `X-API-SIGNATURE`)
//! with a strictly increasing integer nonce (`X-API-NONCE`).
//!
//!  GET /v4/account                         -> `data.balances.<coin>.total_amount` (2 credits)
//!  GET /v4/:trading_pair/rates             -> `rates.rate_weighted` in EUR (3 credits, optional)
//!  GET /v4/:currency/account/ledger        -> `account_ledger[]`, `page.{current,last}` (3 credits, optional)
//!
//! Only `https://api.bitcoin.de` receives the API key and signature; redirects
//! are never followed. If `showRates` is not granted or a held coin has no EUR
//! pair on Bitcoin.de, the connector falls back to GiroCrab's public EUR spot
//! source (which receives only the ticker symbol, never account data).
//!
//! Bitcoin.de shares a per-account credit quota that regenerates by 1 credit/s.
//! The connector tracks the remaining `credits` returned by each response, paces
//! requests before hitting zero, honours `Retry-After` on HTTP 429 and checks
//! `ctx.cancelled` before and after every wait.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    BankConnector, CancelFlag, ChallengeResponse, ConnectContext, FetchResult, Phase,
    RemoteAccount, RemoteHolding, RemoteSecurityTransaction,
};
use crate::asset_classification::{AssetClass, ClassificationValues};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::{AccountKind, Holding, SecurityDirection, SecurityTransaction};
use crate::money::{cents_rounded, loose_decimal};
use crate::secret::{SecretJson, SecretString};

const BASE: &str = "https://api.bitcoin.de/v4";
/// MD5 of an empty string, mandated by the Bitcoin.de Trading API v4 spec for
/// GET and DELETE requests without POST parameters.
const EMPTY_POST_MD5: &str = "d41d8cd98f00b204e9800998ecf8427e";
/// The depot holding every crypto balance of a Bitcoin.de login.
pub(crate) const DEPOT_REF: &str = "bitcoinde:depot";
/// Optional EUR fiat account if reported in `data.balances.eur`.
pub(crate) const FIAT_EUR_REF: &str = "bitcoinde:fiat:EUR";
const HOME_CURRENCY: &str = "EUR";

/// Credit costs documented by Bitcoin.de Trading API v4.
const COST_ACCOUNT_INFO: i64 = 2;
const COST_RATES: i64 = 3;
const COST_LEDGER: i64 = 3;

/// Upper bound of ledger pages fetched per currency in one sync.
const MAX_PAGES: usize = 50;
/// Maximum retries on HTTP 429 / insufficient credits.
const RATE_LIMIT_TRIES: u32 = 3;
/// Longest wait for a single 429 retry, whatever `Retry-After` says.
const RATE_LIMIT_WAIT_CAP: u64 = 30;
/// Longest proactive credit-pacing wait before a single request.
const CREDIT_WAIT_CAP: u64 = 15;

// Error codes from the official Bitcoin.de Trading API v4 specification.
const ERR_MISSING_HEADER: i64 = 1;
const ERR_INACTIVE_KEY: i64 = 2;
const ERR_INVALID_KEY: i64 = 3;
const ERR_INVALID_NONCE: i64 = 4;
const ERR_INVALID_SIGNATURE: i64 = 5;
const ERR_INSUFFICIENT_CREDITS: i64 = 6;
const ERR_TECHNICAL: i64 = 12;
const ERR_UNAVAILABLE: i64 = 13;
const ERR_NO_PERMISSION: i64 = 14;
const ERR_DATE_TOO_LOW: i64 = 25;
const ERR_PAGE_TOO_HIGH: i64 = 31;
const ERR_KEY_BANNED: i64 = 32;
const ERR_IP_BANNED: i64 = 33;
const ERR_INVALID_PAIR: i64 = 34;
const ERR_INVALID_CURRENCY: i64 = 35;
const ERR_IP_RESTRICTED: i64 = 94;
const ERR_PAIR_DELISTED: i64 = 116;
const ERR_CURRENCY_DELISTED: i64 = 117;

/// Resumable per-currency pagination cursor persisted in `State`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LedgerCursor {
    /// Effective `datetime_start` parameter used for pagination (`None` = API default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    datetime_start: Option<String>,
    /// Original requested `datetime_start` when pagination was narrowed by a
    /// `DateTooLow` (Code 25) fallback or a later-day catch-up scan. Used by
    /// `covered_start()` so pending full-history syncs do not restart already
    /// covered history at page 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    requested_start: Option<String>,
    /// Distinguishes a `DateTooLow` (Code 25) fallback (`Some(true)`) from a
    /// later-day catch-up cursor (`Some(false)`), while preserving backward
    /// compatibility with previously saved fallback cursors that omitted this
    /// field (`None` with both `requested_start` and `datetime_start` set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused_fallback: Option<bool>,
    /// Next 1-based page to request, or `None` once this coin completed its
    /// scan while another coin is still paginating the same multi-sync run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_page: Option<usize>,
    /// ISO day (`YYYY-MM-DD`) on which this coin last completed its scan
    /// (`next_page == None`). On any sync on a later day while another coin is
    /// still paginating, this coin catches up from `completed_on - 1 day`
    /// instead of being skipped until cursors clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    completed_on: Option<String>,
}

impl LedgerCursor {
    /// Earliest requested bound already covered by this cursor.
    fn covered_start(&self) -> Option<&str> {
        self.requested_start
            .as_deref()
            .or(self.datetime_start.as_deref())
    }

    /// Whether this cursor represents a `DateTooLow`-narrowed scan, including
    /// legacy cursors serialized before `refused_fallback` existed.
    fn is_refused_fallback(&self) -> bool {
        self.refused_fallback.unwrap_or_else(|| {
            self.requested_start.is_some()
                && self.datetime_start.is_some()
                && self.next_page.is_some()
        })
    }
}

/// Persistent state stored encrypted in the vault between syncs.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    last_nonce: u64,
    /// Lower-case crypto tickers ever reported by `/account` (strictly monotonic,
    /// never retired), so a coin sold or withdrawn to zero always keeps
    /// importing its closing ledger entries.
    #[serde(default)]
    tracked_currencies: Vec<String>,
    /// Active pagination cursors when a multi-page ledger scan spans more than
    /// one sync (`MAX_PAGES` cap or transient mid-pagination error).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ledger_cursors: BTreeMap<String, LedgerCursor>,
}

/// Result of paginating one cryptocurrency's account ledger within a single sync.
enum LedgerOutcome {
    Complete {
        txs: Vec<RemoteSecurityTransaction>,
        /// Set when Bitcoin.de rejected an earlier `datetime_start` (Code 25)
        /// and the fetch fell back to an explicit shorter window (`YYYY-MM-DD`).
        refused_fallback_day: Option<String>,
    },
    Paused {
        txs: Vec<RemoteSecurityTransaction>,
        cursor: LedgerCursor,
        refused_fallback_day: Option<String>,
    },
    Failed {
        txs: Vec<RemoteSecurityTransaction>,
        cursor: LedgerCursor,
        refused_fallback_day: Option<String>,
        error: ApiFailure,
    },
}

/// Classification of a Bitcoin.de API error so callers can isolate optional
/// endpoints (`showRates`, `showAccountLedger`) without losing holdings.
#[derive(Debug)]
enum ApiFailure {
    NoPermission,
    UnsupportedMarket,
    DateTooLow,
    PageTooHigh,
    Core(CoreError),
}

impl From<CoreError> for ApiFailure {
    fn from(e: CoreError) -> Self {
        Self::Core(e)
    }
}

/// Optional EUR spot fallback hook (Coinbase in production, fake in tests).
type SpotFn = Box<
    dyn Fn(&str) -> Pin<Box<dyn Future<Output = CoreResult<Option<f64>>> + Send>> + Send + Sync,
>;

#[cfg(test)]
#[derive(Debug, Clone)]
struct RecordedRequest {
    uri: String,
    api_key: String,
    nonce: u64,
    signature: String,
}

#[cfg(test)]
type MockTransport =
    Box<dyn Fn(RecordedRequest) -> CoreResult<(u16, Option<String>, Value)> + Send + Sync>;

fn default_spot_fn() -> SpotFn {
    Box::new(|symbol: &str| {
        let sym = symbol.to_string();
        Box::pin(async move { crate::crypto::prices::eur_spot(&sym).await })
    })
}

fn unexpected(status: u16) -> CoreError {
    CoreError::protocol(trf(
        "Bitcoin.de: Unerwartete Antwort der API (HTTP {0}).",
        &[&status],
    ))
}

fn incomplete() -> CoreError {
    CoreError::protocol(tr("Bitcoin.de: Unvollständige Daten in der Antwort."))
}

/// Whether `requested_start` reaches further back than a saved cursor's
/// `datetime_start` (`None` = API default / unbounded earliest window).
fn cursor_is_superseded(saved_start: Option<&str>, requested_start: Option<&str>) -> bool {
    match (saved_start, requested_start) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(saved), Some(req)) => req < saved,
    }
}

// ------------------------------------------------------------------ signing & helpers

/// Computes `X-API-SIGNATURE` for a GET request according to the Bitcoin.de
/// Trading API v4 specification: lowercase hex HMAC-SHA256 over
/// `GET#<full_uri>#<api_key>#<nonce>#<md5("")>`.
pub(crate) fn sign_get(uri: &str, api_key: &str, nonce: u64, api_secret: &str) -> String {
    let payload = format!("GET#{uri}#{api_key}#{nonce}#{EMPTY_POST_MD5}");
    let mut mac =
        Hmac::<Sha256>::new_from_slice(api_secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(payload.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

fn decimal(v: &Value) -> Option<Decimal> {
    match v {
        Value::String(s) if !s.trim().is_empty() => loose_decimal(s.trim()),
        Value::Number(n) => loose_decimal(&n.to_string()),
        _ => None,
    }
}

fn text(v: &Value) -> &str {
    v.as_str().map(str::trim).unwrap_or_default()
}

/// Parses a numeric `Retry-After` header in seconds, or falls back to `fallback`.
/// Returns `None` when the server asks for a delay longer than `RATE_LIMIT_WAIT_CAP`
/// so the caller fails retryably instead of retrying before `Retry-After` expires.
fn retry_wait(retry_after: Option<&str>, fallback: u64) -> Option<u64> {
    match retry_after.and_then(|s| s.trim().parse::<u64>().ok()) {
        Some(secs) if secs > RATE_LIMIT_WAIT_CAP => None,
        Some(secs) => Some(secs.max(1)),
        None => Some(fallback.clamp(1, RATE_LIMIT_WAIT_CAP)),
    }
}

/// First numeric error code in Bitcoin.de's `errors` array, if any.
fn first_error_code(v: &Value) -> Option<i64> {
    let first = v["errors"].as_array()?.first()?;
    first["code"]
        .as_i64()
        .or_else(|| first["code"].as_str().and_then(|s| s.trim().parse().ok()))
}

fn coin_name(currency_lower: &str) -> String {
    match currency_lower {
        "btc" => "Bitcoin".into(),
        "eth" => "Ethereum".into(),
        "bch" => "Bitcoin Cash".into(),
        "btg" => "Bitcoin Gold".into(),
        "ltc" => "Litecoin".into(),
        "xrp" => "XRP".into(),
        "doge" => "Dogecoin".into(),
        "sol" => "Solana".into(),
        "trx" => "Tron".into(),
        "usdc" => "USD Coin".into(),
        "usdt" => "Tether".into(),
        other => other.to_ascii_uppercase(),
    }
}

/// Valid currency key: 2..=10 ASCII alphanumeric characters, lower-cased.
fn normalize_currency_key(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    ((2..=10).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(s)
}

/// Parses `GET /v4/account` (`showAccountInfo`) into `(crypto_balances, eur_balance)`.
/// Currencies are returned sorted by lowercase ticker for deterministic order.
fn parse_balances(v: &Value) -> CoreResult<(BTreeMap<String, Decimal>, Option<Decimal>)> {
    let balances = v["data"]["balances"].as_object().ok_or_else(incomplete)?;
    let mut crypto = BTreeMap::new();
    let mut eur = None;
    for (raw_key, entry) in balances {
        let Some(cur) = normalize_currency_key(raw_key) else {
            continue;
        };
        let total = if !entry["total_amount"].is_null() {
            decimal(&entry["total_amount"])
        } else {
            decimal(&entry["amount"])
        }
        .ok_or_else(incomplete)?;
        if total < Decimal::ZERO {
            return Err(incomplete());
        }
        if cur == "eur" {
            eur = Some(total);
        } else {
            crypto.insert(cur, total);
        }
    }
    Ok((crypto, eur))
}

/// Parses `GET /v4/:pair/rates` (`showRates`) and returns the weighted EUR price per coin.
fn parse_rate(v: &Value) -> CoreResult<Decimal> {
    let rates = &v["rates"];
    let rate = decimal(&rates["rate_weighted"])
        .or_else(|| decimal(&rates["rate_weighted_3h"]))
        .or_else(|| decimal(&rates["rate_weighted_12h"]))
        .filter(|r| *r > Decimal::ZERO)
        .ok_or_else(incomplete)?;
    Ok(rate)
}

/// Converts a `YYYY-MM-DD` start date into RFC 3339 for `showAccountLedger`.
fn rfc3339_start(since: &str) -> Option<String> {
    let d = crate::dates::parse_iso(since.trim())?;
    Some(format!("{}T00:00:00+00:00", crate::dates::iso(d)))
}

/// Returns `00:00:00+00:00` for one calendar day before `day` (`YYYY-MM-DD`),
/// providing a 1-day overlap across time zones when catching up a completed coin.
fn prev_day_rfc3339(day: &str) -> Option<String> {
    let d = crate::dates::parse_iso(day.trim())?;
    Some(format!(
        "{}T00:00:00+00:00",
        crate::dates::iso(d - crate::dates::days(1))
    ))
}

/// Merges retained failure/cancel state (`last_nonce` + newly discovered
/// `tracked_currencies`) onto the currently stored `state_json` row so
/// concurrent `cancel_full_history`/`request_full_history` cursor resets or
/// newer nonces from another session are never overwritten.
pub(super) fn merge_kept_state(
    current: Option<&SecretJson>,
    kept: &SecretJson,
) -> Option<SecretJson> {
    let kept: State = kept.decode().ok()?;
    let mut merged: State = match current.filter(|s| !s.is_empty()) {
        Some(s) => s.decode().ok()?,
        None => State::default(),
    };
    merged.last_nonce = merged.last_nonce.max(kept.last_nonce);
    let currencies: BTreeSet<String> = merged
        .tracked_currencies
        .into_iter()
        .chain(kept.tracked_currencies)
        .collect();
    merged.tracked_currencies = currencies.into_iter().collect();
    SecretJson::encode(&merged).ok()
}

/// Parses an RFC 3339 ledger timestamp (e.g. `"2015-08-13T10:20:27+02:00"`) into
/// a local calendar day `YYYY-MM-DD`.
fn local_day(raw: &str) -> Option<String> {
    let s = raw.trim();
    if let Ok(ts) = s.parse::<jiff::Timestamp>() {
        return Some(crate::dates::iso(crate::dates::local_date(ts)));
    }
    // Fallback for plain YYYY-MM-DD dates (validated against the calendar).
    crate::dates::parse_iso(s).map(crate::dates::iso)
}

fn ledger_direction_and_label(entry_type: &str) -> (SecurityDirection, String) {
    match entry_type {
        "buy" => (SecurityDirection::Buy, tr("Kauf").into()),
        "sell" => (SecurityDirection::Sell, tr("Verkauf").into()),
        "inpayment" => (SecurityDirection::Other, tr("Einzahlung").into()),
        "payout" => (SecurityDirection::Other, tr("Auszahlung").into()),
        "affiliate" => (SecurityDirection::Other, tr("Affiliate-Provision").into()),
        "welcome_btc" => (SecurityDirection::Other, tr("Willkommensbonus").into()),
        "kickback" => (SecurityDirection::Other, tr("Gebührenerstattung").into()),
        "outgoing_fee_voluntary" => (SecurityDirection::Fee, tr("Netzwerkgebühr").into()),
        "buy_yubikey" | "buy_goldshop" | "buy_diamondshop" => {
            (SecurityDirection::Sell, tr("Kauf (Shop)").into())
        }
        other => (SecurityDirection::Other, other.to_string()),
    }
}

/// Extracts `(currency_to_trade, currency_to_pay)` objects from a ledger entry's
/// `trade` block, handling both the current v4 schema (flat or wrapped in
/// `primary_currency` / `secondary_currency`) and the legacy `<coin>` / `euro`
/// layout shown in Bitcoin.de's official examples.
fn trade_legs<'a>(trade: &'a Value, coin: &str) -> (Option<&'a Value>, Option<&'a Value>) {
    let to_trade = [
        &trade["currency_to_trade"],
        &trade["primary_currency"]["currency_to_trade"],
        &trade[coin],
    ]
    .into_iter()
    .find(|v| v.is_object());
    let to_pay = [
        &trade["currency_to_pay"],
        &trade["secondary_currency"]["currency_to_pay"],
        &trade["euro"],
    ]
    .into_iter()
    .find(|v| v.is_object());
    (to_trade, to_pay)
}

/// Infers the quote currency (upper-case) of a trade leg.
fn infer_quote_currency(trade: &Value, to_pay: Option<&Value>, coin: &str) -> String {
    if let Some(c) = to_pay
        .map(|p| text(&p["currency"]))
        .filter(|c| !c.is_empty())
    {
        return c.to_ascii_uppercase();
    }
    if trade["euro"].is_object() {
        return HOME_CURRENCY.into();
    }
    let pair = text(&trade["trading_pair"]).to_ascii_lowercase();
    if let Some(rest) = pair.strip_prefix(coin)
        && !rest.is_empty()
    {
        return rest.to_ascii_uppercase();
    }
    for suffix in ["eur", "usdc", "usdt", "btc"] {
        if pair.ends_with(suffix) && pair.len() > suffix.len() {
            return suffix.to_ascii_uppercase();
        }
    }
    HOME_CURRENCY.into()
}

/// Stable, unique `external_id` for a ledger entry. Scoping by currency and type
/// prevents collisions when a C2C trade produces one entry in each currency's ledger.
fn ledger_external_id(
    coin: &str,
    entry_type: &str,
    reference: &str,
    date_raw: &str,
    cashflow_raw: &str,
    balance_raw: &str,
) -> String {
    if !reference.is_empty() {
        return format!("bitcoinde:{coin}:{entry_type}:{reference}");
    }
    let mut h = Sha256::new();
    h.update(coin.as_bytes());
    h.update(b"|");
    h.update(entry_type.as_bytes());
    h.update(b"|");
    h.update(date_raw.as_bytes());
    h.update(b"|");
    h.update(cashflow_raw.as_bytes());
    h.update(b"|");
    h.update(balance_raw.as_bytes());
    let digest = hex::encode(&h.finalize()[..12]);
    format!("bitcoinde:{coin}:{entry_type}:{digest}")
}

/// Maps one entry of `account_ledger` for `coin` to a depot activity.
fn parse_ledger_entry(coin: &str, entry: &Value) -> CoreResult<Option<RemoteSecurityTransaction>> {
    let date_raw = text(&entry["date"]);
    let day = local_day(date_raw).ok_or_else(incomplete)?;
    let entry_type = text(&entry["type"]);
    if entry_type.is_empty() {
        return Err(incomplete());
    }
    let cashflow = decimal(&entry["cashflow"]).ok_or_else(incomplete)?;
    if cashflow.is_zero() {
        return Ok(None);
    }
    let trade = entry.get("trade").filter(|t| t.is_object());
    let reference = {
        let r = text(&entry["reference"]);
        if !r.is_empty() {
            r
        } else {
            trade.map(|t| text(&t["trade_id"])).unwrap_or_default()
        }
    };
    let external_id = ledger_external_id(
        coin,
        entry_type,
        reference,
        date_raw,
        text(&entry["cashflow"]),
        text(&entry["balance"]),
    );
    let (direction, booking_text) = ledger_direction_and_label(entry_type);
    let ticker = coin.to_ascii_uppercase();
    let name = coin_name(coin);

    let mut quantity_dec = cashflow.abs();
    let mut currency = HOME_CURRENCY.to_string();
    let mut price_cents = 0i64;
    let mut value_cents = 0i64;
    let mut fees_cents = 0i64;

    if let Some(trade) = trade {
        let (to_trade, to_pay) = trade_legs(trade, coin);
        let trade_coin = to_trade
            .map(|t| text(&t["currency"]).to_ascii_lowercase())
            .unwrap_or_default();
        // Only apply trade price/volume when this ledger is for the traded asset itself;
        // on the quote-currency side of a C2C trade (`ethbtc` in the `btc` ledger), `price`
        // is quoted per ETH, not per BTC, so keep `cashflow.abs()` without a cross-price.
        if trade_coin.is_empty() || trade_coin == coin {
            if let Some(gross_qty) = to_trade
                .and_then(|t| decimal(&t["before_fee"]))
                .filter(|q| *q > Decimal::ZERO)
            {
                quantity_dec = gross_qty;
            }
            currency = infer_quote_currency(trade, to_pay, coin);
            let price_dec = decimal(&trade["price"]).filter(|p| *p > Decimal::ZERO);
            let pay_before = to_pay.and_then(|p| decimal(&p["before_fee"]));
            let pay_after = to_pay.and_then(|p| decimal(&p["after_fee"]));

            price_cents = price_dec.and_then(cents_rounded).unwrap_or(0);
            value_cents = pay_before
                .map(|d| d.abs())
                .and_then(cents_rounded)
                .or_else(|| {
                    price_dec.and_then(|p| quantity_dec.checked_mul(p).and_then(cents_rounded))
                })
                .unwrap_or(0);
            fees_cents = match (pay_before, pay_after) {
                (Some(b), Some(a)) => cents_rounded((b - a).abs()).unwrap_or(0),
                _ => 0,
            };
        }
    }

    Ok(Some(RemoteSecurityTransaction {
        account_ref: DEPOT_REF.into(),
        external_id: external_id.clone(),
        cash_external_id: String::new(),
        transaction: SecurityTransaction {
            id: 0,
            account_id: 0,
            external_id,
            booking_date: day.clone(),
            settlement_date: day,
            isin: String::new(),
            wkn: ticker,
            name,
            direction,
            quantity: quantity_dec.to_f64().unwrap_or(0.0),
            price_cents,
            currency,
            value_cents,
            fees_cents,
            taxes_cents: 0,
            accrued_interest_cents: 0,
            fx_rate: None,
            booking_text,
            cash_transaction_id: None,
            net_only: false,
        },
    }))
}

/// Builds the Bitcoin.de depot account and holdings from positive crypto
/// balances and their EUR prices.
fn build_depot(
    balances: &BTreeMap<String, Decimal>,
    rates: &BTreeMap<String, Option<Decimal>>,
    today: &str,
    out: &mut FetchResult,
) -> CoreResult<()> {
    let mut total_cents = 0i64;
    for (coin, qty) in balances {
        if qty.is_zero() {
            continue;
        }
        let rate = rates.get(coin).copied().flatten();
        let price_cents = rate.and_then(cents_rounded).unwrap_or(0);
        let value_cents = match rate {
            Some(r) => qty
                .checked_mul(r)
                .and_then(cents_rounded)
                .ok_or_else(incomplete)?,
            None => 0,
        };
        total_cents = total_cents
            .checked_add(value_cents)
            .ok_or_else(incomplete)?;
        out.holdings.push(RemoteHolding {
            classification: ClassificationValues {
                asset_class: Some(AssetClass::Crypto),
                instrument: None,
            },
            direct_crypto: true,
            account_ref: DEPOT_REF.into(),
            holding: Holding {
                isin: String::new(),
                wkn: coin.to_ascii_uppercase(),
                name: coin_name(coin),
                quantity: qty.to_f64().unwrap_or(0.0),
                current_price_cents: price_cents,
                purchase_price_cents: 0,
                value_cents,
                ..Default::default()
            },
        });
    }
    out.accounts.push(RemoteAccount {
        external_ref: DEPOT_REF.into(),
        name: "Bitcoin.de Depot".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: HOME_CURRENCY.into(),
        kind: AccountKind::Brokerage,
        balance_cents: total_cents,
        balance_date: today.to_string(),
    });
    // An empty depot is a complete inventory too.
    out.holdings_fetched.push(DEPOT_REF.into());
    out.balances_reported.push(DEPOT_REF.into());
    Ok(())
}

// ------------------------------------------------------------------ connector

pub struct BitcoinDeConnector {
    client: Option<reqwest::Client>,
    api_key: String,
    api_secret: SecretString,
    state: State,
    /// Snapshot of `State` loaded from the vault before this sync began, so
    /// `state_after_failed_fetch` keeps the consumed `last_nonce` and any newly
    /// discovered `tracked_currencies` without advancing discarded `ledger_cursors`.
    initial_state: State,
    credits: Option<i64>,
    account_info: Option<Value>,
    rates_allowed: bool,
    spot_fallback: SpotFn,
    #[cfg(test)]
    mock_transport: Option<MockTransport>,
}

impl Default for BitcoinDeConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl BitcoinDeConnector {
    pub fn new() -> Self {
        Self {
            client: None,
            api_key: String::new(),
            api_secret: SecretString::default(),
            state: State::default(),
            initial_state: State::default(),
            credits: None,
            account_info: None,
            rates_allowed: true,
            spot_fallback: default_spot_fn(),
            #[cfg(test)]
            mock_transport: None,
        }
    }

    #[cfg(test)]
    fn with_mock(transport: MockTransport, spot_fallback: SpotFn) -> Self {
        Self {
            spot_fallback,
            mock_transport: Some(transport),
            ..Self::new()
        }
    }

    fn next_nonce(&mut self) -> u64 {
        let now_ms = jiff::Timestamp::now().as_millisecond().max(0) as u64;
        let next = now_ms.max(self.state.last_nonce.saturating_add(1));
        self.state.last_nonce = next;
        next
    }

    fn load_state(&mut self, ctx: &ConnectContext) {
        if !ctx.state.is_empty()
            && let Ok(s) = ctx.state.decode::<State>()
        {
            self.state.last_nonce = self.state.last_nonce.max(s.last_nonce);
            self.state.tracked_currencies = s.tracked_currencies;
            self.state.ledger_cursors = s.ledger_cursors;
            self.initial_state = self.state.clone();
        }
    }

    /// Executes one signed GET request against `api.bitcoin.de/v4` with
    /// credit pacing, Error-Code 4 nonce recovery, HTTP 429 retry and cancel checks.
    async fn get(
        &mut self,
        cancelled: &CancelFlag,
        path: &str,
        query: &[(&str, &str)],
        credit_cost: i64,
    ) -> Result<Value, ApiFailure> {
        let url = if query.is_empty() {
            url::Url::parse(&format!("{BASE}{path}"))
        } else {
            url::Url::parse_with_params(&format!("{BASE}{path}"), query)
        }
        .map_err(|_| unexpected(0))?;

        let mut rate_tries = 0u32;
        let mut nonce_retried = false;

        loop {
            if cancelled.is_set() {
                return Err(CoreError::SessionClosed.into());
            }
            if let Some(remaining) = self.credits
                && remaining < credit_cost
            {
                let wait = (credit_cost - remaining).clamp(1, CREDIT_WAIT_CAP as i64) as u64;
                tokio::time::sleep(Duration::from_secs(wait)).await;
                if cancelled.is_set() {
                    return Err(CoreError::SessionClosed.into());
                }
            }

            let nonce = self.next_nonce();
            let signature = sign_get(url.as_str(), &self.api_key, nonce, self.api_secret.expose());

            let (status, retry_after, v) = {
                #[cfg(test)]
                if let Some(ref mock) = self.mock_transport {
                    mock(RecordedRequest {
                        uri: url.as_str().to_string(),
                        api_key: self.api_key.clone(),
                        nonce,
                        signature,
                    })?
                } else {
                    self.send_http(url.clone(), nonce, signature).await?
                }
                #[cfg(not(test))]
                {
                    self.send_http(url.clone(), nonce, signature).await?
                }
            };
            if let Some(c) = v["credits"].as_i64() {
                self.credits = Some(c);
            }
            let code = first_error_code(&v);

            // Recover once from a stale nonce using the server's reported last valid nonce.
            if code == Some(ERR_INVALID_NONCE) && !nonce_retried {
                nonce_retried = true;
                if let Some(server_nonce) = v["nonce"].as_u64() {
                    self.state.last_nonce = self.state.last_nonce.max(server_nonce);
                }
                continue;
            }

            if status == 429 || code == Some(ERR_INSUFFICIENT_CREDITS) {
                rate_tries += 1;
                if rate_tries <= RATE_LIMIT_TRIES
                    && let Some(wait) =
                        retry_wait(retry_after.as_deref(), credit_cost.max(3) as u64)
                {
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    continue;
                }
                return Err(CoreError::Network {
                    message: tr(
                        "Bitcoin.de: API-Limit (Credits) erreicht. Bitte in einigen Sekunden erneut synchronisieren.",
                    )
                    .into(),
                }
                .into());
            }

            if code == Some(ERR_NO_PERMISSION) {
                return Err(ApiFailure::NoPermission);
            }
            if matches!(
                code,
                Some(
                    ERR_INVALID_PAIR
                        | ERR_INVALID_CURRENCY
                        | ERR_PAIR_DELISTED
                        | ERR_CURRENCY_DELISTED
                )
            ) {
                return Err(ApiFailure::UnsupportedMarket);
            }
            if code == Some(ERR_DATE_TOO_LOW) {
                return Err(ApiFailure::DateTooLow);
            }
            if code == Some(ERR_PAGE_TOO_HIGH) {
                return Err(ApiFailure::PageTooHigh);
            }
            if code == Some(ERR_IP_RESTRICTED) {
                return Err(CoreError::Authentication {
                    message: tr(
                        "Bitcoin.de: Zugriff wegen IP-Adressbeschränkung des API-Schlüssels abgelehnt. Bitte die Einstellungen unter „mein Bitcoin.de → Trading-API“ prüfen.",
                    )
                    .into(),
                }
                .into());
            }
            if matches!(
                code,
                Some(
                    ERR_MISSING_HEADER
                        | ERR_INACTIVE_KEY
                        | ERR_INVALID_KEY
                        | ERR_INVALID_SIGNATURE
                        | ERR_KEY_BANNED
                        | ERR_IP_BANNED
                )
            ) || matches!(status, 401 | 403)
            {
                return Err(CoreError::Authentication {
                    message: tr(
                        "Bitcoin.de: API-Schlüssel oder API-Secret ungültig oder gesperrt. Bitte unter „mein Bitcoin.de → Trading-API“ prüfen.",
                    )
                    .into(),
                }
                .into());
            }
            if matches!(code, Some(ERR_TECHNICAL | ERR_UNAVAILABLE))
                || (500..=599).contains(&status)
            {
                return Err(CoreError::Network {
                    message: trf(
                        "Bitcoin.de: Die API ist vorübergehend nicht erreichbar (HTTP {0}). Bitte später erneut versuchen.",
                        &[&status],
                    ),
                }
                .into());
            }
            if (200..=299).contains(&status) && v.is_object() && code.is_none() {
                return Ok(v);
            }
            return Err(unexpected(status).into());
        }
    }

    /// Sends one signed HTTPS GET to `https://api.bitcoin.de/v4/...`.
    async fn send_http(
        &self,
        url: url::Url,
        nonce: u64,
        signature: String,
    ) -> CoreResult<(u16, Option<String>, Value)> {
        let client = self.client.as_ref().ok_or(CoreError::SessionClosed)?;
        let resp = client
            .get(url)
            .header("X-API-KEY", &self.api_key)
            .header("X-API-NONCE", nonce.to_string())
            .header("X-API-SIGNATURE", signature)
            .header("Accept", "application/json")
            .send()
            .await?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|h| h.to_str().ok())
            .map(str::to_string);
        let v = super::read_json_or_null(resp).await;
        Ok((status, retry_after, v))
    }

    /// EUR price for `coin` (lowercase): Bitcoin.de `showRates` first, then
    /// GiroCrab's public EUR spot source if `showRates` is not permitted or the
    /// coin has no EUR pair on Bitcoin.de.
    async fn eur_rate(
        &mut self,
        cancelled: &CancelFlag,
        coin: &str,
    ) -> CoreResult<Option<Decimal>> {
        if self.rates_allowed {
            let path = format!("/{coin}eur/rates");
            match self.get(cancelled, &path, &[], COST_RATES).await {
                Ok(v) => return parse_rate(&v).map(Some),
                Err(ApiFailure::NoPermission) => {
                    self.rates_allowed = false;
                }
                Err(ApiFailure::UnsupportedMarket) => {}
                Err(ApiFailure::Core(e)) => return Err(e),
                Err(ApiFailure::DateTooLow | ApiFailure::PageTooHigh) => {}
            }
        }
        let symbol = coin.to_ascii_uppercase();
        match (self.spot_fallback)(&symbol).await? {
            Some(price) => Ok(Decimal::try_from(price).ok().filter(|r| *r > Decimal::ZERO)),
            None => Ok(None),
        }
    }

    /// Fetches up to `MAX_PAGES` ledger pages for one cryptocurrency starting at
    /// `start_page` for `datetime_start`, returning a resumable cursor if capped
    /// or interrupted mid-pagination.
    async fn fetch_currency_ledger(
        &mut self,
        cancelled: &CancelFlag,
        coin: &str,
        start_page: usize,
        mut datetime_start: Option<String>,
        mut requested_start: Option<String>,
        mut refused_fallback: bool,
    ) -> LedgerOutcome {
        let path = format!("/{coin}/account/ledger");
        let mut out = Vec::new();
        let mut page = start_page.max(1);
        let mut pages_fetched = 0usize;
        let mut refused_fallback_day: Option<String> = None;

        loop {
            if pages_fetched >= MAX_PAGES {
                return LedgerOutcome::Paused {
                    txs: out,
                    cursor: LedgerCursor {
                        refused_fallback: requested_start.as_ref().map(|_| refused_fallback),
                        datetime_start,
                        requested_start,
                        next_page: Some(page),
                        completed_on: None,
                    },
                    refused_fallback_day,
                };
            }
            let page_str = page.to_string();
            let mut query: Vec<(&str, &str)> = vec![("type", "all"), ("page", page_str.as_str())];
            if let Some(ref start) = datetime_start {
                query.push(("datetime_start", start.as_str()));
            }
            let v = match self.get(cancelled, &path, &query, COST_LEDGER).await {
                Ok(v) => v,
                Err(ApiFailure::DateTooLow) => {
                    // Never omit `datetime_start` (Bitcoin.de defaults to only 10 days).
                    // Try the explicit 90-day bound once; otherwise report the limitation.
                    let fallback_day = crate::dates::iso(
                        crate::dates::today() - crate::dates::days(super::history::QUIET_MAX_DAYS),
                    );
                    let fallback_start = rfc3339_start(&fallback_day);
                    let can_narrow = match (datetime_start.as_deref(), fallback_start.as_deref()) {
                        (Some(cur), Some(fb)) => cur < fb,
                        _ => false,
                    };
                    if can_narrow && refused_fallback_day.is_none() {
                        if requested_start.is_none() {
                            requested_start = datetime_start.clone();
                        }
                        datetime_start = fallback_start;
                        refused_fallback = true;
                        refused_fallback_day = Some(fallback_day);
                        page = 1;
                        continue;
                    }
                    return LedgerOutcome::Failed {
                        txs: out,
                        cursor: LedgerCursor {
                            refused_fallback: requested_start.as_ref().map(|_| refused_fallback),
                            datetime_start,
                            requested_start,
                            next_page: Some(page),
                            completed_on: None,
                        },
                        refused_fallback_day,
                        error: ApiFailure::DateTooLow,
                    };
                }
                Err(ApiFailure::PageTooHigh) => break,
                Err(error) => {
                    return LedgerOutcome::Failed {
                        txs: out,
                        cursor: LedgerCursor {
                            refused_fallback: requested_start.as_ref().map(|_| refused_fallback),
                            datetime_start,
                            requested_start,
                            next_page: Some(page),
                            completed_on: None,
                        },
                        refused_fallback_day,
                        error,
                    };
                }
            };
            let Some(entries) = v["account_ledger"].as_array() else {
                return LedgerOutcome::Failed {
                    txs: out,
                    cursor: LedgerCursor {
                        refused_fallback: requested_start.as_ref().map(|_| refused_fallback),
                        datetime_start,
                        requested_start,
                        next_page: Some(page),
                        completed_on: None,
                    },
                    refused_fallback_day,
                    error: ApiFailure::Core(incomplete()),
                };
            };
            for entry in entries {
                match parse_ledger_entry(coin, entry) {
                    Ok(Some(tx)) => out.push(tx),
                    Ok(None) => {}
                    Err(e) => {
                        return LedgerOutcome::Failed {
                            txs: out,
                            cursor: LedgerCursor {
                                refused_fallback: requested_start
                                    .as_ref()
                                    .map(|_| refused_fallback),
                                datetime_start,
                                requested_start,
                                next_page: Some(page),
                                completed_on: None,
                            },
                            refused_fallback_day,
                            error: ApiFailure::Core(e),
                        };
                    }
                }
            }
            pages_fetched += 1;
            let last = v["page"]["last"].as_u64().unwrap_or(page as u64) as usize;
            if page >= last || entries.is_empty() {
                break;
            }
            page += 1;
        }
        LedgerOutcome::Complete {
            txs: out,
            refused_fallback_day,
        }
    }
}

#[async_trait]
impl BankConnector for BitcoinDeConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        let api_key = ctx.login_name.trim();
        let api_secret = ctx.secret.expose().trim();
        if api_key.is_empty() || api_secret.is_empty() {
            return Err(CoreError::Authentication {
                message: tr("Bitte API-Schlüssel und API-Secret eingeben.").into(),
            });
        }
        self.api_key = api_key.to_string();
        self.api_secret = SecretString::new(api_secret.to_string());
        self.load_state(ctx);
        self.client = Some(
            super::client_builder(Duration::from_secs(60))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        );
        match self
            .get(&ctx.cancelled, "/account", &[], COST_ACCOUNT_INFO)
            .await
        {
            Ok(v) => {
                self.account_info = Some(v);
                Ok(Phase::Ready)
            }
            Err(ApiFailure::NoPermission) => Err(CoreError::Authentication {
                message: tr(
                    "Bitcoin.de: Dem API-Schlüssel fehlt die Berechtigung „showAccountInfo“. Bitte unter „mein Bitcoin.de → Trading-API“ aktivieren.",
                )
                .into(),
            }),
            Err(ApiFailure::Core(e)) => Err(e),
            Err(_) => Err(unexpected(422)),
        }
    }

    async fn respond(&mut self, _ctx: &ConnectContext, _r: ChallengeResponse) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let cancelled = &ctx.cancelled;
        let account_info = match self.account_info.take() {
            Some(v) => v,
            None => match self
                .get(cancelled, "/account", &[], COST_ACCOUNT_INFO)
                .await
            {
                Ok(v) => v,
                Err(ApiFailure::NoPermission) => {
                    return Err(CoreError::Authentication {
                        message: tr(
                            "Bitcoin.de: Dem API-Schlüssel fehlt die Berechtigung „showAccountInfo“. Bitte unter „mein Bitcoin.de → Trading-API“ aktivieren.",
                        )
                        .into(),
                    });
                }
                Err(ApiFailure::Core(e)) => return Err(e),
                Err(_) => return Err(unexpected(422)),
            },
        };

        let (crypto_balances, eur_balance) = parse_balances(&account_info)?;
        let today = super::today();
        let mut out = FetchResult::default();
        let fetch_fiat = !ctx.skipped_accounts.contains(FIAT_EUR_REF)
            && ctx
                .only_account
                .as_deref()
                .is_none_or(|r| r == FIAT_EUR_REF);
        let fetch_depot = !ctx.skipped_accounts.contains(DEPOT_REF)
            && ctx.only_account.as_deref().is_none_or(|r| r == DEPOT_REF);

        // Optional EUR fiat account when reported by Bitcoin.de.
        if fetch_fiat
            && let Some(eur) = eur_balance
            && (!eur.is_zero() || ctx.since_by_account.contains_key(FIAT_EUR_REF))
        {
            out.accounts.push(RemoteAccount {
                external_ref: FIAT_EUR_REF.into(),
                name: "Bitcoin.de Cash (EUR)".into(),
                owner: String::new(),
                iban: String::new(),
                account_number: String::new(),
                currency: HOME_CURRENCY.into(),
                kind: AccountKind::Checking,
                balance_cents: cents_rounded(eur).ok_or_else(incomplete)?,
                balance_date: today.clone(),
            });
            out.balances_reported.push(FIAT_EUR_REF.into());
        }

        if fetch_depot {
            // Keep `tracked_currencies` strictly monotonic (union of all currencies
            // ever reported in `/account`, including zero-balance coins so a first
            // sync still imports historical sales/withdrawals). Only positive
            // balances are valued as depot holdings below.
            let mut ledger_coins: BTreeSet<String> =
                self.state.tracked_currencies.iter().cloned().collect();
            ledger_coins.extend(crypto_balances.keys().cloned());
            self.state.tracked_currencies = ledger_coins.iter().cloned().collect();

            // Value held coins in EUR. On a transient network error we keep the
            // stored depot intact instead of writing a 0 balance (ADR 0001).
            let mut rates: BTreeMap<String, Option<Decimal>> = BTreeMap::new();
            let mut rate_error: Option<CoreError> = None;
            for (coin, qty) in &crypto_balances {
                if qty.is_zero() {
                    continue;
                }
                match self.eur_rate(cancelled, coin).await {
                    Ok(Some(r)) => {
                        rates.insert(coin.clone(), Some(r));
                    }
                    Ok(None) => {
                        rates.insert(coin.clone(), None);
                        out.warnings.push(trf(
                            "Bitcoin.de: Für {0} ist kein Euro-Kurs verfügbar; die Position wird mit 0,00 € bewertet.",
                            &[&coin.to_ascii_uppercase()],
                        ));
                    }
                    Err(e @ (CoreError::Authentication { .. } | CoreError::SessionClosed)) => {
                        return Err(e);
                    }
                    Err(e) => {
                        rate_error = Some(e);
                        break;
                    }
                }
            }

            if let Some(e) = rate_error {
                let requested_start = rfc3339_start(ctx.since_for(DEPOT_REF));
                for coin in &ledger_coins {
                    let keep_existing = self.state.ledger_cursors.get(coin).is_some_and(|c| {
                        !cursor_is_superseded(c.covered_start(), requested_start.as_deref())
                    });
                    if !keep_existing {
                        self.state.ledger_cursors.insert(
                            coin.clone(),
                            LedgerCursor {
                                datetime_start: requested_start.clone(),
                                requested_start: None,
                                refused_fallback: None,
                                next_page: Some(1),
                                completed_on: None,
                            },
                        );
                    }
                }
                out.history_incomplete = true;
                out.warnings.push(trf(
                    "Bitcoin.de: Die aktuellen Kurse konnten nicht abgerufen werden ({0}). Der gespeicherte Depotstand bleibt.",
                    &[&e],
                ));
            } else {
                build_depot(&crypto_balances, &rates, &today, &mut out)?;

                // Work on a local copy of `ledger_cursors` so a mid-loop abort
                // (`SessionClosed` / auth error) never marks unsaved coins done in
                // `state_after_failed_fetch()`.
                let requested_start = rfc3339_start(ctx.since_for(DEPOT_REF));
                let mut next_cursors = self.state.ledger_cursors.clone();
                let mut ledger_permitted = true;

                for coin in &ledger_coins {
                    if !ledger_permitted {
                        break;
                    }
                    let mut restored_complete_bounds: Option<(Option<String>, Option<String>)> =
                        None;
                    let (start_page, coin_start, coin_requested, was_refused_fallback) =
                        match next_cursors.get(coin) {
                            Some(c)
                                if !cursor_is_superseded(
                                    c.covered_start(),
                                    requested_start.as_deref(),
                                ) =>
                            {
                                match c.next_page {
                                    None => match c.completed_on.as_deref() {
                                        Some(day) if day < today.as_str() => {
                                            let catchup = prev_day_rfc3339(day)
                                                .or_else(|| rfc3339_start(day));
                                            restored_complete_bounds = Some((
                                                c.datetime_start.clone(),
                                                c.requested_start.clone(),
                                            ));
                                            (
                                                1,
                                                catchup,
                                                c.covered_start().map(str::to_string),
                                                false,
                                            )
                                        }
                                        _ => continue,
                                    },
                                    Some(p) => (
                                        p.max(1),
                                        c.datetime_start.clone(),
                                        c.requested_start.clone(),
                                        c.is_refused_fallback(),
                                    ),
                                }
                            }
                            _ => (1, requested_start.clone(), None, false),
                        };

                    match self
                        .fetch_currency_ledger(
                            cancelled,
                            coin,
                            start_page,
                            coin_start.clone(),
                            coin_requested.clone(),
                            was_refused_fallback,
                        )
                        .await
                    {
                        LedgerOutcome::Complete {
                            txs,
                            refused_fallback_day,
                        } => {
                            out.security_transactions.extend(txs);
                            let warning_day = refused_fallback_day.or_else(|| {
                                was_refused_fallback
                                    .then_some(coin_start.as_deref())
                                    .flatten()
                                    .and_then(|s| s.get(..10))
                                    .map(str::to_string)
                            });
                            if let Some(day) = warning_day {
                                out.warnings.push(super::history::refused_warning(
                                    &format!("Bitcoin.de ({})", coin.to_ascii_uppercase()),
                                    &day,
                                ));
                            }
                            let (done_start, done_requested) =
                                restored_complete_bounds.unwrap_or((coin_start, coin_requested));
                            next_cursors.insert(
                                coin.clone(),
                                LedgerCursor {
                                    datetime_start: done_start,
                                    requested_start: done_requested,
                                    refused_fallback: None,
                                    next_page: None,
                                    completed_on: Some(today.clone()),
                                },
                            );
                        }
                        LedgerOutcome::Paused {
                            txs,
                            cursor,
                            refused_fallback_day,
                        } => {
                            out.security_transactions.extend(txs);
                            if let Some(day) = refused_fallback_day {
                                out.warnings.push(super::history::refused_warning(
                                    &format!("Bitcoin.de ({})", coin.to_ascii_uppercase()),
                                    &day,
                                ));
                            }
                            next_cursors.insert(coin.clone(), cursor);
                        }
                        LedgerOutcome::Failed {
                            error: ApiFailure::NoPermission,
                            ..
                        } => {
                            ledger_permitted = false;
                            out.keep_pending_history = true;
                            out.warnings.push(
                                tr(
                                    "Bitcoin.de: Ohne die API-Berechtigung „showAccountLedger“ werden nur Bestände abgerufen, keine Depot-Aktivitäten.",
                                )
                                .into(),
                            );
                        }
                        LedgerOutcome::Failed {
                            error: ApiFailure::UnsupportedMarket,
                            ..
                        } => {
                            next_cursors.remove(coin);
                        }
                        LedgerOutcome::Failed {
                            error:
                                ApiFailure::Core(
                                    e @ (CoreError::Authentication { .. }
                                    | CoreError::SessionClosed),
                                ),
                            ..
                        } => return Err(e),
                        LedgerOutcome::Failed {
                            txs,
                            cursor,
                            refused_fallback_day,
                            error: ApiFailure::Core(e),
                        } => {
                            out.security_transactions.extend(txs);
                            if let Some(day) = refused_fallback_day {
                                out.warnings.push(super::history::refused_warning(
                                    &format!("Bitcoin.de ({})", coin.to_ascii_uppercase()),
                                    &day,
                                ));
                            }
                            next_cursors.insert(coin.clone(), cursor);
                            out.warnings.push(trf(
                                "Bitcoin.de: Der Kontoauszug für {0} konnte nicht abgerufen werden ({1}).",
                                &[&coin.to_ascii_uppercase(), &e],
                            ));
                        }
                        LedgerOutcome::Failed {
                            txs,
                            cursor,
                            error: ApiFailure::DateTooLow,
                            ..
                        } => {
                            out.security_transactions.extend(txs);
                            next_cursors.insert(coin.clone(), cursor);
                            out.warnings.push(trf(
                                "Bitcoin.de: Der angeforderte Zeitraum für {0} wurde abgelehnt; der Kontoauszug ist unvollständig.",
                                &[&coin.to_ascii_uppercase()],
                            ));
                        }
                        LedgerOutcome::Failed {
                            txs,
                            cursor,
                            refused_fallback_day,
                            error: ApiFailure::PageTooHigh,
                        } => {
                            out.security_transactions.extend(txs);
                            let warning_day = refused_fallback_day.or_else(|| {
                                cursor
                                    .is_refused_fallback()
                                    .then_some(cursor.datetime_start.as_deref())
                                    .flatten()
                                    .and_then(|s| s.get(..10))
                                    .map(str::to_string)
                            });
                            if let Some(day) = warning_day {
                                out.warnings.push(super::history::refused_warning(
                                    &format!("Bitcoin.de ({})", coin.to_ascii_uppercase()),
                                    &day,
                                ));
                            }
                            let (done_start, done_requested) = restored_complete_bounds
                                .unwrap_or((cursor.datetime_start, cursor.requested_start));
                            next_cursors.insert(
                                coin.clone(),
                                LedgerCursor {
                                    datetime_start: done_start,
                                    requested_start: done_requested,
                                    refused_fallback: None,
                                    next_page: None,
                                    completed_on: Some(today.clone()),
                                },
                            );
                        }
                    }
                }

                if ledger_permitted {
                    next_cursors.retain(|k, _| ledger_coins.contains(k));
                    if next_cursors.values().any(|c| c.next_page.is_some()) {
                        out.history_incomplete = true;
                        self.state.ledger_cursors = next_cursors;
                    } else {
                        self.state.ledger_cursors.clear();
                    }
                }
            }
        }

        out.state = SecretJson::encode(&self.state).ok();
        Ok(out)
    }

    fn state_after_failed_fetch(&self) -> Option<SecretJson> {
        let nonce_advanced = self.state.last_nonce > self.initial_state.last_nonce;
        let currencies_grew =
            self.state.tracked_currencies != self.initial_state.tracked_currencies;
        if !nonce_advanced && !currencies_grew {
            return None;
        }
        let mut kept = self.initial_state.clone();
        kept.last_nonce = kept.last_nonce.max(self.state.last_nonce);
        let merged: BTreeSet<String> = kept
            .tracked_currencies
            .into_iter()
            .chain(self.state.tracked_currencies.iter().cloned())
            .collect();
        kept.tracked_currencies = merged.into_iter().collect();
        SecretJson::encode(&kept).ok()
    }
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    // synthetic data
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;
    use crate::models::ConnectorKind;
    use crate::vault::Vault;

    fn ctx(key: &str, secret: &str) -> ConnectContext {
        ConnectContext {
            connection_id: 1,
            login_name: key.into(),
            secret: SecretString::new(secret.into()),
            since: "2026-01-01".into(),
            ..Default::default()
        }
    }

    fn no_spot() -> SpotFn {
        Box::new(|_| Box::pin(async { Ok(None) }))
    }

    fn fixed_spot(eur: f64) -> SpotFn {
        Box::new(move |_| Box::pin(async move { Ok(Some(eur)) }))
    }

    type MockReply = (u16, Option<String>, Value);

    fn mock_connector(
        replies: Vec<MockReply>,
        spot: SpotFn,
    ) -> (BitcoinDeConnector, Arc<Mutex<Vec<RecordedRequest>>>) {
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let recorded_bg = recorded.clone();
        let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
        let transport: MockTransport = Box::new(move |req| {
            recorded_bg.lock().unwrap().push(req);
            Ok(queue
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| (500, None, json!({"errors": [{"code": 12}]}))))
        });
        (BitcoinDeConnector::with_mock(transport, spot), recorded)
    }

    fn ok_json(v: Value) -> MockReply {
        (200, None, v)
    }

    #[test]
    fn signature_matches_official_v4_get_formula() {
        // Official doc GET example:
        // GET#https://api.bitcoin.de/v4/orders?type=buy&amount=5.3&price=255.5#MY_API_KEY#1234567#d41d8cd98f00b204e9800998ecf8427e
        let sig = sign_get(
            "https://api.bitcoin.de/v4/orders?type=buy&amount=5.3&price=255.5",
            "MY_API_KEY",
            1_234_567,
            "MY_API_SECRET",
        );
        assert_eq!(sig.len(), 64);
        assert!(sig.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        // Deterministic and sensitive to every field
        assert_eq!(
            sig,
            sign_get(
                "https://api.bitcoin.de/v4/orders?type=buy&amount=5.3&price=255.5",
                "MY_API_KEY",
                1_234_567,
                "MY_API_SECRET",
            )
        );
        assert_ne!(
            sig,
            sign_get(
                "https://api.bitcoin.de/v4/orders?type=buy&amount=5.3&price=255.5",
                "MY_API_KEY",
                1_234_568,
                "MY_API_SECRET",
            )
        );
        assert_ne!(
            sig,
            sign_get(
                "https://api.bitcoin.de/v4/orders?type=buy&amount=5.3&price=255.5",
                "MY_API_KEY",
                1_234_567,
                "OTHER_SECRET",
            )
        );
    }

    #[test]
    fn parse_balances_reads_crypto_and_optional_eur_and_rejects_broken_payloads() {
        let answer = json!({
            "data": {
                "balances": {
                    "btc": { "available_amount": "0.5", "reserved_amount": "0.25", "total_amount": "0.75" },
                    "eth": { "available_amount": "2.0", "reserved_amount": "0", "total_amount": "2.0" },
                    "ltc": { "available_amount": "0", "reserved_amount": "0", "total_amount": "0" },
                    "eur": { "available_amount": "100.00", "reserved_amount": "0.00", "total_amount": "100.00" }
                }
            },
            "errors": [],
            "credits": 18
        });
        let (crypto, eur) = parse_balances(&answer).unwrap();
        assert_eq!(crypto.len(), 3);
        assert_eq!(crypto["btc"].to_string(), "0.75");
        assert_eq!(crypto["eth"].to_string(), "2.0");
        assert_eq!(crypto["ltc"].to_string(), "0");
        assert_eq!(eur.unwrap().to_string(), "100.00");

        // Missing balances object -> incomplete, never an empty depot
        assert!(parse_balances(&json!({"data": {}})).is_err());
        // Negative balance -> incomplete
        assert!(
            parse_balances(&json!({
                "data": { "balances": { "btc": { "total_amount": "-1" } } }
            }))
            .is_err()
        );
    }

    #[test]
    fn parse_ledger_handles_v4_trade_legacy_trade_german_comma_and_c2c() {
        // Official v4 sell example with German comma in EUR amounts
        let sell = json!({
            "date": "2026-08-13T10:20:27+02:00",
            "type": "sell",
            "reference": "NVP39U",
            "trade": {
                "trade_id": "NVP39U",
                "trading_pair": "btceur",
                "price": "50000.50",
                "primary_currency": {
                    "currency_to_trade": {
                        "currency": "btc",
                        "before_fee": "0.50000000",
                        "after_fee": "0.49500000"
                    }
                },
                "secondary_currency": {
                    "currency_to_pay": {
                        "currency": "eur",
                        "before_fee": "25000,25",
                        "after_fee": "24750,25"
                    }
                }
            },
            "cashflow": "-0.50000000",
            "balance": "1.25000000"
        });
        let tx = parse_ledger_entry("btc", &sell).unwrap().unwrap();
        assert_eq!(tx.external_id, "bitcoinde:btc:sell:NVP39U");
        assert_eq!(tx.transaction.direction, SecurityDirection::Sell);
        assert_eq!(tx.transaction.wkn, "BTC");
        assert_eq!(tx.transaction.name, "Bitcoin");
        assert_eq!(tx.transaction.currency, "EUR");
        assert_eq!(tx.transaction.price_cents, 5_000_050);
        assert_eq!(tx.transaction.value_cents, 2_500_025);
        assert_eq!(tx.transaction.fees_cents, 25_000);
        assert!((tx.transaction.quantity - 0.5).abs() < 1e-9);

        // Legacy buy layout (`btc` + `euro`)
        let buy = json!({
            "date": "2026-08-10T12:12:41+02:00",
            "type": "buy",
            "reference": "HCRBEL",
            "trade": {
                "trade_id": "HCRBEL",
                "price": "40000",
                "btc": { "before_fee": "0.10000000", "after_fee": "0.09900000" },
                "euro": { "before_fee": "4000,00", "after_fee": "3960,00" }
            },
            "cashflow": "0.09900000",
            "balance": "1.75000000"
        });
        let tx = parse_ledger_entry("btc", &buy).unwrap().unwrap();
        assert_eq!(tx.external_id, "bitcoinde:btc:buy:HCRBEL");
        assert_eq!(tx.transaction.direction, SecurityDirection::Buy);
        assert_eq!(tx.transaction.currency, "EUR");
        assert_eq!(tx.transaction.value_cents, 400_000);
        assert_eq!(tx.transaction.fees_cents, 4_000);

        // C2C trade (`ethbtc`): keeps BTC as quote currency, never pretends EUR (#569)
        let c2c = json!({
            "date": "2026-08-14T11:00:00+02:00",
            "type": "buy",
            "reference": "ETHBTC-1",
            "trade": {
                "trade_id": "ETHBTC-1",
                "trading_pair": "ethbtc",
                "price": "0.05",
                "currency_to_trade": { "currency": "eth", "before_fee": "2.0", "after_fee": "1.98" },
                "currency_to_pay": { "currency": "btc", "before_fee": "0.10", "after_fee": "0.099" }
            },
            "cashflow": "1.98",
            "balance": "2.98"
        });
        let tx = parse_ledger_entry("eth", &c2c).unwrap().unwrap();
        assert_eq!(tx.external_id, "bitcoinde:eth:buy:ETHBTC-1");
        assert_eq!(tx.transaction.currency, "BTC");
        // Quote-currency leg of the same C2C trade in the BTC ledger: distinct id, no bogus price
        let c2c_quote = parse_ledger_entry("btc", &c2c).unwrap().unwrap();
        assert_eq!(c2c_quote.external_id, "bitcoinde:btc:buy:ETHBTC-1");
        assert_eq!(c2c_quote.transaction.price_cents, 0);
        assert_eq!(c2c_quote.transaction.value_cents, 0);

        // Payout without trade + empty reference yields deterministic hashed id
        let payout = json!({
            "date": "2026-08-12T13:05:02+02:00",
            "type": "payout",
            "reference": "",
            "cashflow": "-0.10000000",
            "balance": "1.15000000"
        });
        let a = parse_ledger_entry("btc", &payout).unwrap().unwrap();
        let b = parse_ledger_entry("btc", &payout).unwrap().unwrap();
        assert_eq!(a.external_id, b.external_id);
        assert!(a.external_id.starts_with("bitcoinde:btc:payout:"));
        assert_eq!(a.transaction.direction, SecurityDirection::Other);
        assert_eq!(a.transaction.value_cents, 0);
    }

    #[tokio::test]
    async fn begin_requires_both_api_key_and_secret() {
        let mut c = BitcoinDeConnector::new();
        assert!(matches!(
            c.begin(&ctx("", "secret")).await,
            Err(CoreError::Authentication { .. })
        ));
        assert!(matches!(
            c.begin(&ctx("key", "")).await,
            Err(CoreError::Authentication { .. })
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn full_sync_fetches_depot_rates_and_paginated_ledger_with_valid_signatures() {
        let (mut c, recorded) = mock_connector(
            vec![
                // 1. begin -> GET /v4/account
                ok_json(json!({
                    "data": {
                        "balances": {
                            "btc": { "available_amount": "0.5", "reserved_amount": "0", "total_amount": "0.5" },
                            "eth": { "available_amount": "0", "reserved_amount": "0", "total_amount": "0" }
                        }
                    },
                    "errors": [],
                    "credits": 18
                })),
                // 2. GET /v4/btceur/rates
                ok_json(json!({
                    "trading_pair": "btceur",
                    "rates": { "rate_weighted": "60000.00", "rate_weighted_3h": "60000.00", "rate_weighted_12h": "59500.00" },
                    "errors": [],
                    "credits": 15
                })),
                // 3. GET /v4/btc/account/ledger page 1 of 2
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2026-02-01T10:00:00+01:00",
                        "type": "buy",
                        "reference": "TRADE1",
                        "trade": {
                            "trade_id": "TRADE1",
                            "trading_pair": "btceur",
                            "price": "58000.00",
                            "currency_to_trade": { "currency": "btc", "before_fee": "0.5", "after_fee": "0.495" },
                            "currency_to_pay": { "currency": "eur", "before_fee": "29000.00", "after_fee": "28710.00" }
                        },
                        "cashflow": "0.495",
                        "balance": "0.495"
                    }],
                    "page": { "current": 1, "last": 2 },
                    "errors": [],
                    "credits": 12
                })),
                // 4. GET /v4/btc/account/ledger page 2 of 2
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2026-02-02T12:00:00+01:00",
                        "type": "inpayment",
                        "reference": "TXHASH1",
                        "cashflow": "0.005",
                        "balance": "0.5"
                    }],
                    "page": { "current": 2, "last": 2 },
                    "errors": [],
                    "credits": 9
                })),
                // 5. GET /v4/eth/account/ledger (zero-balance coin checked on first sync)
                ok_json(json!({
                    "account_ledger": [],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 6
                })),
            ],
            no_spot(),
        );

        let context = ctx("test-api-key", "test-api-secret");
        assert!(matches!(c.begin(&context).await.unwrap(), Phase::Ready));
        let res = c.fetch(&context).await.unwrap();

        assert_eq!(res.accounts.len(), 1);
        assert_eq!(res.accounts[0].external_ref, DEPOT_REF);
        assert_eq!(res.accounts[0].kind, AccountKind::Brokerage);
        assert_eq!(res.accounts[0].balance_cents, 3_000_000);
        assert_eq!(res.holdings.len(), 1);
        assert_eq!(res.holdings[0].holding.wkn, "BTC");
        assert_eq!(res.holdings[0].holding.name, "Bitcoin");
        assert_eq!(res.holdings[0].holding.current_price_cents, 6_000_000);
        assert_eq!(res.holdings[0].holding.value_cents, 3_000_000);
        assert!(res.holdings[0].direct_crypto);
        assert_eq!(res.security_transactions.len(), 2);
        assert!(res.warnings.is_empty());

        // Verify every outgoing request targeted https://api.bitcoin.de/v4/... with
        // strictly increasing nonces and valid HMAC-SHA256 signatures.
        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 5);
        assert_eq!(reqs[0].uri, "https://api.bitcoin.de/v4/account");
        assert_eq!(reqs[1].uri, "https://api.bitcoin.de/v4/btceur/rates");
        assert!(
            reqs[2]
                .uri
                .starts_with("https://api.bitcoin.de/v4/btc/account/ledger?")
        );
        assert!(reqs[2].uri.contains("page=1"));
        assert!(reqs[3].uri.contains("page=2"));
        assert!(
            reqs[4]
                .uri
                .starts_with("https://api.bitcoin.de/v4/eth/account/ledger?")
        );
        let mut prev_nonce = 0u64;
        for r in &reqs {
            assert_eq!(r.api_key, "test-api-key");
            assert!(r.nonce > prev_nonce, "nonce must strictly increase");
            prev_nonce = r.nonce;
            let expected = sign_get(&r.uri, "test-api-key", r.nonce, "test-api-secret");
            assert_eq!(r.signature, expected);
        }
        // State records last_nonce and tracked currencies
        let saved: State = res.state.clone().unwrap().decode().unwrap();
        assert_eq!(saved.last_nonce, prev_nonce);
        assert_eq!(saved.tracked_currencies, vec!["btc", "eth"]);

        // Persist into a real encrypted Vault twice and verify deduplication
        let path = crate::test_support::thread_temp_path("bitcoinde-sync.db");
        let vault = Vault::open(path.to_string_lossy().to_string(), vec![9u8; 32]).unwrap();
        let cid = vault
            .add_bank_connection(ConnectorKind::BitcoinDe, "Bitcoin.de".into(), "demo".into())
            .unwrap();
        let first = crate::connectors::persist::store_fetch(
            &vault,
            ConnectorKind::BitcoinDe,
            cid,
            res.clone(),
        )
        .unwrap();
        assert_eq!(first.accounts_updated, 1);
        assert_eq!(first.holdings, 1);
        let acc_id = vault.list_accounts().unwrap()[0].id;
        assert_eq!(vault.list_holdings(acc_id).unwrap().len(), 1);
        assert_eq!(vault.list_security_transactions(acc_id).unwrap().len(), 2);

        // Re-sync with identical data: no duplicate holdings or depot activities
        let _second =
            crate::connectors::persist::store_fetch(&vault, ConnectorKind::BitcoinDe, cid, res)
                .unwrap();
        assert_eq!(vault.list_accounts().unwrap().len(), 1);
        assert_eq!(vault.list_holdings(acc_id).unwrap().len(), 1);
        assert_eq!(vault.list_security_transactions(acc_id).unwrap().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn missing_optional_permissions_fall_back_gracefully_and_keep_depot() {
        let (mut c, _) = mock_connector(
            vec![
                // showAccountInfo OK
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.2" } } },
                    "errors": [],
                    "credits": 10
                })),
                // showRates -> code 14 (no permission) -> falls back to spot_fallback
                (
                    403,
                    None,
                    json!({ "errors": [{ "message": "No action permission for api key", "code": 14 }], "credits": 10 }),
                ),
                // showAccountLedger -> code 14 (no permission) -> warning, depot kept
                (
                    403,
                    None,
                    json!({ "errors": [{ "message": "No action permission for api key", "code": 14 }], "credits": 10 }),
                ),
            ],
            fixed_spot(50_000.0),
        );

        let context = ctx("k", "s");
        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();

        assert_eq!(res.accounts.len(), 1);
        assert_eq!(res.accounts[0].balance_cents, 1_000_000);
        assert_eq!(res.holdings.len(), 1);
        assert!(res.security_transactions.is_empty());
        assert_eq!(res.warnings.len(), 1);
        assert!(res.warnings[0].contains("showAccountLedger"));
    }

    #[tokio::test(start_paused = true)]
    async fn invalid_nonce_recovers_once_and_429_honours_retry_after() {
        let (mut c, recorded) = mock_connector(
            vec![
                // First begin attempt -> code 4 invalid nonce with server nonce far in future
                (
                    400,
                    None,
                    json!({ "errors": [{ "message": "Invalid nonce", "code": 4 }], "nonce": 9_999_999_999_999u64, "credits": 10 }),
                ),
                // Retry with bumped nonce -> 429 with Retry-After: 2
                (
                    429,
                    Some("2".into()),
                    json!({ "errors": [{ "message": "Insufficient credits", "code": 6 }], "credits": -2 }),
                ),
                // Next retry -> 200 OK (empty account)
                ok_json(json!({
                    "data": { "balances": {} },
                    "errors": [],
                    "credits": 10
                })),
            ],
            no_spot(),
        );

        let context = ctx("k", "s");
        assert!(matches!(c.begin(&context).await.unwrap(), Phase::Ready));
        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[1].nonce > 9_999_999_999_999);
        assert!(reqs[2].nonce > reqs[1].nonce);
    }

    #[tokio::test(start_paused = true)]
    async fn rate_network_failure_does_not_overwrite_depot_with_zero() {
        let (mut c, recorded) = mock_connector(
            vec![
                // showAccountInfo OK
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "1.0" } } },
                    "errors": [],
                    "credits": 10
                })),
                // showRates -> HTTP 503
                (
                    503,
                    None,
                    json!({ "errors": [{ "message": "Trading api currently unavailable", "code": 13 }], "credits": 10 }),
                ),
            ],
            no_spot(),
        );

        let mut context = ctx("k", "s");
        context.state = SecretJson::encode(&json!({
            "last_nonce": 50,
            "tracked_currencies": ["btc"],
            "ledger_cursors": {
                "btc": { "datetime_start": "2024-01-01T00:00:00+00:00", "next_page": 3 }
            }
        }))
        .unwrap();
        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();

        // Depot must NOT be overwritten with a bogus 0 balance, ledger is not
        // queried while rates are failing, and existing cursors stay intact.
        assert!(res.accounts.is_empty());
        assert!(res.holdings.is_empty());
        assert!(res.holdings_fetched.is_empty());
        assert!(res.history_incomplete);
        assert_eq!(res.warnings.len(), 1);
        assert_eq!(recorded.lock().unwrap().len(), 2);
        let state_val: Value = res.state.unwrap().decode().unwrap();
        assert_eq!(state_val["ledger_cursors"]["btc"]["next_page"], 3);
    }

    #[tokio::test(start_paused = true)]
    async fn zero_balance_coin_stays_tracked_after_ledger_failure_and_recovers_closing_activity() {
        // Sync 1: btc held -> added to tracked_currencies
        let (mut c1, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 10
                })),
                ok_json(json!({
                    "rates": { "rate_weighted": "60000.00" },
                    "errors": [],
                    "credits": 10
                })),
                ok_json(json!({
                    "account_ledger": [],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 10
                })),
            ],
            no_spot(),
        );
        let ctx1 = ctx("k", "s");
        c1.begin(&ctx1).await.unwrap();
        let res1 = c1.fetch(&ctx1).await.unwrap();

        // Sync 2: btc sold to 0, ledger call fails with 503 -> btc must stay tracked
        let (mut c2, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0" } } },
                    "errors": [],
                    "credits": 10
                })),
                (
                    503,
                    None,
                    json!({ "errors": [{ "message": "Unavailable", "code": 13 }], "credits": 10 }),
                ),
            ],
            no_spot(),
        );
        let mut ctx2 = ctx("k", "s");
        ctx2.state = res1.state.unwrap();
        c2.begin(&ctx2).await.unwrap();
        let res2 = c2.fetch(&ctx2).await.unwrap();
        assert!(res2.history_incomplete);
        let s2: Value = res2.state.clone().unwrap().decode().unwrap();
        assert_eq!(s2["tracked_currencies"], json!(["btc"]));

        // Sync 3: btc still 0, ledger recovers -> closing sell entry is imported
        let (mut c3, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0" } } },
                    "errors": [],
                    "credits": 10
                })),
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2026-02-10T10:00:00+01:00",
                        "type": "sell",
                        "reference": "CLOSE1",
                        "cashflow": "-0.5",
                        "balance": "0"
                    }],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 10
                })),
            ],
            no_spot(),
        );
        let mut ctx3 = ctx("k", "s");
        ctx3.state = res2.state.unwrap();
        c3.begin(&ctx3).await.unwrap();
        let res3 = c3.fetch(&ctx3).await.unwrap();
        assert!(!res3.history_incomplete);
        assert_eq!(res3.security_transactions.len(), 1);
        assert_eq!(
            res3.security_transactions[0].external_id,
            "bitcoinde:btc:sell:CLOSE1"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn scoped_cash_sync_skips_depot_and_preserves_tracking_and_cursors() {
        let (mut c, recorded) = mock_connector(
            vec![ok_json(json!({
                "data": {
                    "balances": {
                        "btc": { "total_amount": "0" },
                        "eur": { "total_amount": "250.00" }
                    }
                },
                "errors": [],
                "credits": 10
            }))],
            no_spot(),
        );
        let mut context = ctx("k", "s");
        context.only_account = Some(FIAT_EUR_REF.into());
        context.state = SecretJson::encode(&json!({
            "last_nonce": 100,
            "tracked_currencies": ["btc"],
            "ledger_cursors": {
                "btc": { "datetime_start": "2025-01-01T00:00:00+00:00", "next_page": 2 }
            }
        }))
        .unwrap();

        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();

        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].uri, "https://api.bitcoin.de/v4/account");
        assert_eq!(res.accounts.len(), 1);
        assert_eq!(res.accounts[0].external_ref, FIAT_EUR_REF);
        assert_eq!(res.accounts[0].balance_cents, 25_000);
        assert!(res.holdings.is_empty());
        assert!(res.security_transactions.is_empty());
        assert!(!res.history_incomplete);

        let state_val: Value = res.state.unwrap().decode().unwrap();
        assert!(state_val["last_nonce"].as_u64().unwrap() > 100);
        assert_eq!(state_val["tracked_currencies"], json!(["btc"]));
        assert_eq!(state_val["ledger_cursors"]["btc"]["next_page"], 2);
    }

    #[tokio::test(start_paused = true)]
    async fn ledger_pagination_persists_cursor_at_page_cap_and_resumes_without_repeating_completed_coins()
     {
        let total_btc_pages = MAX_PAGES + 2;
        let mut replies1 = vec![
            ok_json(json!({
                "data": {
                    "balances": {
                        "btc": { "total_amount": "0.5" },
                        "eth": { "total_amount": "1.0" }
                    }
                },
                "errors": [],
                "credits": 100
            })),
            ok_json(json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 100 })),
            ok_json(json!({ "rates": { "rate_weighted": "3000" }, "errors": [], "credits": 100 })),
        ];
        for p in 1..=MAX_PAGES {
            replies1.push(ok_json(json!({
                "account_ledger": [{
                    "date": "2020-02-01T10:00:00+01:00",
                    "type": "inpayment",
                    "reference": format!("BTC-P{p}"),
                    "cashflow": "0.01",
                    "balance": "0.5"
                }],
                "page": { "current": p, "last": total_btc_pages },
                "errors": [],
                "credits": 100
            })));
        }
        replies1.push(ok_json(json!({
            "account_ledger": [{
                "date": "2020-02-01T10:00:00+01:00",
                "type": "inpayment",
                "reference": "ETH-P1",
                "cashflow": "1.0",
                "balance": "1.0"
            }],
            "page": { "current": 1, "last": 1 },
            "errors": [],
            "credits": 100
        })));

        let (mut c1, _) = mock_connector(replies1, no_spot());
        let mut ctx1 = ctx("k", "s");
        ctx1.since = "2020-01-01".into();
        c1.begin(&ctx1).await.unwrap();
        let res1 = c1.fetch(&ctx1).await.unwrap();
        assert!(res1.history_incomplete);
        assert_eq!(res1.security_transactions.len(), MAX_PAGES + 1);

        // Sync 2: later incremental `since` must still resume btc at page MAX_PAGES + 1
        // with the original 2020-01-01 window and skip already-completed eth.
        let mut replies2 = vec![
            ok_json(json!({
                "data": {
                    "balances": {
                        "btc": { "total_amount": "0.5" },
                        "eth": { "total_amount": "1.0" }
                    }
                },
                "errors": [],
                "credits": 100
            })),
            ok_json(json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 100 })),
            ok_json(json!({ "rates": { "rate_weighted": "3000" }, "errors": [], "credits": 100 })),
        ];
        for p in (MAX_PAGES + 1)..=total_btc_pages {
            replies2.push(ok_json(json!({
                "account_ledger": [{
                    "date": "2020-02-01T10:00:00+01:00",
                    "type": "inpayment",
                    "reference": format!("BTC-P{p}"),
                    "cashflow": "0.01",
                    "balance": "0.5"
                }],
                "page": { "current": p, "last": total_btc_pages },
                "errors": [],
                "credits": 100
            })));
        }

        let (mut c2, recorded2) = mock_connector(replies2, no_spot());
        let mut ctx2 = ctx("k", "s");
        ctx2.since = "2026-06-01".into();
        ctx2.state = res1.state.unwrap();
        c2.begin(&ctx2).await.unwrap();
        let res2 = c2.fetch(&ctx2).await.unwrap();

        assert!(!res2.history_incomplete);
        assert_eq!(res2.security_transactions.len(), 2);
        let reqs2 = recorded2.lock().unwrap().clone();
        assert!(
            reqs2.iter().all(|r| !r.uri.contains("/eth/account/ledger")),
            "completed coin must not be re-fetched while resuming another coin"
        );
        let btc_ledger: Vec<&str> = reqs2
            .iter()
            .filter(|r| r.uri.contains("/btc/account/ledger"))
            .map(|r| r.uri.as_str())
            .collect();
        assert_eq!(btc_ledger.len(), 2);
        assert!(btc_ledger[0].contains(&format!("page={}", MAX_PAGES + 1)));
        assert!(btc_ledger[0].contains("datetime_start=2020-01-01"));
        assert!(btc_ledger[1].contains(&format!("page={total_btc_pages}")));

        let state2: Value = res2.state.unwrap().decode().unwrap();
        assert!(state2.get("ledger_cursors").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn ledger_transient_error_keeps_earlier_pages_and_resumes_at_failed_page() {
        let (mut c1, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 20
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 20 }),
                ),
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2025-02-01T10:00:00+01:00",
                        "type": "inpayment",
                        "reference": "P1",
                        "cashflow": "0.25",
                        "balance": "0.25"
                    }],
                    "page": { "current": 1, "last": 2 },
                    "errors": [],
                    "credits": 20
                })),
                (
                    503,
                    None,
                    json!({ "errors": [{ "message": "Unavailable", "code": 13 }], "credits": 20 }),
                ),
            ],
            no_spot(),
        );
        let mut ctx1 = ctx("k", "s");
        ctx1.since = "2025-01-01".into();
        c1.begin(&ctx1).await.unwrap();
        let res1 = c1.fetch(&ctx1).await.unwrap();
        assert!(res1.history_incomplete);
        assert_eq!(res1.security_transactions.len(), 1);
        assert_eq!(
            res1.security_transactions[0].external_id,
            "bitcoinde:btc:inpayment:P1"
        );
        assert_eq!(res1.warnings.len(), 1);

        let (mut c2, recorded2) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 20
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 20 }),
                ),
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2025-02-02T10:00:00+01:00",
                        "type": "inpayment",
                        "reference": "P2",
                        "cashflow": "0.25",
                        "balance": "0.5"
                    }],
                    "page": { "current": 2, "last": 2 },
                    "errors": [],
                    "credits": 20
                })),
            ],
            no_spot(),
        );
        let mut ctx2 = ctx("k", "s");
        ctx2.since = "2026-06-01".into();
        ctx2.state = res1.state.unwrap();
        c2.begin(&ctx2).await.unwrap();
        let res2 = c2.fetch(&ctx2).await.unwrap();
        assert!(!res2.history_incomplete);
        assert_eq!(res2.security_transactions.len(), 1);
        assert_eq!(
            res2.security_transactions[0].external_id,
            "bitcoinde:btc:inpayment:P2"
        );
        let ledger_uri = &recorded2.lock().unwrap()[2].uri;
        assert!(ledger_uri.contains("page=2"));
        assert!(ledger_uri.contains("datetime_start=2025-01-01"));
    }

    #[tokio::test(start_paused = true)]
    async fn wider_since_supersedes_saved_cursor() {
        let (mut c, recorded) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 20
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 20 }),
                ),
                ok_json(json!({
                    "account_ledger": [],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 20
                })),
            ],
            no_spot(),
        );
        let mut context = ctx("k", "s");
        context.since = "2024-01-01".into();
        context.state = SecretJson::encode(&json!({
            "last_nonce": 10,
            "tracked_currencies": ["btc"],
            "ledger_cursors": {
                "btc": { "datetime_start": "2026-01-01T00:00:00+00:00", "next_page": 5 }
            }
        }))
        .unwrap();
        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();
        assert!(!res.history_incomplete);
        let ledger_uri = &recorded.lock().unwrap()[2].uri;
        assert!(ledger_uri.contains("page=1"));
        assert!(ledger_uri.contains("datetime_start=2024-01-01"));
    }

    #[tokio::test(start_paused = true)]
    async fn partial_sync_incomplete_ledger_warning_does_not_claim_no_data_imported() {
        let (mut c, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 20
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 20 }),
                ),
                ok_json(json!({
                    "account_ledger": [{ "type": "buy", "cashflow": "0.5" }],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 20
                })),
            ],
            no_spot(),
        );
        let context = ctx("k", "s");
        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();
        assert_eq!(res.holdings.len(), 1);
        assert_eq!(res.warnings.len(), 1);
        assert!(
            !res.warnings[0].contains("keine Daten"),
            "partial-sync warning must not claim no data was imported: {}",
            res.warnings[0]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn state_after_failed_fetch_keeps_nonce_without_marking_unsaved_coins_done() {
        let context = ctx("k", "s");
        let cancel_flag = context.cancelled.clone();
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let recorded_bg = recorded.clone();
        let replies = Arc::new(Mutex::new(VecDeque::from(vec![
            ok_json(json!({
                "data": {
                    "balances": {
                        "btc": { "total_amount": "0.5" },
                        "eth": { "total_amount": "1.0" }
                    }
                },
                "errors": [],
                "credits": 50
            })),
            ok_json(json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 50 })),
            ok_json(json!({ "rates": { "rate_weighted": "3000" }, "errors": [], "credits": 50 })),
            ok_json(json!({
                "account_ledger": [{
                    "date": "2026-02-01T10:00:00+01:00",
                    "type": "inpayment",
                    "reference": "B1",
                    "cashflow": "0.5",
                    "balance": "0.5"
                }],
                "page": { "current": 1, "last": 1 },
                "errors": [],
                "credits": 50
            })),
        ])));
        let transport: MockTransport = Box::new(move |req| {
            let is_btc_ledger = req.uri.contains("/btc/account/ledger");
            recorded_bg.lock().unwrap().push(req);
            if is_btc_ledger {
                // Cancel right after btc ledger finishes, before eth ledger starts.
                cancel_flag.set();
            }
            Ok(replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| (500, None, json!({"errors": [{"code": 12}]}))))
        });
        let mut c = BitcoinDeConnector::with_mock(transport, no_spot());
        c.begin(&context).await.unwrap();
        let err = c.fetch(&context).await.unwrap_err();
        assert!(matches!(err, CoreError::SessionClosed));

        let kept = c
            .state_after_failed_fetch()
            .expect("failed fetch must preserve advanced nonce");
        let state_val: Value = kept.decode().unwrap();
        let last_sent = recorded.lock().unwrap().last().unwrap().nonce;
        assert_eq!(state_val["last_nonce"].as_u64(), Some(last_sent));
        assert!(
            state_val.get("ledger_cursors").is_none(),
            "unsaved btc ledger must not be marked complete in cursors"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_stops_before_sending_or_retrying() {
        let (mut c, recorded) = mock_connector(
            vec![ok_json(json!({
                "data": { "balances": {} },
                "errors": [],
                "credits": 10
            }))],
            no_spot(),
        );

        let context = ctx("k", "s");
        context.cancelled.set();
        assert!(matches!(
            c.begin(&context).await,
            Err(CoreError::SessionClosed)
        ));
        assert!(recorded.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn ip_restriction_and_missing_account_permission_are_auth_errors() {
        let (mut c, _) = mock_connector(
            vec![(
                403,
                None,
                json!({ "errors": [{ "message": "Ip access restricted", "code": 94 }], "credits": 10 }),
            )],
            no_spot(),
        );
        let err = c.begin(&ctx("k", "s")).await.unwrap_err();
        assert!(matches!(err, CoreError::Authentication { .. }));
        assert!(err.to_string().contains("IP"));

        let (mut c, _) = mock_connector(
            vec![(
                403,
                None,
                json!({ "errors": [{ "message": "No action permission for api key", "code": 14 }], "credits": 10 }),
            )],
            no_spot(),
        );
        let err = c.begin(&ctx("k", "s")).await.unwrap_err();
        assert!(matches!(err, CoreError::Authentication { .. }));
        assert!(err.to_string().contains("showAccountInfo"));
    }

    #[tokio::test(start_paused = true)]
    async fn first_sync_queries_ledger_for_zero_balance_currencies_without_valuing_them() {
        let (mut c, recorded) = mock_connector(
            vec![
                ok_json(json!({
                    "data": {
                        "balances": {
                            "btc": { "total_amount": "0.5" },
                            "eth": { "total_amount": "0" }
                        }
                    },
                    "errors": [],
                    "credits": 30
                })),
                // Only btc is valued; eth (0 balance) must NOT call /rates
                ok_json(json!({
                    "rates": { "rate_weighted": "60000.00" },
                    "errors": [],
                    "credits": 27
                })),
                ok_json(json!({
                    "account_ledger": [],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 24
                })),
                // eth ledger IS queried even though balance is 0 on first sync
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2026-02-05T10:00:00+01:00",
                        "type": "sell",
                        "reference": "ETH-SOLD",
                        "cashflow": "-1.0",
                        "balance": "0"
                    }],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 21
                })),
            ],
            no_spot(),
        );

        let context = ctx("k", "s");
        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();

        assert_eq!(res.holdings.len(), 1);
        assert_eq!(res.holdings[0].holding.wkn, "BTC");
        assert_eq!(res.security_transactions.len(), 1);
        assert_eq!(
            res.security_transactions[0].external_id,
            "bitcoinde:eth:sell:ETH-SOLD"
        );
        let reqs = recorded.lock().unwrap().clone();
        assert!(reqs.iter().all(|r| !r.uri.contains("/etheur/rates")));
        assert!(reqs.iter().any(|r| r.uri.contains("/eth/account/ledger")));
        let saved: Value = res.state.unwrap().decode().unwrap();
        assert_eq!(saved["tracked_currencies"], json!(["btc", "eth"]));
    }

    #[tokio::test(start_paused = true)]
    async fn date_too_low_retries_with_explicit_90d_bound_and_warns_instead_of_default_window() {
        // Subcase A: 2015-01-01 rejected with Code 25 -> retries with explicit 90-day
        // `datetime_start` (never omitting `datetime_start`), emits warning, imports rows.
        let (mut c, recorded) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 30
                })),
                ok_json(json!({
                    "rates": { "rate_weighted": "60000" },
                    "errors": [],
                    "credits": 27
                })),
                (
                    400,
                    None,
                    json!({ "errors": [{ "message": "Date too low", "code": 25 }], "credits": 24 }),
                ),
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2026-11-01T10:00:00+01:00",
                        "type": "buy",
                        "reference": "FALLBACK90",
                        "cashflow": "0.5",
                        "balance": "0.5"
                    }],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 21
                })),
            ],
            no_spot(),
        );
        let mut context = ctx("k", "s");
        context.since = "2015-01-01".into();
        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();

        assert_eq!(res.security_transactions.len(), 1);
        assert_eq!(
            res.security_transactions[0].external_id,
            "bitcoinde:btc:buy:FALLBACK90"
        );
        assert!(!res.history_incomplete);
        assert_eq!(res.warnings.len(), 1);
        let ledger_reqs: Vec<String> = recorded
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.uri.contains("/btc/account/ledger"))
            .map(|r| r.uri.clone())
            .collect();
        assert_eq!(ledger_reqs.len(), 2);
        assert!(ledger_reqs[0].contains("datetime_start=2015-01-01"));
        assert!(
            ledger_reqs[1].contains("datetime_start="),
            "retry must pass an explicit lower bound, not omit datetime_start: {}",
            ledger_reqs[1]
        );
        assert!(!ledger_reqs[1].contains("datetime_start=2015-01-01"));

        // Subcase B: even the explicit 90-day fallback is rejected -> never omit
        // datetime_start; report warning and preserve history_incomplete.
        let (mut c2, recorded2) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 30
                })),
                ok_json(json!({
                    "rates": { "rate_weighted": "60000" },
                    "errors": [],
                    "credits": 27
                })),
                (
                    400,
                    None,
                    json!({ "errors": [{ "message": "Date too low", "code": 25 }], "credits": 24 }),
                ),
                (
                    400,
                    None,
                    json!({ "errors": [{ "message": "Date too low", "code": 25 }], "credits": 21 }),
                ),
            ],
            no_spot(),
        );
        c2.begin(&context).await.unwrap();
        let res2 = c2.fetch(&context).await.unwrap();
        assert!(res2.history_incomplete);
        assert_eq!(res2.warnings.len(), 1);
        let ledger_reqs2: Vec<String> = recorded2
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.uri.contains("/btc/account/ledger"))
            .map(|r| r.uri.clone())
            .collect();
        assert_eq!(ledger_reqs2.len(), 2);
        assert!(ledger_reqs2.iter().all(|u| u.contains("datetime_start=")));
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_above_cap_fails_without_early_retry() {
        let (mut c, recorded) = mock_connector(
            vec![
                (
                    429,
                    Some("120".into()),
                    json!({ "errors": [{ "message": "Insufficient credits", "code": 6 }], "credits": -5 }),
                ),
                ok_json(json!({
                    "data": { "balances": {} },
                    "errors": [],
                    "credits": 10
                })),
            ],
            no_spot(),
        );

        let err = c.begin(&ctx("k", "s")).await.unwrap_err();
        assert!(matches!(err, CoreError::Network { .. }));
        assert_eq!(
            recorded.lock().unwrap().len(),
            1,
            "must not send an early retry before Retry-After expires"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn date_too_low_fallback_that_hits_page_cap_resumes_under_same_requested_since() {
        let total_pages = MAX_PAGES + 1;
        let mut replies1 = vec![
            ok_json(json!({
                "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                "errors": [],
                "credits": 100
            })),
            ok_json(json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 100 })),
            // Initial 2015-01-01 rejected with Code 25 -> falls back to explicit 90-day window
            (
                400,
                None,
                json!({ "errors": [{ "message": "Date too low", "code": 25 }], "credits": 100 }),
            ),
        ];
        for p in 1..=MAX_PAGES {
            replies1.push(ok_json(json!({
                "account_ledger": [{
                    "date": "2026-11-01T10:00:00+01:00",
                    "type": "inpayment",
                    "reference": format!("FB-P{p}"),
                    "cashflow": "0.01",
                    "balance": "0.5"
                }],
                "page": { "current": p, "last": total_pages },
                "errors": [],
                "credits": 100
            })));
        }

        let (mut c1, recorded1) = mock_connector(replies1, no_spot());
        let mut ctx1 = ctx("k", "s");
        ctx1.since = "2015-01-01".into();
        c1.begin(&ctx1).await.unwrap();
        let res1 = c1.fetch(&ctx1).await.unwrap();
        assert!(res1.history_incomplete);
        assert_eq!(res1.security_transactions.len(), MAX_PAGES);
        assert_eq!(res1.warnings.len(), 1);
        let fallback_uri = recorded1
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.uri.contains("/btc/account/ledger") && !r.uri.contains("2015-01-01"))
            .unwrap()
            .uri
            .clone();

        // Sync 2 runs with the SAME pending full-history `since = 2015-01-01`:
        // it must resume directly at page MAX_PAGES + 1 with the accepted fallback bound,
        // without restarting at page 1 or re-sending 2015-01-01.
        let (mut c2, recorded2) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 100
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 100 }),
                ),
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2026-11-02T10:00:00+01:00",
                        "type": "inpayment",
                        "reference": format!("FB-P{total_pages}"),
                        "cashflow": "0.01",
                        "balance": "0.5"
                    }],
                    "page": { "current": total_pages, "last": total_pages },
                    "errors": [],
                    "credits": 100
                })),
            ],
            no_spot(),
        );
        let mut ctx2 = ctx("k", "s");
        ctx2.since = "2015-01-01".into();
        ctx2.state = res1.state.unwrap();
        c2.begin(&ctx2).await.unwrap();
        let res2 = c2.fetch(&ctx2).await.unwrap();

        assert!(!res2.history_incomplete);
        assert_eq!(res2.security_transactions.len(), 1);
        let ledger_reqs2: Vec<String> = recorded2
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.uri.contains("/btc/account/ledger"))
            .map(|r| r.uri.clone())
            .collect();
        assert_eq!(ledger_reqs2.len(), 1);
        assert!(ledger_reqs2[0].contains(&format!("page={total_pages}")));
        assert!(!ledger_reqs2[0].contains("2015-01-01"));
        // Same fallback datetime_start as Sync 1's accepted fallback request.
        let fallback_start_param = fallback_uri
            .split('&')
            .find(|p| p.starts_with("datetime_start="))
            .unwrap();
        assert!(ledger_reqs2[0].contains(fallback_start_param));
        let state2: Value = res2.state.unwrap().decode().unwrap();
        assert!(state2.get("ledger_cursors").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn date_too_low_fallback_failure_warns_immediately_and_on_resumed_completion() {
        // Sync 1: 2015-01-01 gets Code 25 -> narrows to 90 days -> 90-day request fails with 503.
        let (mut c1, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 30
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 27 }),
                ),
                (
                    400,
                    None,
                    json!({ "errors": [{ "message": "Date too low", "code": 25 }], "credits": 24 }),
                ),
                (
                    503,
                    None,
                    json!({ "errors": [{ "message": "Unavailable", "code": 13 }], "credits": 21 }),
                ),
            ],
            no_spot(),
        );
        let mut ctx1 = ctx("k", "s");
        ctx1.since = "2015-01-01".into();
        c1.begin(&ctx1).await.unwrap();
        let res1 = c1.fetch(&ctx1).await.unwrap();
        assert!(res1.history_incomplete);
        assert!(
            res1.warnings.iter().any(|w| w.contains("abgelehnt")),
            "failed fallback must still emit the date-refusal warning: {:?}",
            res1.warnings
        );

        // Sync 2: resumes the narrowed cursor and succeeds -> warns that older history was omitted.
        let (mut c2, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 30
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 27 }),
                ),
                ok_json(json!({
                    "account_ledger": [],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 24
                })),
            ],
            no_spot(),
        );
        let mut ctx2 = ctx("k", "s");
        ctx2.since = "2015-01-01".into();
        ctx2.state = res1.state.unwrap();
        c2.begin(&ctx2).await.unwrap();
        let res2 = c2.fetch(&ctx2).await.unwrap();
        assert!(!res2.history_incomplete);
        assert!(
            res2.warnings.iter().any(|w| w.contains("abgelehnt")),
            "resumed completion of a narrowed fallback must warn that older history was omitted: {:?}",
            res2.warnings
        );
    }

    #[tokio::test(start_paused = true)]
    async fn skipped_depot_does_not_fetch_or_advance_ledger_cursors() {
        let (mut c, recorded) = mock_connector(
            vec![ok_json(json!({
                "data": {
                    "balances": {
                        "btc": { "total_amount": "0.5" },
                        "eur": { "total_amount": "100.00" }
                    }
                },
                "errors": [],
                "credits": 20
            }))],
            no_spot(),
        );
        let mut context = ctx("k", "s");
        context.skipped_accounts.insert(DEPOT_REF.into());
        context.state = SecretJson::encode(&json!({
            "last_nonce": 100,
            "tracked_currencies": ["btc"],
            "ledger_cursors": {
                "btc": { "datetime_start": "2024-01-01T00:00:00+00:00", "next_page": 51 }
            }
        }))
        .unwrap();

        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();

        assert_eq!(recorded.lock().unwrap().len(), 1);
        assert_eq!(res.accounts.len(), 1);
        assert_eq!(res.accounts[0].external_ref, FIAT_EUR_REF);
        assert!(res.holdings.is_empty());
        assert!(res.security_transactions.is_empty());
        let saved: Value = res.state.unwrap().decode().unwrap();
        assert_eq!(saved["ledger_cursors"]["btc"]["next_page"], 51);
    }

    #[tokio::test(start_paused = true)]
    async fn rate_network_failure_retains_original_since_in_ledger_cursors_for_recovery() {
        let (mut c1, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "1.0" } } },
                    "errors": [],
                    "credits": 20
                })),
                (
                    503,
                    None,
                    json!({ "errors": [{ "message": "Unavailable", "code": 13 }], "credits": 20 }),
                ),
            ],
            no_spot(),
        );
        let mut ctx1 = ctx("k", "s");
        ctx1.since = "2024-01-01".into();
        c1.begin(&ctx1).await.unwrap();
        let res1 = c1.fetch(&ctx1).await.unwrap();
        assert!(res1.history_incomplete);
        let state1: Value = res1.state.clone().unwrap().decode().unwrap();
        assert_eq!(
            state1["ledger_cursors"]["btc"]["datetime_start"],
            "2024-01-01T00:00:00+00:00"
        );
        assert_eq!(state1["ledger_cursors"]["btc"]["next_page"], 1);

        // Recovery sync much later with a narrower 90-day `since` still uses 2024-01-01.
        let (mut c2, recorded2) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "1.0" } } },
                    "errors": [],
                    "credits": 20
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 20 }),
                ),
                ok_json(json!({
                    "account_ledger": [],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 20
                })),
            ],
            no_spot(),
        );
        let mut ctx2 = ctx("k", "s");
        ctx2.since = "2026-09-01".into();
        ctx2.state = res1.state.unwrap();
        c2.begin(&ctx2).await.unwrap();
        let res2 = c2.fetch(&ctx2).await.unwrap();
        assert!(!res2.history_incomplete);
        let ledger_uri = &recorded2.lock().unwrap()[2].uri;
        assert!(ledger_uri.contains("datetime_start=2024-01-01"));
    }

    #[tokio::test(start_paused = true)]
    async fn no_permission_preserves_cursors_and_pending_full_history_without_incomplete_banner() {
        let path = crate::test_support::thread_temp_path("bitcoinde-noperm-history.db");
        let vault = Vault::open(path.to_string_lossy().into(), vec![4u8; 32]).unwrap();
        let cid = vault
            .add_bank_connection(ConnectorKind::BitcoinDe, "Bitcoin.de".into(), "k".into())
            .unwrap();
        vault
            .request_full_history(cid, super::super::HistoryRange::Maximum)
            .unwrap();
        let seed = json!({
            "last_nonce": 100,
            "tracked_currencies": ["btc"],
            "ledger_cursors": {
                "btc": { "datetime_start": "2020-01-01T00:00:00+00:00", "next_page": 51 }
            }
        });
        let (c, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                    "errors": [],
                    "credits": 20
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 20 }),
                ),
                (
                    403,
                    None,
                    json!({ "errors": [{ "message": "No action permission", "code": 14 }], "credits": 20 }),
                ),
            ],
            no_spot(),
        );
        let mut context = ctx("k", "s");
        context.connection_id = cid;
        context.state = SecretJson::encode(&seed).unwrap();
        let session = super::super::SyncSession::new(
            vault.clone(),
            ConnectorKind::BitcoinDe,
            Box::new(c),
            context,
            Some("max".into()),
        );
        let step = session.start().await.unwrap();
        let super::super::SyncStep::Finished { summary } = step else {
            panic!("expected Finished, got {step:?}");
        };
        assert_eq!(summary.holdings, 1);
        assert!(
            !summary.history_incomplete,
            "missing showAccountLedger permission must not show a permanent incomplete banner"
        );
        assert_eq!(
            vault.pending_full_history(cid).unwrap(),
            Some(super::super::HistoryRange::Maximum),
            "pending full-history request must be retained until permission is restored"
        );
        let raw_state: String = vault
            .db()
            .unwrap()
            .query_row(
                "SELECT state_json FROM bank_connections WHERE id = ?1",
                [cid],
                |r| r.get(0),
            )
            .unwrap();
        let saved: Value = serde_json::from_str(&raw_state).unwrap();
        assert_eq!(saved["ledger_cursors"]["btc"]["next_page"], 51);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_sync_session_persists_only_consumed_nonce() {
        let path = crate::test_support::thread_temp_path("bitcoinde-cancel-nonce.db");
        let vault = Vault::open(path.to_string_lossy().into(), vec![8u8; 32]).unwrap();
        let cid = vault
            .add_bank_connection(ConnectorKind::BitcoinDe, "Bitcoin.de".into(), "k".into())
            .unwrap();
        let seed_state = json!({
            "last_nonce": 500_000_000_000_000u64,
            "tracked_currencies": ["btc"],
            "ledger_cursors": {
                "btc": { "datetime_start": "2024-01-01T00:00:00+00:00", "next_page": 2 }
            }
        });
        vault
            .db()
            .unwrap()
            .execute(
                "UPDATE bank_connections SET state_json = ?1 WHERE id = ?2",
                rusqlite::params![seed_state.to_string(), cid],
            )
            .unwrap();

        let (notify_tx, notify_rx) = tokio::sync::oneshot::channel::<()>();
        let notify_tx = Arc::new(Mutex::new(Some(notify_tx)));
        let replies = Arc::new(Mutex::new(VecDeque::from(vec![
            ok_json(json!({
                "data": { "balances": { "btc": { "total_amount": "0.5" } } },
                "errors": [],
                "credits": 1
            })),
            // Low credits (1 < COST_RATES=3) forces a credit-pacing sleep during fetch,
            // giving `session.cancel()` a deterministic point to cancel mid-fetch.
            ok_json(json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 10 })),
        ])));
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let recorded_bg = recorded.clone();
        let transport: MockTransport = Box::new(move |req| {
            recorded_bg.lock().unwrap().push(req);
            if let Some(tx) = notify_tx.lock().unwrap().take() {
                let _ = tx.send(());
            }
            Ok(replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| (500, None, json!({"errors": [{"code": 12}]}))))
        });
        let c = BitcoinDeConnector::with_mock(transport, no_spot());
        let mut context = ctx("k", "s");
        context.connection_id = cid;
        context.state = SecretJson::encode(&seed_state).unwrap();
        let session = Arc::new(super::super::SyncSession::new(
            vault.clone(),
            ConnectorKind::BitcoinDe,
            Box::new(c),
            context,
            None,
        ));
        let session_run = session.clone();
        let start_handle = tokio::spawn(async move { session_run.start().await });
        notify_rx.await.unwrap();
        // Let fetch enter the credit-pacing sleep, then cancel the session.
        tokio::task::yield_now().await;
        session.cancel().await;
        let _ = start_handle.await;

        let raw_state: String = vault
            .db()
            .unwrap()
            .query_row(
                "SELECT state_json FROM bank_connections WHERE id = ?1",
                [cid],
                |r| r.get(0),
            )
            .unwrap();
        let saved: Value = serde_json::from_str(&raw_state).unwrap();
        let last_sent = recorded.lock().unwrap().last().unwrap().nonce;
        assert!(last_sent > 500_000_000_000_000);
        assert_eq!(
            saved["last_nonce"].as_u64(),
            Some(last_sent),
            "cancelled SyncSession must persist consumed nonce"
        );
        assert_eq!(
            saved["ledger_cursors"]["btc"]["next_page"], 2,
            "cancelled SyncSession must not advance discarded ledger progress"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test(start_paused = true)]
    async fn state_after_failed_fetch_preserves_newly_discovered_currencies_without_advancing_cursors()
     {
        let (mut c, _) = mock_connector(
            vec![
                ok_json(json!({
                    "data": {
                        "balances": {
                            "btc": { "total_amount": "0.5" },
                            "eth": { "total_amount": "2.0" }
                        }
                    },
                    "errors": [],
                    "credits": 20
                })),
                // Auth error on rates aborts `fetch()` after `/account` already discovered `eth`.
                (
                    403,
                    None,
                    json!({ "errors": [{ "message": "Invalid key", "code": 1 }], "credits": 20 }),
                ),
            ],
            no_spot(),
        );
        let mut context = ctx("k", "s");
        context.state = SecretJson::encode(&json!({
            "last_nonce": 100,
            "tracked_currencies": ["btc"],
            "ledger_cursors": {
                "btc": { "datetime_start": "2024-01-01T00:00:00+00:00", "next_page": 2 }
            }
        }))
        .unwrap();

        c.begin(&context).await.unwrap();
        let err = c.fetch(&context).await.unwrap_err();
        assert!(matches!(err, CoreError::Authentication { .. }));

        let kept: Value = c
            .state_after_failed_fetch()
            .expect("must return kept state")
            .decode()
            .unwrap();
        let tracked: Vec<&str> = kept["tracked_currencies"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert_eq!(tracked, vec!["btc", "eth"]);
        assert_eq!(kept["ledger_cursors"]["btc"]["next_page"], 2);
        assert!(kept["last_nonce"].as_u64().unwrap() > 100);
    }

    #[tokio::test(start_paused = true)]
    async fn completed_currency_catches_up_on_later_day_while_sibling_resumes() {
        // BTC completed its full-history scan on an earlier day (`2026-01-01`),
        // while ETH paused at page 2. On a later day (`today`), BTC must catch up
        // from `2025-12-31T00:00:00+00:00` (importing the Jan 3 BTC sale) instead
        // of being skipped before cursors clear.
        let (mut c, recorded) = mock_connector(
            vec![
                ok_json(json!({
                    "data": {
                        "balances": {
                            "btc": { "total_amount": "0.5" },
                            "eth": { "total_amount": "1.0" }
                        }
                    },
                    "errors": [],
                    "credits": 50
                })),
                ok_json(
                    json!({ "rates": { "rate_weighted": "60000" }, "errors": [], "credits": 47 }),
                ),
                ok_json(
                    json!({ "rates": { "rate_weighted": "3000" }, "errors": [], "credits": 44 }),
                ),
                // BTC catch-up (page 1 from 2025-12-31) returns the Jan 3 sale.
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2026-01-03T12:00:00+01:00",
                        "type": "sell",
                        "reference": "BTC-JAN3-SALE",
                        "cashflow": "-0.1",
                        "balance": "0.5",
                        "trade": {
                            "trade_id": "BTC-JAN3-SALE",
                            "trading_pair": "btceur",
                            "price": "60000.00",
                            "volume": "6000.00",
                            "fee_currency": "eur",
                            "fee": "10.00"
                        }
                    }],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 41
                })),
                // ETH resumes page 2 and completes.
                ok_json(json!({
                    "account_ledger": [{
                        "date": "2026-01-20T10:00:00+01:00",
                        "type": "inpayment",
                        "reference": "ETH-P2",
                        "cashflow": "0.5",
                        "balance": "1.0"
                    }],
                    "page": { "current": 2, "last": 2 },
                    "errors": [],
                    "credits": 38
                })),
            ],
            no_spot(),
        );
        let mut context = ctx("k", "s");
        context.since = "2024-01-01".into();
        context.state = SecretJson::encode(&json!({
            "last_nonce": 100,
            "tracked_currencies": ["btc", "eth"],
            "ledger_cursors": {
                "btc": {
                    "datetime_start": "2024-01-01T00:00:00+00:00",
                    "completed_on": "2026-01-01"
                },
                "eth": {
                    "datetime_start": "2024-01-01T00:00:00+00:00",
                    "next_page": 2
                }
            }
        }))
        .unwrap();

        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();

        assert!(!res.history_incomplete);
        let refs: Vec<&str> = res
            .security_transactions
            .iter()
            .map(|t| t.transaction.external_id.as_str())
            .collect();
        assert!(
            refs.iter().any(|id| id.contains("BTC-JAN3-SALE")),
            "BTC catch-up must import post-scan booking before cursors clear: {refs:?}"
        );
        assert!(refs.iter().any(|id| id.contains("ETH-P2")));
        let btc_uri = recorded
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.uri.contains("/btc/account/ledger"))
            .expect("expected BTC catch-up request")
            .uri
            .clone();
        assert!(
            btc_uri.contains("datetime_start=2025-12-31"),
            "BTC catch-up should start one day before completed_on, got {btc_uri}"
        );
        assert!(
            res.warnings.is_empty(),
            "unexpected warnings: {:?}",
            res.warnings
        );
        let saved: Value = res.state.unwrap().decode().unwrap();
        assert!(saved.get("ledger_cursors").is_none());

        // Legacy DateTooLow fallback cursor without `refused_fallback` field
        // still preserves refusal status, while an explicit catch-up cursor does not.
        let legacy: LedgerCursor = serde_json::from_value(json!({
            "datetime_start": "2026-09-29T00:00:00+00:00",
            "requested_start": "2015-01-01T00:00:00+00:00",
            "next_page": 51
        }))
        .unwrap();
        assert!(legacy.is_refused_fallback());
        let catchup: LedgerCursor = serde_json::from_value(json!({
            "datetime_start": "2025-12-31T00:00:00+00:00",
            "requested_start": "2024-01-01T00:00:00+00:00",
            "refused_fallback": false,
            "next_page": 51
        }))
        .unwrap();
        assert!(!catchup.is_refused_fallback());
    }

    #[tokio::test(start_paused = true)]
    async fn failed_sync_merges_with_current_state_and_does_not_restore_cancelled_cursor() {
        let path = crate::test_support::thread_temp_path("bitcoinde-merge-cancel-cursor.db");
        let vault = Vault::open(path.to_string_lossy().into(), vec![9u8; 32]).unwrap();
        let cid = vault
            .add_bank_connection(ConnectorKind::BitcoinDe, "Bitcoin.de".into(), "k".into())
            .unwrap();
        vault
            .request_full_history(cid, super::super::HistoryRange::Maximum)
            .unwrap();
        let seed_state = json!({
            "last_nonce": 500_000_000_000_000u64,
            "tracked_currencies": ["btc"],
            "ledger_cursors": {
                "btc": { "datetime_start": "2020-01-01T00:00:00+00:00", "next_page": 51 }
            }
        });
        vault
            .db()
            .unwrap()
            .execute(
                "UPDATE bank_connections SET state_json = ?1 WHERE id = ?2",
                rusqlite::params![seed_state.to_string(), cid],
            )
            .unwrap();

        let vault_bg = vault.clone();
        let call_n = Arc::new(Mutex::new(0usize));
        let transport: MockTransport = Box::new(move |_req| {
            let mut n = call_n.lock().unwrap();
            *n += 1;
            if *n == 1 {
                Ok(ok_json(json!({
                    "data": {
                        "balances": {
                            "btc": { "total_amount": "0.5" },
                            "eth": { "total_amount": "1.0" }
                        }
                    },
                    "errors": [],
                    "credits": 20
                })))
            } else {
                // While sync is in flight, user cancels full history (clears stored cursor)
                // and another session commits a higher nonce.
                vault_bg.cancel_full_history(cid).unwrap();
                vault_bg
                    .db()
                    .unwrap()
                    .execute(
                        "UPDATE bank_connections SET state_json = ?1 WHERE id = ?2",
                        rusqlite::params![
                            json!({
                                "last_nonce": 900_000_000_000_000u64,
                                "tracked_currencies": ["btc", "sol"]
                            })
                            .to_string(),
                            cid
                        ],
                    )
                    .unwrap();
                Ok((
                    403,
                    None,
                    json!({ "errors": [{ "message": "Invalid key", "code": 1 }], "credits": 20 }),
                ))
            }
        });
        let c = BitcoinDeConnector::with_mock(transport, no_spot());
        let mut context = ctx("k", "s");
        context.connection_id = cid;
        context.state = SecretJson::encode(&seed_state).unwrap();
        let session = super::super::SyncSession::new(
            vault.clone(),
            ConnectorKind::BitcoinDe,
            Box::new(c),
            context,
            Some("max".into()),
        );
        let err = session.start().await.unwrap_err();
        assert!(matches!(err, CoreError::Authentication { .. }));

        let raw_state: String = vault
            .db()
            .unwrap()
            .query_row(
                "SELECT state_json FROM bank_connections WHERE id = ?1",
                [cid],
                |r| r.get(0),
            )
            .unwrap();
        let saved: Value = serde_json::from_str(&raw_state).unwrap();
        assert!(
            saved.get("ledger_cursors").is_none(),
            "failed sync must not restore a cancelled full-history cursor: {saved}"
        );
        assert_eq!(
            saved["last_nonce"].as_u64(),
            Some(900_000_000_000_000u64),
            "must preserve the higher stored nonce"
        );
        let tracked: Vec<&str> = saved["tracked_currencies"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert_eq!(tracked, vec!["btc", "eth", "sol"]);
        let _ = std::fs::remove_file(path);
    }
}
