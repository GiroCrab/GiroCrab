//! Read-only Bitvavo REST connector for the EUR cash account and crypto depot.

use std::collections::{BTreeMap, HashMap, HashSet};

use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::header::HeaderValue;
use rust_decimal::{Decimal, RoundingStrategy, prelude::ToPrimitive};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::Sha256;
use zeroize::Zeroizing;

use super::{
    BankConnector, ChallengeResponse, ConnectContext, FetchResult, Phase, RemoteAccount,
    RemoteHolding, RemoteTransaction,
};
use crate::asset_classification::{AssetClass, ClassificationValues, InstrumentKind};
use crate::dates::{self, iso, local_date};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{self, Lang, tr, trf};
use crate::models::{AccountKind, Holding};
use crate::money::{cents_rounded, decimal};

const HOST: &str = "https://api.bitvavo.com";
const TICKER: &str = "/v2/ticker/price";
pub(super) const CASH: &str = "bitvavo-eur";
const DEPOT: &str = "bitvavo-crypto";

pub struct BitvavoConnector {
    host: String,
}

impl Default for BitvavoConnector {
    fn default() -> Self {
        Self { host: HOST.into() }
    }
}

#[async_trait]
impl BankConnector for BitvavoConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        credentials(ctx)?;
        Ok(Phase::Ready)
    }

    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Err(CoreError::SessionClosed)
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let http = super::http_client_no_redirect()?;
        let balances: Vec<Balance> = get(&self.host, &http, "/v2/balance", ctx).await?;
        let mut result = FetchResult::default();
        if ctx.only_account.as_deref() != Some(DEPOT) {
            let eur = balances.iter().find(|row| row.symbol == "EUR");
            let cents = eur.map_or(Ok(0), |row| row.quantity().and_then(to_cents));
            let balance = match cents {
                Ok(cents) => {
                    result.balances_reported.push(CASH.into());
                    cents
                }
                Err(_) => {
                    result.balances_unknown.push(CASH.into());
                    result
                        .warnings
                        .push(tr("Bitvavo: Der EUR-Saldo konnte nicht gelesen werden.").into());
                    0
                }
            };
            result
                .accounts
                .push(account(CASH, "Bitvavo EUR", AccountKind::Checking, balance));
        }
        if ctx.only_account.as_deref() != Some(CASH) && !ctx.skipped_accounts.contains(DEPOT) {
            let staking = get(&self.host, &http, "/v2/stakingBalance", ctx).await;
            let private_rate_limited =
                matches!(&staking, Err(CoreError::Bank { code, .. }) if code == "429");
            let depot = match staking {
                Ok(staked) => {
                    fetch_depot(&self.host, &http, ctx, &balances, staked, &mut result).await
                }
                Err(error) => Err(error),
            };
            if let Err(error) = depot {
                result.accounts.push(depot_account(None));
                result.balances_unknown.push(DEPOT.into());
                result.warnings.push(warning(&error, tr("Bitvavo: Depotbewertung konnte nicht abgerufen werden. Der bisherige Depotstand bleibt erhalten."))?);
                if private_rate_limited {
                    result.history_incomplete = ctx.only_account.as_deref() != Some(DEPOT);
                    return Ok(result);
                }
            }
        }
        if ctx.only_account.as_deref() != Some(DEPOT) && !ctx.skipped_accounts.contains(CASH) {
            match fetch_bookings(&self.host, &http, ctx).await {
                Ok((bookings, skipped)) => {
                    result.transactions = bookings;
                    if skipped != 0 {
                        result.warnings.push(trf("Bitvavo: Fehlerhafte Einträge übersprungen ({0}). Bei fehlenden Buchungen den Zeitraum erneut abrufen.", &[&skipped]));
                    }
                }
                Err(error) => {
                    result.history_incomplete = true;
                    result.warnings.push(warning(&error, tr("Bitvavo: Die EUR-Buchungen konnten nicht vollständig abgerufen werden."))?);
                }
            }
        } else if ctx.full_fetch && ctx.skipped_accounts.contains(CASH) {
            result.history_incomplete = true;
            result.warnings.push(tr("Bitvavo: Das EUR-Konto ist abgewählt. Der angeforderte Zeitraum bleibt vorgemerkt.").into());
        }
        Ok(result)
    }
}

