//! Read-only Bitvavo REST connector for the EUR cash account and crypto depot.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::header::HeaderValue;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::Sha256;

use super::{
    BankConnector, ChallengeResponse, ConnectContext, FetchResult, Phase, RemoteAccount,
    RemoteHolding, RemoteSecurityTransaction, RemoteTransaction,
};
use crate::dates::{self, iso, local_date};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{self, Lang, tr, trf};
use crate::models::{AccountKind, Holding, SecurityDirection, SecurityTransaction};
use crate::money::{cents_rounded, decimal};
use crate::secret::SecretJson;

pub(crate) mod valuation;

const HOST: &str = "https://api.bitvavo.com";
const CASH: &str = "bitvavo-eur";
pub(crate) const DEPOT: &str = "bitvavo-crypto";

pub struct BitvavoConnector;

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
        let balances: Vec<Balance> = get(&http, "/v2/balance", Some(ctx)).await?;
        let mut result = FetchResult::default();
        let cash_since = (ctx.only_account.as_deref() != Some(DEPOT)
            && !ctx.skipped_accounts.contains(CASH))
        .then(|| ctx.since_for(CASH));
        let depot_since = (ctx.only_account.as_deref() != Some(CASH)
            && !ctx.skipped_accounts.contains(DEPOT))
        .then(|| ctx.since_for(DEPOT));
        if ctx.only_account.as_deref() != Some(DEPOT) {
            let eur = balances.iter().find(|row| row.symbol == "EUR");
            let amount = eur.map(Balance::quantity).transpose()?.unwrap_or_default();
            result.accounts.push(account(
                CASH,
                "Bitvavo EUR",
                AccountKind::Checking,
                to_cents(amount)?,
            ));
            result.balances_reported.push(CASH.into());
        }
        if depot_since.is_some() {
            let assets = balances
                .iter()
                .filter(|row| row.symbol != "EUR")
                .collect::<Vec<_>>();
            let prices = if assets.is_empty() {
                Ok(Vec::new())
            } else {
                get::<Vec<Ticker>>(&http, "/v2/ticker/price", None).await
            };
            if prices
                .and_then(|prices| add_depot(&mut result, &assets, prices))
                .is_err()
            {
                result
                    .accounts
                    .push(account(DEPOT, "Bitvavo", AccountKind::Brokerage, 0));
                result.balances_unknown.push(DEPOT.into());
                result.warnings.push(tr("Bitvavo: Depotbewertung konnte nicht abgerufen werden. Der bisherige Depotstand bleibt erhalten.").into());
            }
        }
        if let Some(since) = cash_since.into_iter().chain(depot_since).min() {
            let mut ledger = depot_since
                .map(|_| {
                    if ctx.state.is_empty() {
                        Ok(valuation::Ledger::default())
                    } else {
                        ctx.state.decode()
                    }
                })
                .transpose()?;
            let to = history(
                &http,
                ctx,
                since,
                cash_since,
                depot_since,
                &mut result,
                ledger.as_mut(),
            )
            .await?;
            if let Some(mut ledger) = ledger
                && result
                    .holdings_fetched
                    .iter()
                    .any(|reference| reference == DEPOT)
            {
                ledger.value(&http, &balances, to).await;
                result.state = Some(SecretJson::encode(&ledger)?);
            }
        }
        Ok(result)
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
    let mut header = HeaderValue::from_str(&hex::encode(mac.finalize().into_bytes()))
        .map_err(|_| CoreError::protocol("Bitvavo: HMAC"))?;
    header.set_sensitive(true);
    Ok(header)
}

