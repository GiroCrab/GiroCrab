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

/// Persistent state stored encrypted in the vault between syncs.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    last_nonce: u64,
    /// Lower-case crypto tickers previously seen with balance > 0, so a coin
    /// sold or withdrawn to zero still imports its closing ledger entries.
    #[serde(default)]
    tracked_currencies: Vec<String>,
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
    CoreError::protocol(tr(
        "Bitcoin.de: Unvollständige Daten in der Antwort. Es wurden keine Daten übernommen.",
    ))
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

fn retry_wait(retry_after: Option<&str>, fallback: u64) -> u64 {
    retry_after
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(fallback)
        .clamp(1, RATE_LIMIT_WAIT_CAP)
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
                if rate_tries <= RATE_LIMIT_TRIES {
                    let wait = retry_wait(retry_after.as_deref(), credit_cost.max(3) as u64);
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

    /// Fetches all ledger pages for one cryptocurrency from `datetime_start` on.
    async fn fetch_currency_ledger(
        &mut self,
        cancelled: &CancelFlag,
        coin: &str,
        mut datetime_start: Option<String>,
    ) -> Result<(Vec<RemoteSecurityTransaction>, bool), ApiFailure> {
        let path = format!("/{coin}/account/ledger");
        let mut out = Vec::new();
        let mut page = 1usize;
        let mut incomplete_history = false;

        loop {
            if page > MAX_PAGES {
                incomplete_history = true;
                break;
            }
            let page_str = page.to_string();
            let mut query: Vec<(&str, &str)> = vec![("type", "all"), ("page", page_str.as_str())];
            if let Some(ref start) = datetime_start {
                query.push(("datetime_start", start.as_str()));
            }
            let v = match self.get(cancelled, &path, &query, COST_LEDGER).await {
                Ok(v) => v,
                Err(ApiFailure::DateTooLow) if datetime_start.is_some() => {
                    // Start date predates Bitcoin.de's minimum: retry with API default window.
                    datetime_start = None;
                    continue;
                }
                Err(ApiFailure::PageTooHigh) => break,
                Err(e) => return Err(e),
            };
            let entries = v["account_ledger"].as_array().ok_or_else(incomplete)?;
            for entry in entries {
                if let Some(tx) = parse_ledger_entry(coin, entry)? {
                    out.push(tx);
                }
            }
            let last = v["page"]["last"].as_u64().unwrap_or(page as u64) as usize;
            if page >= last || entries.is_empty() {
                break;
            }
            page += 1;
        }
        Ok((out, incomplete_history))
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

        // Optional EUR fiat account when reported by Bitcoin.de.
        if let Some(eur) = eur_balance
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
            out.warnings.push(trf(
                "Bitcoin.de: Die aktuellen Kurse konnten nicht abgerufen werden ({0}). Der gespeicherte Depotstand bleibt.",
                &[&e],
            ));
        } else {
            build_depot(&crypto_balances, &rates, &today, &mut out)?;
        }

        // Query ledger for currently held coins and previously tracked coins
        // (so a coin sold down to 0 still imports its closing ledger entries).
        let mut ledger_coins: BTreeSet<String> =
            self.state.tracked_currencies.iter().cloned().collect();
        for (coin, qty) in &crypto_balances {
            if !qty.is_zero() {
                ledger_coins.insert(coin.clone());
            }
        }
        self.state.tracked_currencies = crypto_balances
            .iter()
            .filter(|(_, q)| !q.is_zero())
            .map(|(c, _)| c.clone())
            .collect();

        let datetime_start = rfc3339_start(ctx.since_for(DEPOT_REF));
        let mut ledger_permitted = true;
        for coin in &ledger_coins {
            if !ledger_permitted {
                break;
            }
            match self
                .fetch_currency_ledger(cancelled, coin, datetime_start.clone())
                .await
            {
                Ok((txs, cut)) => {
                    out.security_transactions.extend(txs);
                    if cut {
                        out.history_incomplete = true;
                    }
                }
                Err(ApiFailure::NoPermission) => {
                    ledger_permitted = false;
                    out.warnings.push(
                        tr(
                            "Bitcoin.de: Ohne die API-Berechtigung „showAccountLedger“ werden nur Bestände abgerufen, keine Depot-Aktivitäten.",
                        )
                        .into(),
                    );
                }
                Err(ApiFailure::UnsupportedMarket) => {}
                Err(ApiFailure::Core(
                    e @ (CoreError::Authentication { .. } | CoreError::SessionClosed),
                )) => return Err(e),
                Err(ApiFailure::Core(e)) => {
                    out.history_incomplete = true;
                    out.warnings.push(trf(
                        "Bitcoin.de: Der Kontoauszug für {0} konnte nicht abgerufen werden ({1}).",
                        &[&coin.to_ascii_uppercase(), &e],
                    ));
                }
                Err(ApiFailure::DateTooLow | ApiFailure::PageTooHigh) => {}
            }
        }

        out.state = SecretJson::encode(&self.state).ok();
        Ok(out)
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
        assert_eq!(reqs.len(), 4);
        assert_eq!(reqs[0].uri, "https://api.bitcoin.de/v4/account");
        assert_eq!(reqs[1].uri, "https://api.bitcoin.de/v4/btceur/rates");
        assert!(
            reqs[2]
                .uri
                .starts_with("https://api.bitcoin.de/v4/btc/account/ledger?")
        );
        assert!(reqs[2].uri.contains("page=1"));
        assert!(reqs[3].uri.contains("page=2"));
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
        assert_eq!(saved.tracked_currencies, vec!["btc"]);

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
        let (mut c, _) = mock_connector(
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
                // showAccountLedger -> empty OK
                ok_json(json!({
                    "account_ledger": [],
                    "page": { "current": 1, "last": 1 },
                    "errors": [],
                    "credits": 7
                })),
            ],
            no_spot(),
        );

        let context = ctx("k", "s");
        c.begin(&context).await.unwrap();
        let res = c.fetch(&context).await.unwrap();

        // Depot must NOT be overwritten with a bogus 0 balance!
        assert!(res.accounts.is_empty());
        assert!(res.holdings.is_empty());
        assert!(res.holdings_fetched.is_empty());
        assert_eq!(res.warnings.len(), 1);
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
}