fn warning(error: &CoreError, context: &str) -> CoreResult<String> {
    match error {
        CoreError::SessionClosed => Err(CoreError::SessionClosed),
        CoreError::Authentication { .. } | CoreError::Bank { .. } => {
            Ok(format!("{context} {error}"))
        }
        _ => Ok(context.into()),
    }
}

fn credentials(ctx: &ConnectContext) -> CoreResult<(HeaderValue, &str)> {
    let invalid = || CoreError::Authentication {
        message: tr("Bitvavo benötigt API-Schlüssel und API-Secret.").into(),
    };
    let secret = ctx.secret.expose().trim();
    let key = ctx.login_name.trim();
    if key.is_empty() || secret.is_empty() {
        return Err(invalid());
    }
    let mut header = HeaderValue::from_str(key).map_err(|_| invalid())?;
    header.set_sensitive(true);
    Ok((header, secret))
}

fn signature(secret: &[u8], timestamp: &str, path: &str) -> CoreResult<HeaderValue> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret).map_err(|_| CoreError::protocol("Bitvavo: HMAC"))?;
    mac.update(timestamp.as_bytes());
    mac.update(b"GET");
    mac.update(path.as_bytes());
    let digest = Zeroizing::new(<[u8; 32]>::from(mac.finalize().into_bytes()));
    let mut encoded = Zeroizing::new([0u8; 64]);
    hex::encode_to_slice(&digest[..], &mut encoded[..])
        .map_err(|_| CoreError::protocol("Bitvavo: HMAC"))?;
    let mut header =
        HeaderValue::from_bytes(&encoded[..]).map_err(|_| CoreError::protocol("Bitvavo: HMAC"))?;
    header.set_sensitive(true);
    Ok(header)
}

fn retry_delay(
    headers: &reqwest::header::HeaderMap,
    now: i64,
    retried: bool,
) -> Option<std::time::Duration> {
    let reset = headers
        .get("bitvavo-ratelimit-resetat")?
        .to_str()
        .ok()?
        .parse::<i64>()
        .ok()?;
    match reset.checked_sub(now)? {
        ms @ 1..=5000 if !retried => Some(std::time::Duration::from_millis(ms as u64)),
        _ => None,
    }
}

async fn get<T: DeserializeOwned>(
    host: &str,
    http: &reqwest::Client,
    path: &str,
    ctx: &ConnectContext,
) -> CoreResult<T> {
    let mut retried = false;
    loop {
        if ctx.cancelled.is_set() {
            return Err(CoreError::SessionClosed);
        }
        let mut request = http.get(format!("{host}{path}"));
        if path != TICKER {
            let (key, secret) = credentials(ctx)?;
            let timestamp = dates::now_ms().to_string();
            request = request
                .header("Bitvavo-Access-Key", key)
                .header(
                    "Bitvavo-Access-Signature",
                    signature(secret.as_bytes(), &timestamp, path)?,
                )
                .header("Bitvavo-Access-Timestamp", timestamp);
        }
        let response = request.send().await?;
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            if let Some(delay) = retry_delay(response.headers(), dates::now_ms(), retried) {
                retried = true;
                drop(response);
                tokio::time::sleep(delay).await;
                continue;
            }
            return Err(CoreError::Bank {
                code: "429".into(),
                message: tr("Bitvavo: Anfragelimit erreicht. Bitte später erneut abrufen.").into(),
            });
        }
        if path != TICKER && matches!(status.as_u16(), 401 | 403) {
            let message = tr(
                "Bitvavo: Bitte API-Schlüssel, API-Geheimnis, Leserechte und Systemzeit prüfen.",
            );
            return Err(CoreError::Authentication {
                message: message.into(),
            });
        }
        if !status.is_success() {
            return Err(CoreError::Bank {
                code: status.as_u16().to_string(),
                message: tr("Bitvavo hat den Abruf abgelehnt.").into(),
            });
        }
        let body = super::read_body_limited(response, super::MAX_TEXT_BYTES).await?;
        if ctx.cancelled.is_set() {
            return Err(CoreError::SessionClosed);
        }
        return serde_json::from_slice(&body)
            .map_err(|_| CoreError::protocol("Bitvavo: ungültige API-Antwort"));
    }
}