async fn get<T: DeserializeOwned>(
    http: &reqwest::Client,
    path: &str,
    ctx: Option<&ConnectContext>,
) -> CoreResult<T> {
    let mut request = http.get(format!("{HOST}{path}"));
    if let Some(ctx) = ctx {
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
    if !status.is_success() {
        return Err(CoreError::Bank {
            code: status.as_u16().to_string(),
            message: tr("Bitvavo hat den Abruf abgelehnt.").into(),
        });
    }
    let body = super::read_body_limited(response, super::MAX_TEXT_BYTES).await?;
    serde_json::from_slice(&body).map_err(|_| CoreError::protocol("Bitvavo: ungültige API-Antwort"))
}

#[derive(Deserialize)]
struct Balance {
    symbol: String,
    available: String,
    #[serde(rename = "inOrder")]
    in_order: String,
}

impl Balance {
    fn quantity(&self) -> CoreResult<Decimal> {
        amount(&self.available)?
            .checked_add(amount(&self.in_order)?)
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

fn add_depot(out: &mut FetchResult, assets: &[&Balance], prices: Vec<Ticker>) -> CoreResult<()> {
    let prices: HashMap<_, _> = prices
        .iter()
        .filter_map(|row| {
            let price = decimal(row.price.as_deref()?, '.')?;
            (price > Decimal::ZERO).then_some((row.market.strip_suffix("-EUR")?, price))
        })
        .collect();
    let mut holdings = Vec::new();
    let mut unknown = false;
    let mut total = 0i64;
    for asset in assets {
        let quantity = asset.quantity()?;
        if quantity.is_zero() {
            continue;
        }
        let (price, value) = match prices.get(asset.symbol.as_str()) {
            Some(&price) => {
                let value = quantity.checked_mul(price).ok_or_else(invalid_amount)?;
                (to_cents(price)?, to_cents(value)?)
            }
            None => {
                unknown = true;
                (0, 0)
            }
        };
        total = total.checked_add(value).ok_or_else(invalid_amount)?;
        holdings.push(RemoteHolding {
            account_ref: DEPOT.into(),
            direct_crypto: true,
            holding: Holding {
                wkn: asset.symbol.clone(),
                name: asset.symbol.clone(),
                quantity: quantity.to_f64().ok_or_else(invalid_amount)?,
                current_price_cents: price,
                value_cents: value,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    out.holdings = holdings;
    out.holdings_fetched.push(DEPOT.into());
    out.accounts
        .push(account(DEPOT, "Bitvavo", AccountKind::Brokerage, total));
    if unknown {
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
    items: Vec<Event>,
    current_page: u32,
    total_pages: u32,
}

#[derive(Deserialize)]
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

async fn history(
    http: &reqwest::Client,
    ctx: &ConnectContext,
    since: &str,
    cash_since: Option<&str>,
    depot_since: Option<&str>,
    out: &mut FetchResult,
    mut ledger: Option<&mut valuation::Ledger>,
) -> CoreResult<i64> {
    let mut from = dates::parse_iso(since)
        .and_then(|date| {
            jiff::tz::TimeZone::system()
                .to_timestamp(date.at(0, 0, 0, 0))
                .ok()
        })
        .map_or(0, |timestamp| timestamp.as_millisecond().max(0));
    let to = dates::now_ms();
    if let Some(ledger) = ledger.as_deref_mut() {
        if ledger.through_ms > 0 {
            from = from.min(ledger.through_ms.saturating_sub(86_400_000));
        }
        ledger.events.retain(|_, entry| entry.stamp < from);
        ledger.through_ms = to;
    }
    let mut seen = HashSet::new();
    let mut last_page = None;
    for page in 1.. {
        let path =
            format!("/v2/account/history?fromDate={from}&toDate={to}&page={page}&maxItems=100");
        let result: HistoryPage = get(http, &path, Some(ctx)).await?;
        let total_pages = result.total_pages.max(1);
        if result.current_page != page || total_pages != *last_page.get_or_insert(total_pages) {
            return Err(CoreError::protocol(
                "Bitvavo: Transaktionshistorie änderte sich während des Abrufs",
            ));
        }
        for item in result.items {
            if item.transaction_id.is_empty() || seen.insert(item.transaction_id.clone()) {
                item.append_to(cash_since, depot_since, out)?;
                if let Some(ledger) = ledger.as_deref_mut()
                    && let Some(entry) = valuation::Entry::from_event(&item)?
                {
                    if item.transaction_id.is_empty() {
                        return Err(CoreError::protocol("Bitvavo: fehlende Transaktions-ID"));
                    }
                    ledger.events.insert(item.transaction_id, entry);
                }
            }
        }
        if page == total_pages {
            break;
        }
    }
    Ok(to)
}

impl Event {
    fn append_to(
        &self,
        cash_since: Option<&str>,
        depot_since: Option<&str>,
        out: &mut FetchResult,
    ) -> CoreResult<()> {
        if let Some(since) = cash_since
            && let Some(booking) = self.booking()?
            && booking.booking_date.as_str() >= since
        {
            out.transactions.push(booking);
        }
        if let Some(since) = depot_since
            && let Some(trade) = self.depot_trade()?
            && trade.transaction.booking_date.as_str() >= since
        {
            out.security_transactions.push(trade);
        }
        Ok(())
    }

    fn booking(&self) -> CoreResult<Option<RemoteTransaction>> {
        let eur = |currency: Option<&str>, value: Option<&str>| {
            if currency == Some("EUR") {
                value.map_or_else(|| Err(invalid_amount()), amount)
            } else {
                Ok(Decimal::ZERO)
            }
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

    fn depot_trade(&self) -> CoreResult<Option<RemoteSecurityTransaction>> {
        let (direction, symbol, units, gross) = match (
            self.kind.as_str(),
            self.sent_currency.as_deref(),
            self.received_currency.as_deref(),
        ) {
            ("buy" | "convert_buy", Some("EUR"), Some(symbol))
                if !symbol.is_empty() && symbol != "EUR" =>
            {
                (
                    SecurityDirection::Buy,
                    symbol,
                    self.received_amount.as_deref(),
                    self.sent_amount.as_deref(),
                )
            }
            ("sell" | "convert_sell", Some(symbol), Some("EUR"))
                if !symbol.is_empty() && symbol != "EUR" =>
            {
                (
                    SecurityDirection::Sell,
                    symbol,
                    self.sent_amount.as_deref(),
                    self.received_amount.as_deref(),
                )
            }
            _ => return Ok(None),
        };
        let quantity = units
            .and_then(|units| decimal(units, '.'))
            .filter(|units| *units > Decimal::ZERO)
            .ok_or_else(invalid_amount)?;
        let gross = gross
            .and_then(|gross| decimal(gross, '.'))
            .filter(|gross| *gross >= Decimal::ZERO)
            .ok_or_else(invalid_amount)?;
        let price = self
            .eur_price(Some("EUR"), Some(gross), Some(quantity))
            .ok_or_else(invalid_amount)?;
        let date = self.booking_date()?;
        let fees_cents = if self.fees_currency.as_deref() == Some("EUR") {
            to_cents(
                self.fees_amount
                    .as_deref()
                    .map_or_else(|| Err(invalid_amount()), amount)?,
            )?
        } else {
            0
        };
        // The depot has one currency for monetary columns. Preserve other fee
        // currencies and the precise unit price in the existing note field.
        let (_, note) = self.booking_text(Decimal::ZERO);
        Ok(Some(RemoteSecurityTransaction {
            account_ref: DEPOT.into(),
            external_id: self.transaction_id.clone(),
            cash_external_id: self.transaction_id.clone(),
            transaction: SecurityTransaction {
                booking_date: date,
                name: symbol.into(),
                direction,
                quantity: quantity.to_f64().ok_or_else(invalid_amount)?,
                price_cents: to_cents(price)?,
                currency: "EUR".into(),
                value_cents: to_cents(gross)?,
                fees_cents,
                booking_text: note,
                ..Default::default()
            },
        }))
    }

    fn booking_date(&self) -> CoreResult<String> {
        if self.transaction_id.is_empty() {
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
            details.push(format_decimal(delta.abs().round_dp(2), "EUR"));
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