#[derive(Deserialize)]
struct Balance {
    symbol: String,
    #[serde(default)]
    available: serde_json::Value,
    #[serde(default, rename = "inOrder")]
    in_order: serde_json::Value,
}

impl Balance {
    fn quantity(&self) -> CoreResult<Decimal> {
        amount(self.available.as_str().ok_or_else(invalid_amount)?)?
            .checked_add(amount(self.in_order.as_str().ok_or_else(invalid_amount)?)?)
            .ok_or_else(invalid_amount)
    }
}

#[derive(Deserialize)]
struct Ticker {
    market: String,
    price: Option<String>,
}

fn account(reference: &str, name: &str, kind: AccountKind, balance_cents: i64) -> RemoteAccount {
    RemoteAccount {
        external_ref: reference.into(),
        name: name.into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        kind,
        currency: "EUR".into(),
        balance_cents,
        balance_date: dates::today_iso(),
    }
}

#[derive(Deserialize)]
struct Staked {
    symbol: String,
    amount: String,
}

// A new depot without a complete valuation has neither a reported total
// nor a valuation date. Existing depots keep both via balances_unknown.
fn depot_account(value: Option<i64>) -> RemoteAccount {
    let mut depot = account(
        DEPOT,
        "Bitvavo",
        AccountKind::Brokerage,
        value.unwrap_or_default(),
    );
    if value.is_none() {
        depot.balance_date.clear();
    }
    depot
}

async fn fetch_depot(
    host: &str,
    http: &reqwest::Client,
    ctx: &ConnectContext,
    balances: &[Balance],
    staked: Vec<Staked>,
    out: &mut FetchResult,
) -> CoreResult<()> {
    let quantities = inventory(balances, staked)?;
    let prices = if quantities.is_empty() {
        Vec::new()
    } else {
        get(host, http, TICKER, ctx).await?
    };
    add_depot(out, quantities, prices)
}

fn inventory(balances: &[Balance], staked: Vec<Staked>) -> CoreResult<BTreeMap<String, Decimal>> {
    let mut quantities = BTreeMap::new();
    for row in balances.iter().filter(|row| row.symbol != "EUR") {
        quantities.insert(row.symbol.clone(), row.quantity()?);
    }
    for row in staked {
        let quantity = quantities.entry(row.symbol).or_default();
        *quantity = quantity
            .checked_add(amount(&row.amount)?)
            .ok_or_else(invalid_amount)?;
    }
    Ok(quantities)
}

fn add_depot(
    out: &mut FetchResult,
    assets: BTreeMap<String, Decimal>,
    prices: Vec<Ticker>,
) -> CoreResult<()> {
    let prices: HashMap<_, _> = prices
        .iter()
        .filter_map(|row| {
            let price = decimal(row.price.as_deref()?, '.')?;
            (price > Decimal::ZERO).then_some((row.market.strip_suffix("-EUR")?, price))
        })
        .collect();
    let mut holdings = Vec::new();
    let mut unpriced = HashSet::new();
    let mut total = 0i64;
    for (symbol, quantity) in assets {
        if quantity.is_zero() {
            continue;
        }
        let (price, value) = match prices.get(symbol.as_str()) {
            Some(&price) => {
                let value = quantity.checked_mul(price).ok_or_else(invalid_amount)?;
                (to_cents(price)?, to_cents(value)?)
            }
            None => {
                unpriced.insert(symbol.clone());
                (0, 0)
            }
        };
        total = total.checked_add(value).ok_or_else(invalid_amount)?;
        holdings.push(RemoteHolding {
            account_ref: DEPOT.into(),
            direct_crypto: true,
            classification: ClassificationValues {
                asset_class: Some(AssetClass::Crypto),
                instrument: Some(InstrumentKind::DirectHolding),
            },
            holding: Holding {
                wkn: symbol.clone(),
                name: symbol,
                quantity: quantity.to_f64().ok_or_else(invalid_amount)?,
                current_price_cents: price,
                value_cents: value,
                ..Default::default()
            },
        });
    }
    out.holdings = holdings;
    out.holdings_fetched.push(DEPOT.into());
    out.accounts
        .push(depot_account(unpriced.is_empty().then_some(total)));
    if !unpriced.is_empty() {
        out.unpriced_holdings.insert(DEPOT.into(), unpriced);
        out.balances_unknown.push(DEPOT.into());
        out.warnings
            .push(tr("Bitvavo: Für einzelne Krypto-Bestände fehlt ein EUR-Kurs.").into());
    } else {
        out.balances_reported.push(DEPOT.into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryPage {
    items: Vec<serde_json::Value>,
    current_page: u32,
    total_pages: u32,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Event {
    transaction_id: String,
    executed_at: String,
    #[serde(rename = "type")]
    kind: String,
    price_currency: Option<String>,
    price_amount: Option<String>,
    sent_currency: Option<String>,
    sent_amount: Option<String>,
    received_currency: Option<String>,
    received_amount: Option<String>,
    fees_currency: Option<String>,
    fees_amount: Option<String>,
}

async fn fetch_bookings(
    host: &str,
    http: &reqwest::Client,
    ctx: &ConnectContext,
) -> CoreResult<(Vec<RemoteTransaction>, usize)> {
    let mut skipped = 0;
    let mut bookings = Vec::new();
    let since = ctx.since_for(CASH);
    let from = dates::parse_iso(since)
        .and_then(|date| {
            jiff::tz::TimeZone::system()
                .to_timestamp(date.at(0, 0, 0, 0))
                .ok()
        })
        .map_or(0, |timestamp| timestamp.as_millisecond().max(0));
    let to = dates::now_ms();
    let mut seen = HashMap::new();
    let mut last_page = None;
    for page in 1.. {
        let path =
            format!("/v2/account/history?fromDate={from}&toDate={to}&page={page}&maxItems=100");
        let result: HistoryPage = get(host, http, &path, ctx).await?;
        let total_pages = result.total_pages.max(1);
        if result.current_page != page || total_pages != *last_page.get_or_insert(total_pages) {
            return Err(CoreError::protocol(
                "Bitvavo: Transaktionshistorie änderte sich während des Abrufs",
            ));
        }
        for item in result.items {
            let Ok(event) = serde_json::from_value::<Event>(item) else {
                skipped += 1;
                continue;
            };
            let Ok(booking) = event.booking() else {
                skipped += 1;
                continue;
            };
            if let Some(previous) = seen.get(&event.transaction_id) {
                if previous != &event {
                    return Err(CoreError::protocol(
                        "Bitvavo: Transaktionshistorie änderte sich während des Abrufs",
                    ));
                }
                continue;
            }
            seen.insert(event.transaction_id.clone(), event);
            if let Some(tx) = booking
                && tx.booking_date.as_str() >= since
            {
                bookings.push(tx);
            }
        }
        if page == total_pages {
            break;
        }
    }
    Ok((bookings, skipped))
}

impl Event {
    fn booking(&self) -> CoreResult<Option<RemoteTransaction>> {
        let eur = |currency: Option<&str>, value: Option<&str>| match (currency, value) {
            (None, None) => Ok(Decimal::ZERO),
            (Some("EUR"), Some(value)) => amount(value),
            (Some(code), Some(_)) if !code.trim().is_empty() => Ok(Decimal::ZERO),
            _ => Err(invalid_amount()),
        };
        let received = eur(
            self.received_currency.as_deref(),
            self.received_amount.as_deref(),
        )?;
        let sent = eur(self.sent_currency.as_deref(), self.sent_amount.as_deref())?;
        let fee = eur(self.fees_currency.as_deref(), self.fees_amount.as_deref())?;
        let delta = received
            .checked_sub(sent)
            .and_then(|value| value.checked_sub(fee))
            .ok_or_else(invalid_amount)?;
        let cents = to_cents(delta)?;
        if cents == 0 {
            return Ok(None);
        }
        let date = self.booking_date()?;
        let (title, details) = self.booking_text(delta);
        Ok(Some(RemoteTransaction {
            account_ref: CASH.into(),
            external_id: self.transaction_id.clone(),
            booking_date: date.clone(),
            value_date: date,
            amount_cents: cents,
            currency: "EUR".into(),
            counterparty: title,
            purpose: details,
            ..Default::default()
        }))
    }

    fn booking_date(&self) -> CoreResult<String> {
        if self.transaction_id.trim().is_empty() {
            return Err(CoreError::protocol("Bitvavo: fehlende Transaktions-ID"));
        }
        let timestamp = self
            .executed_at
            .parse()
            .map_err(|_| CoreError::protocol("Bitvavo: ungültiges Buchungsdatum"))?;
        Ok(iso(local_date(timestamp)))
    }

    fn eur_price(
        &self,
        quote: Option<&str>,
        gross: Option<Decimal>,
        quantity: Option<Decimal>,
    ) -> Option<Decimal> {
        (self.price_currency.as_deref() == Some("EUR"))
            .then(|| {
                self.price_amount
                    .as_deref()
                    .and_then(|price| decimal(price, '.'))
            })
            .flatten()
            .filter(|price| *price > Decimal::ZERO)
            .or_else(|| {
                if quote != Some("EUR") {
                    return None;
                }
                gross?
                    .checked_div(quantity?)
                    .filter(|price| *price > Decimal::ZERO)
            })
    }

    fn booking_text(&self, delta: Decimal) -> (String, String) {
        let mut details = Vec::new();
        let trade = match self.kind.as_str() {
            "buy" | "convert_buy" => Some((
                "Kauf",
                self.received_currency.as_deref(),
                self.received_amount.as_deref(),
                self.sent_currency.as_deref(),
                self.sent_amount.as_deref(),
            )),
            "sell" | "convert_sell" => Some((
                "Verkauf",
                self.sent_currency.as_deref(),
                self.sent_amount.as_deref(),
                self.received_currency.as_deref(),
                self.received_amount.as_deref(),
            )),
            _ => None,
        };
        let title = if let Some((action, symbol, units, quote, gross)) = trade {
            let quantity = units.and_then(|units| decimal(units, '.'));
            if let (Some(quantity), Some(symbol)) = (quantity, symbol) {
                details.push(format_decimal(quantity, symbol));
            }
            let price =
                self.eur_price(quote, gross.and_then(|gross| decimal(gross, '.')), quantity);
            if let Some(price) = price {
                let price = format_decimal(price.round_dp(12), "EUR");
                details.push(trf("Kurs: {0}", &[&price]));
            }
            match symbol {
                Some(symbol) => format!("{} {symbol}", tr(action)),
                None => tr(action).into(),
            }
        } else {
            details.push(format_decimal(
                delta
                    .abs()
                    .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero),
                "EUR",
            ));
            tr(match self.kind.as_str() {
                "deposit" => "Einzahlung",
                "withdrawal" => "Auszahlung",
                "withdrawal_cancelled" => "Stornierte Auszahlung",
                "rebate" => "Rückvergütung",
                "staking" | "fixed_staking" => "Staking-Ertrag",
                _ => "Bitvavo-Transaktion",
            })
            .into()
        };
        if let (Some(fee), Some(currency)) = (
            self.fees_amount
                .as_deref()
                .and_then(|fee| decimal(fee, '.')),
            self.fees_currency.as_deref(),
        ) {
            let fee = if currency == "EUR" {
                fee.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
            } else {
                fee
            };
            let fee = format_decimal(fee, currency);
            details.push(trf("Gebühr: {0}", &[&fee]));
        }
        (title, details.join(" · "))
    }
}

fn format_decimal(value: Decimal, currency: &str) -> String {
    let value = if currency == "EUR" && value.scale() <= 2 {
        format!("{value:.2}")
    } else {
        value.normalize().to_string()
    };
    match i18n::current() {
        Lang::De => format!("{} {currency}", value.replace('.', ",")),
        Lang::En => format!("{value} {currency}"),
    }
}

fn amount(text: &str) -> CoreResult<Decimal> {
    decimal(text, '.').ok_or_else(invalid_amount)
}

fn to_cents(value: Decimal) -> CoreResult<i64> {
    cents_rounded(value).ok_or_else(invalid_amount)
}

fn invalid_amount() -> CoreError {
    CoreError::protocol("Bitvavo: ungültiger Betrag")
}

#[cfg(test)]
#[path = "tests/bitvavo.rs"]
mod tests;
