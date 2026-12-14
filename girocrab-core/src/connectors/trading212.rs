//! Trading 212 – the broker's public REST API (live), read-only.
//!
//! Authentication is HTTP Basic with the API key as user and the API secret as
//! password (Trading 212 app → Einstellungen → API). The API covers Invest and
//! Stocks ISA accounts only; CFD accounts have no public API.
//!
//! The connector reads two figures from `account/summary`: the cash balance
//! (available, in pies and reserved for orders) and the value of the
//! investments. They become a cash account and a depot account, so their sum
//! is the account's total value. Positions come from `equity/positions`,
//! trades from `equity/history/orders`, dividends from
//! `equity/history/dividends` and deposits, withdrawals, fees and interest
//! from `equity/history/transactions`. Trades and dividends also create a cash
//! booking on the cash account and are linked to their securities
//! transaction by the same `external_id`.
//!
//! The history endpoints have no date filter: they page back from the newest
//! entry, so the connector stops as soon as a page reaches `ctx.since`. Their
//! rate limit is 20 requests per minute; `x-ratelimit-remaining` and
//! `x-ratelimit-reset` make the connector wait for the next window instead of
//! hitting the limit, and a 429 is waited out and retried.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use super::{
    BankConnector, ChallengeResponse, ConnectContext, FetchResult, Phase, RemoteAccount,
    RemoteHolding, RemoteSecurityTransaction, RemoteTransaction, client_builder,
    same_host_redirects,
};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::{AccountKind, Holding, SecurityDirection, SecurityTransaction};
use crate::money::json_number_to_cents_rounded;

/// Trading 212 has a live and a paper-trading environment; GiroCrab uses the
/// live one only.
const ORIGIN: &str = "https://live.trading212.com";
const API: &str = "/api/v0";
const PAGE_LIMIT: u32 = 50;
/// Upper bound per history list and sync (3000 items; 20 requests per minute):
/// a very long history is cut and reported as incomplete.
const MAX_PAGES: usize = 60;
/// How long to wait when a 429 carries no usable reset time.
const RATE_LIMIT_FALLBACK_SECS: i64 = 60;
/// A wrong server clock must not stall a sync beyond this.
const RATE_LIMIT_WAIT_CAP: i64 = 90;
/// Tries per request when the bank keeps answering 429; each wait is one
/// rate-limit window, so the sync gives up after several minutes.
const RATE_LIMIT_RETRIES: u32 = 6;

/// Cash and investments of one sync, read once by `begin()`.
#[derive(Debug, Clone, Default)]
struct Summary {
    account_id: String,
    currency: String,
    cash_cents: i64,
    investments_cents: i64,
}

pub struct Trading212Connector {
    client: Option<reqwest::Client>,
    summary: Option<Summary>,
    /// Unix second before which the next request must wait (rate limit).
    wait_until: i64,
}

impl Default for Trading212Connector {
    fn default() -> Self {
        Self::new()
    }
}

impl Trading212Connector {
    pub fn new() -> Self {
        Self {
            client: None,
            summary: None,
            wait_until: 0,
        }
    }

    fn client(&mut self) -> CoreResult<reqwest::Client> {
        if let Some(c) = &self.client {
            return Ok(c.clone());
        }
        let c = client_builder(Duration::from_secs(60))
            .redirect(same_host_redirects())
            .referer(false)
            .build()?;
        Ok(self.client.insert(c).clone())
    }

    async fn get_json(&mut self, ctx: &ConnectContext, path: &str) -> CoreResult<Value> {
        let client = self.client()?;
        let url = format!("{ORIGIN}{path}");
        let mut retries = 0;
        loop {
            // cancelled mid-fetch: no further request to the bank (#1730)
            if ctx.cancelled.is_set() {
                return Err(CoreError::SessionClosed);
            }
            let wait = self.wait_until - now();
            if wait > 0 {
                tokio::time::sleep(Duration::from_secs(wait as u64)).await;
            }
            // cancelled while waiting for the rate-limit window: stop before sending
            if ctx.cancelled.is_set() {
                return Err(CoreError::SessionClosed);
            }
            let resp = client
                .get(&url)
                .basic_auth(ctx.login_name.trim(), Some(ctx.secret.expose().trim()))
                .send()
                .await?;
            let status = resp.status();
            self.note_rate_limit(&resp);
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                retries += 1;
                if retries > RATE_LIMIT_RETRIES {
                    return Err(CoreError::Bank {
                        code: "429".into(),
                        message: tr(
                            "Trading 212: Abruflimit erreicht. Bitte in einer Minute erneut synchronisieren.",
                        )
                        .into(),
                    });
                }
                // `note_rate_limit` knows the reset time; without the header
                // wait one full window before the next try.
                if self.wait_until <= now() {
                    self.wait_until = now() + RATE_LIMIT_FALLBACK_SECS;
                }
                continue;
            }
            if status == reqwest::StatusCode::UNAUTHORIZED
                || status == reqwest::StatusCode::FORBIDDEN
            {
                return Err(CoreError::Authentication {
                    message: tr("Trading 212: API-Schlüssel oder Secret ist ungültig.").into(),
                });
            }
            let body = super::read_text_limited(resp).await?;
            if !status.is_success() {
                return Err(CoreError::Bank {
                    code: status.as_u16().to_string(),
                    message: format!("Trading 212: HTTP {status}"),
                });
            }
            return serde_json::from_str(&body).map_err(|e| CoreError::Protocol {
                message: format!("Trading 212: {e}"),
            });
        }
    }

    /// Remembers a used-up window, so the next request waits for its reset
    /// instead of being refused.
    fn note_rate_limit(&mut self, resp: &reqwest::Response) {
        if let Some(until) = rate_limit_wait(resp.headers(), now()) {
            self.wait_until = self.wait_until.max(until);
        }
    }

    async fn summary(&mut self, ctx: &ConnectContext) -> CoreResult<Summary> {
        let v = self
            .get_json(ctx, &format!("{API}/equity/account/summary"))
            .await?;
        let account_id = id_of(&v["id"]);
        if account_id.is_empty() {
            return Err(CoreError::Protocol {
                message: tr("Trading 212: Antwort ohne Kontonummer.").into(),
            });
        }
        let currency = {
            let c = str_of(&v["currency"]).to_ascii_uppercase();
            if c.is_empty() { "EUR".into() } else { c }
        };
        let cash = &v["cash"];
        let cash_cents = cents(&cash["availableToTrade"]).unwrap_or(0)
            + cents(&cash["inPies"]).unwrap_or(0)
            + cents(&cash["reservedForOrders"]).unwrap_or(0);
        let investments_cents = cents(&v["investments"]["currentValue"]).unwrap_or(0);
        Ok(Summary {
            account_id,
            currency,
            cash_cents,
            investments_cents,
        })
    }

    /// One page of a history list: its items and the path of the next page.
    async fn page(
        &mut self,
        ctx: &ConnectContext,
        path: &str,
    ) -> CoreResult<(Vec<Value>, Option<String>)> {
        let v = self.get_json(ctx, path).await?;
        let items = v
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let next = v
            .get("nextPagePath")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
            .map(str::to_string);
        Ok((items, next))
    }

    /// Pages a history list back from the newest entry until it reaches
    /// `since`. Returns `false` when the page limit cut it short.
    async fn pages_since(
        &mut self,
        ctx: &ConnectContext,
        first: &str,
        since: &str,
        date_of: impl Fn(&Value) -> String,
        mut each: impl FnMut(&Value),
    ) -> CoreResult<bool> {
        let mut path = first.to_string();
        for _ in 0..MAX_PAGES {
            let (items, next) = self.page(ctx, &path).await?;
            let reached_since = items
                .iter()
                .map(&date_of)
                .any(|d| !d.is_empty() && d.as_str() < since);
            for item in &items {
                let date = date_of(item);
                if date.is_empty() || date.as_str() < since {
                    continue;
                }
                each(item);
            }
            if items.is_empty() || reached_since {
                return Ok(true);
            }
            let Some(next) = next else {
                return Ok(true);
            };
            path = match next_path(&next) {
                Some(p) => p,
                None => {
                    return Err(CoreError::Protocol {
                        message: tr("Trading 212: unerwartete Seitenadresse.").into(),
                    });
                }
            };
        }
        Ok(false)
    }
}

#[async_trait]
impl BankConnector for Trading212Connector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        if ctx.login_name.trim().is_empty() || ctx.secret.expose().trim().is_empty() {
            return Err(CoreError::Authentication {
                message: tr("Bitte API-Schlüssel und API-Secret eingeben.").into(),
            });
        }
        self.summary = Some(self.summary(ctx).await?);
        Ok(Phase::Ready)
    }

    async fn respond(
        &mut self,
        _ctx: &ConnectContext,
        _response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let summary = match self.summary.clone() {
            Some(s) => s,
            None => self.summary(ctx).await?,
        };
        let today = crate::dates::today_iso();
        let cash_ref = format!("t212:cash:{}", summary.account_id);
        let depot_ref = format!("t212:depot:{}", summary.account_id);

        let mut out = FetchResult::default();
        out.accounts.push(RemoteAccount {
            external_ref: cash_ref.clone(),
            name: tr("Verrechnungskonto").into(),
            owner: String::new(),
            iban: String::new(),
            account_number: summary.account_id.clone(),
            currency: summary.currency.clone(),
            kind: AccountKind::Checking,
            balance_cents: summary.cash_cents,
            balance_date: today.clone(),
        });
        out.accounts.push(RemoteAccount {
            external_ref: depot_ref.clone(),
            name: tr("Depot").into(),
            owner: String::new(),
            iban: String::new(),
            account_number: summary.account_id.clone(),
            currency: summary.currency.clone(),
            kind: AccountKind::Brokerage,
            balance_cents: summary.investments_cents,
            balance_date: today,
        });
        out.balances_reported.push(cash_ref.clone());
        out.balances_reported.push(depot_ref.clone());

        let positions = self
            .get_json(ctx, &format!("{API}/equity/positions"))
            .await?;
        // The depot inventory must be a JSON array: a successful answer that is
        // not one must abort the fetch, not clear the stored holdings.
        let position_list = positions.as_array().ok_or_else(|| CoreError::Protocol {
            message: tr("Trading 212: Positionenantwort ist keine Liste.").into(),
        })?;
        out.holdings_fetched.push(depot_ref.clone());
        let mut names = std::collections::HashMap::new();
        for p in position_list {
            if let Some(h) = map_holding(&depot_ref, p, &summary.currency) {
                if !h.holding.isin.is_empty() && !h.holding.name.is_empty() {
                    names.insert(h.holding.isin.clone(), h.holding.name.clone());
                }
                out.holdings.push(h);
            }
        }

        let mut complete = true;
        match self
            .pages_since(
                ctx,
                &format!("{API}/equity/history/orders?limit={PAGE_LIMIT}"),
                &ctx.since,
                order_date,
                |item| {
                    if let Some(t) =
                        map_order(&cash_ref, &depot_ref, item, &summary.currency, &names)
                    {
                        out.transactions.push(t.0);
                        out.security_transactions.push(t.1);
                    }
                },
            )
            .await
        {
            Ok(done) => complete &= done,
            Err(e @ CoreError::Authentication { .. }) => return Err(e),
            Err(e) => {
                // One failed history list must not discard the bookings of the
                // others: report it and keep the collected result for the retry.
                complete = false;
                out.warnings.push(trf(
                    "Trading 212: Die Bestellungen konnten nicht vollständig geladen werden ({0}).",
                    &[&e],
                ));
            }
        }
        match self
            .pages_since(
                ctx,
                &format!("{API}/equity/history/dividends?limit={PAGE_LIMIT}"),
                &ctx.since,
                dividend_date,
                |item| {
                    if let Some(t) =
                        map_dividend(&cash_ref, &depot_ref, item, &summary.currency, &names)
                    {
                        out.transactions.push(t.0);
                        out.security_transactions.push(t.1);
                    }
                },
            )
            .await
        {
            Ok(done) => complete &= done,
            Err(e @ CoreError::Authentication { .. }) => return Err(e),
            Err(e) => {
                complete = false;
                out.warnings.push(trf(
                    "Trading 212: Die Dividenden konnten nicht vollständig geladen werden ({0}).",
                    &[&e],
                ));
            }
        }
        match self
            .pages_since(
                ctx,
                &format!("{API}/equity/history/transactions?limit={PAGE_LIMIT}"),
                &ctx.since,
                transaction_date,
                |item| {
                    if let Some(t) = map_cash_transaction(&cash_ref, item, &summary.currency) {
                        out.transactions.push(t);
                    }
                },
            )
            .await
        {
            Ok(done) => complete &= done,
            Err(e @ CoreError::Authentication { .. }) => return Err(e),
            Err(e) => {
                complete = false;
                out.warnings.push(trf(
                    "Trading 212: Die Transaktionen konnten nicht vollständig geladen werden ({0}).",
                    &[&e],
                ));
            }
        }
        out.history_incomplete = !complete;
        Ok(out)
    }
}

// ------------------------------------------------------------------ helpers

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn header_i64(headers: &reqwest::header::HeaderMap, name: &str) -> Option<i64> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

/// When the next request may start after `headers` report a used-up window;
/// `None` while requests remain or without the headers.
fn rate_limit_wait(headers: &reqwest::header::HeaderMap, now: i64) -> Option<i64> {
    if header_i64(headers, "x-ratelimit-remaining")? > 0 {
        return None;
    }
    let reset = header_i64(headers, "x-ratelimit-reset")
        .filter(|reset| *reset > now)
        .unwrap_or(now + RATE_LIMIT_FALLBACK_SECS);
    // One second past the reset so the retry is not on the boundary; a server
    // clock far ahead must not stall the sync.
    Some((reset + 1).min(now + RATE_LIMIT_WAIT_CAP))
}

fn str_of(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

/// A JSON id that may be a string or a number.
fn id_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn f64_of(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(0.0)
}

fn cents(v: &Value) -> Option<i64> {
    json_number_to_cents_rounded(v).ok()
}

/// `2026-11-10T12:48:01.123Z` (or epoch seconds) -> local `YYYY-MM-DD`.
fn local_date(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        if let Ok(ts) = s.parse::<jiff::Timestamp>() {
            return crate::dates::iso(crate::dates::local_date(ts));
        }
        // Date-only fallback: validate against the real calendar (Feb 30 is none).
        if let Some(d) = crate::dates::parse_iso(s) {
            return crate::dates::iso(d);
        }
        return String::new();
    }
    if let Some(secs) = v.as_i64()
        && let Ok(ts) = jiff::Timestamp::from_second(secs)
    {
        return crate::dates::iso(crate::dates::local_date(ts));
    }
    String::new()
}

/// Accepts only the API's own page paths: a server answer must not turn the
/// next request into a call to another host.
fn next_path(next: &str) -> Option<String> {
    let path = next.trim();
    (path.starts_with(API) && !path.contains("://") && !path.contains('\\'))
        .then(|| path.to_string())
}

fn order_date(item: &Value) -> String {
    let fill = &item["fill"];
    let d = local_date(&fill["filledAt"]);
    if d.is_empty() {
        local_date(&item["order"]["createdAt"])
    } else {
        d
    }
}

fn dividend_date(item: &Value) -> String {
    local_date(&item["paidOn"])
}

fn transaction_date(item: &Value) -> String {
    local_date(&item["dateTime"])
}

fn currency_or(v: &Value, fallback: &str) -> String {
    let c = str_of(v).to_ascii_uppercase();
    if c.is_empty() {
        fallback.to_string()
    } else {
        c
    }
}

fn map_holding(depot_ref: &str, p: &Value, account_currency: &str) -> Option<RemoteHolding> {
    let instrument = &p["instrument"];
    let isin = str_of(&instrument["isin"]);
    let ticker = str_of(&instrument["ticker"]);
    let name = {
        let n = str_of(&instrument["name"]);
        if n.is_empty() { ticker.clone() } else { n }
    };
    if isin.is_empty() && name.is_empty() {
        return None;
    }
    let quantity = f64_of(&p["quantity"]);
    if quantity <= 0.0 {
        return None;
    }
    let wallet = &p["walletImpact"];
    let value_cents = cents(&wallet["currentValue"]).unwrap_or(0);
    let cost_cents = cents(&wallet["totalCost"]).unwrap_or(0);
    let profit = cents(&wallet["unrealizedProfitLoss"]);
    let instrument_currency = str_of(&instrument["currency"]).to_ascii_uppercase();
    let native = !instrument_currency.is_empty() && instrument_currency != account_currency;
    let native_price = cents(&p["currentPrice"]);
    let native_purchase = cents(&p["averagePricePaid"]);
    let price_cents = (value_cents as f64 / quantity).round() as i64;
    let purchase_cents = (cost_cents as f64 / quantity).round() as i64;
    Some(RemoteHolding {
        classification: Default::default(),
        direct_crypto: false,
        account_ref: depot_ref.to_string(),
        holding: Holding {
            isin,
            name,
            quantity,
            current_price_cents: price_cents,
            purchase_price_cents: purchase_cents,
            value_cents,
            profit_loss_purchase_cents: profit,
            profit_loss_purchase_rel: (cost_cents != 0)
                .then(|| profit.unwrap_or(0) as f64 / cost_cents as f64 * 100.0),
            currency: if native {
                instrument_currency
            } else {
                String::new()
            },
            native_price_cents: native.then_some(native_price).flatten(),
            native_purchase_price_cents: native.then_some(native_purchase).flatten(),
            native_value_cents: native
                .then(|| native_price.map(|price| (price as f64 * quantity).round() as i64))
                .flatten(),
            ..Default::default()
        },
    })
}

/// A filled order: its cash booking and its securities transaction.
fn map_order(
    cash_ref: &str,
    depot_ref: &str,
    item: &Value,
    account_currency: &str,
    names: &std::collections::HashMap<String, String>,
) -> Option<(RemoteTransaction, RemoteSecurityTransaction)> {
    let order = &item["order"];
    let fill = &item["fill"];
    if !fill.is_object() {
        return None;
    }
    let fill_type = str_of(&fill["type"]).to_ascii_uppercase();
    if !fill_type.is_empty() && fill_type != "TRADE" {
        return None;
    }
    // An executed TRADE fill is a booking, whatever the parent order status
    // says (CANCELLED / REPLACED orders can still carry a fill).
    if f64_of(&fill["quantity"]).abs() <= 0.0 {
        return None;
    }
    let date = order_date(item);
    if date.is_empty() {
        return None;
    }
    let id = {
        let f = id_of(&fill["id"]);
        if f.is_empty() { id_of(&order["id"]) } else { f }
    };
    if id.is_empty() {
        return None;
    }
    let side = str_of(&order["side"]).to_ascii_uppercase();
    let direction = match side.as_str() {
        "SELL" => SecurityDirection::Sell,
        _ => SecurityDirection::Buy,
    };
    let quantity = f64_of(&fill["quantity"]).abs();
    let net = cents(&fill["walletImpact"]["netValue"]).unwrap_or(0);
    // Trading 212 reports the net cash impact; the side decides its sign so a
    // wrong sign in one answer cannot invert the cash balance.
    let amount = match direction {
        SecurityDirection::Sell => net.abs(),
        _ => -net.abs(),
    };
    let currency = account_currency_of(
        &fill["walletImpact"]["currency"],
        &order["currency"],
        account_currency,
    );
    // Fees and taxes are only summed when they are in the fill's currency.
    let (fees, taxes) = fees_and_taxes(&fill["walletImpact"]["taxes"], &currency);
    let instrument = &order["instrument"];
    let isin = str_of(&instrument["isin"]);
    let ticker = str_of(&instrument["ticker"]);
    let name = {
        let n = str_of(&instrument["name"]);
        if n.is_empty() {
            names.get(&isin).cloned().unwrap_or_default()
        } else {
            n
        }
    };
    // Gross value (quantity × price) without fees and taxes, in the account
    // currency: `price` is in the instrument currency, `fxRate` converts it.
    let instrument_currency = str_of(&instrument["currency"]).to_ascii_uppercase();
    let fx_rate = f64_of(&fill["walletImpact"]["fxRate"]);
    let fill_price = f64_of(&fill["price"]).abs();
    let gross = if fill_price > 0.0 && quantity > 0.0 {
        let rate = if instrument_currency.is_empty() || instrument_currency == currency {
            1.0
        } else if fx_rate > 0.0 {
            fx_rate
        } else {
            0.0
        };
        if rate > 0.0 {
            let v = fill_price * quantity * rate * 100.0;
            if v.is_finite() { v.round() as i64 } else { 0 }
        } else {
            0
        }
    } else {
        0
    };
    // Without a usable price: the net cash impact without fees and taxes (a buy
    // paid them on top, a sale had them deducted).
    let gross = if gross > 0 {
        gross
    } else {
        match direction {
            SecurityDirection::Sell => net.abs() + fees + taxes,
            _ => (net.abs() - fees - taxes).max(0),
        }
    };
    let label = match direction {
        SecurityDirection::Sell => tr("Wertpapierverkauf"),
        _ => tr("Wertpapierkauf"),
    };
    let purpose = if isin.is_empty() {
        format!("{label} {ticker}")
    } else {
        format!("{label} {ticker} ({isin})")
    };
    let external_id = format!("t212:fill:{id}");
    let cash = RemoteTransaction {
        account_ref: cash_ref.to_string(),
        external_id: external_id.clone(),
        booking_date: date.clone(),
        value_date: date.clone(),
        amount_cents: amount,
        currency: currency.clone(),
        counterparty: name.clone(),
        purpose,
        booking_text: label.to_string(),
        ..Default::default()
    };
    let security = RemoteSecurityTransaction {
        account_ref: depot_ref.to_string(),
        external_id,
        cash_external_id: format!("t212:fill:{id}"),
        transaction: SecurityTransaction {
            booking_date: date,
            isin,
            name,
            direction,
            quantity,
            price_cents: if quantity > 0.0 {
                (gross as f64 / quantity).round() as i64
            } else {
                0
            },
            currency,
            value_cents: gross,
            fees_cents: fees,
            taxes_cents: taxes,
            booking_text: label.to_string(),
            ..Default::default()
        },
    };
    Some((cash, security))
}

fn account_currency_of(primary: &Value, secondary: &Value, fallback: &str) -> String {
    let c = currency_or(primary, "");
    if c.is_empty() {
        currency_or(secondary, fallback)
    } else {
        c
    }
}

/// Charges of a Trading 212 order fill that are fees and not taxes.
const FEE_NAMES: &[&str] = &[
    "COMMISSION_TURNOVER",
    "CURRENCY_CONVERSION_FEE",
    "FINRA_FEE",
    "TRANSACTION_FEE",
];

/// Fees and taxes of a fill, only when they are in the fill's currency (a
/// currency mix is not converted here: charges outside the fill currency are
/// excluded from the account-currency totals). Charges named as a fee are fees,
/// the remaining charges are taxes.
fn fees_and_taxes(taxes: &Value, fill_currency: &str) -> (i64, i64) {
    let Some(items) = taxes.as_array() else {
        return (0, 0);
    };
    let mut fees = 0i64;
    let mut tax_cents = 0i64;
    for t in items {
        let c = str_of(&t["currency"]).to_ascii_uppercase();
        if !c.is_empty() && !c.eq_ignore_ascii_case(fill_currency) {
            continue;
        }
        let amount = cents(&t["quantity"]).unwrap_or(0);
        let name = str_of(&t["name"]).to_ascii_uppercase();
        if FEE_NAMES.iter().any(|f| *f == name) {
            fees += amount;
        } else {
            tax_cents += amount;
        }
    }
    (fees, tax_cents)
}

/// A dividend: its cash booking and its securities transaction.
fn map_dividend(
    cash_ref: &str,
    depot_ref: &str,
    item: &Value,
    account_currency: &str,
    names: &std::collections::HashMap<String, String>,
) -> Option<(RemoteTransaction, RemoteSecurityTransaction)> {
    let date = dividend_date(item);
    if date.is_empty() {
        return None;
    }
    let reference = id_of(&item["reference"]);
    let amount = cents(&item["amount"]).unwrap_or(0);
    // A stock dividend pays no cash: nothing to book on the cash account.
    if amount == 0 {
        return None;
    }
    let ticker = str_of(&item["ticker"]);
    let instrument = &item["instrument"];
    let isin = str_of(&instrument["isin"]);
    let name = {
        let n = str_of(&instrument["name"]);
        if n.is_empty() {
            names.get(&isin).cloned().unwrap_or_default()
        } else {
            n
        }
    };
    let id = if reference.is_empty() {
        format!("{date}:{ticker}:{amount}")
    } else {
        reference
    };
    let external_id = format!("t212:div:{id}");
    let label = tr("Dividende");
    let purpose = if ticker.is_empty() {
        label.to_string()
    } else {
        format!("{label} {ticker}")
    };
    let currency = currency_or(&item["currency"], account_currency);
    let quantity = f64_of(&item["quantity"]).abs();
    let cash = RemoteTransaction {
        account_ref: cash_ref.to_string(),
        external_id: external_id.clone(),
        booking_date: date.clone(),
        value_date: date.clone(),
        amount_cents: amount,
        currency: currency.clone(),
        counterparty: name.clone(),
        purpose,
        booking_text: label.to_string(),
        ..Default::default()
    };
    let security = RemoteSecurityTransaction {
        account_ref: depot_ref.to_string(),
        external_id: external_id.clone(),
        cash_external_id: external_id,
        transaction: SecurityTransaction {
            booking_date: date,
            isin,
            name,
            direction: SecurityDirection::Dividend,
            quantity,
            price_cents: if quantity > 0.0 {
                (amount.unsigned_abs() as f64 / quantity).round() as i64
            } else {
                0
            },
            currency,
            value_cents: amount.unsigned_abs() as i64,
            booking_text: str_of(&item["type"]),
            ..Default::default()
        },
    };
    Some((cash, security))
}

/// A deposit, withdrawal, fee, transfer or interest payment on the cash account.
fn map_cash_transaction(
    cash_ref: &str,
    item: &Value,
    account_currency: &str,
) -> Option<RemoteTransaction> {
    let date = transaction_date(item);
    if date.is_empty() {
        return None;
    }
    let kind = str_of(&item["type"]).to_ascii_uppercase();
    let amount = cents(&item["amount"]).unwrap_or(0);
    // The API reports the amount unsigned for some types; the type decides.
    let (amount, label) = match kind.as_str() {
        "DEPOSIT" => (amount.abs(), tr("Einzahlung")),
        "WITHDRAW" => (-amount.abs(), tr("Auszahlung")),
        "FEE" => (-amount.abs(), tr("Gebühr")),
        "TRANSFER" => (amount, tr("Übertrag")),
        "INTEREST_ON_FREE_CASH" => (amount.abs(), tr("Zinsen auf freies Guthaben")),
        "LENDING_INTEREST" => (amount.abs(), tr("Zinsen aus Wertpapierleihe")),
        _ => (amount, tr("Umbuchung")),
    };
    let reference = id_of(&item["reference"]);
    let id = if reference.is_empty() {
        format!("{date}:{kind}:{amount}")
    } else {
        reference
    };
    let currency = account_currency_of(&item["currency"], &Value::Null, account_currency);
    Some(RemoteTransaction {
        account_ref: cash_ref.to_string(),
        external_id: format!("t212:tx:{id}"),
        booking_date: date.clone(),
        value_date: date,
        amount_cents: amount,
        currency,
        counterparty: "Trading 212".into(),
        purpose: label.to_string(),
        booking_text: label.to_string(),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::SecretString;
    use reqwest::header::HeaderMap;
    use serde_json::json;

    fn limit_headers(remaining: i64, reset: Option<i64>) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(
            "x-ratelimit-remaining",
            remaining.to_string().parse().unwrap(),
        );
        if let Some(reset) = reset {
            h.insert("x-ratelimit-reset", reset.to_string().parse().unwrap());
        }
        h
    }

    #[test]
    fn rate_limit_waits_for_the_reset_second() {
        let h = limit_headers(0, Some(950));
        assert_eq!(rate_limit_wait(&h, 900), Some(951));
    }

    #[test]
    fn rate_limit_leaves_running_windows_alone() {
        let h = limit_headers(3, Some(1_000));
        assert_eq!(rate_limit_wait(&h, 900), None);
    }

    #[test]
    fn rate_limit_falls_back_to_a_full_window() {
        let h = limit_headers(0, None);
        assert_eq!(rate_limit_wait(&h, 900), Some(961));
        // A reset in the past (a lagging clock) is the same as none.
        let h = limit_headers(0, Some(800));
        assert_eq!(rate_limit_wait(&h, 900), Some(961));
    }

    #[test]
    fn rate_limit_caps_a_server_clock_far_ahead() {
        let h = limit_headers(0, Some(99_999));
        assert_eq!(rate_limit_wait(&h, 900), Some(990));
    }

    #[test]
    fn order_becomes_linked_cash_and_securities_transactions() {
        let item = json!({
            "order": {
                "id": 42,
                "side": "BUY",
                "status": "FILLED",
                "createdAt": "2026-11-10T12:48:01.000Z",
                "currency": "EUR",
                "instrument": {
                    "ticker": "AAPL_US_EQ",
                    "isin": "US0378331005",
                    "name": "Apple Inc.",
                    "currency": "USD"
                }
            },
            "fill": {
                "id": 7,
                "filledAt": "2026-11-10T12:48:02.000Z",
                "type": "TRADE",
                "quantity": 2.5,
                "price": 200.0,
                "walletImpact": {
                    "currency": "EUR",
                    "fxRate": 1.0,
                    "netValue": -500.0,
                    "taxes": [{"name": "TRANSACTION_FEE", "quantity": 1.0, "currency": "EUR"}]
                }
            }
        });
        let (cash, security) = map_order(
            "t212:cash:1",
            "t212:depot:1",
            &item,
            "EUR",
            &Default::default(),
        )
        .expect("mapped");
        assert_eq!(cash.amount_cents, -500_00);
        assert_eq!(cash.external_id, "t212:fill:7");
        assert_eq!(security.cash_external_id, cash.external_id);
        assert_eq!(security.transaction.direction, SecurityDirection::Buy);
        assert_eq!(security.transaction.quantity, 2.5);
        assert_eq!(security.transaction.value_cents, 500_00);
        // TRANSACTION_FEE is a fee, not a tax: the split must follow the charge name.
        assert_eq!(security.transaction.fees_cents, 1_00);
        assert_eq!(security.transaction.taxes_cents, 0);
        assert_eq!(security.transaction.booking_date, "2026-11-10");
    }

    #[test]
    fn sell_is_a_positive_cash_booking_even_if_the_answer_says_otherwise() {
        let item = json!({
            "order": {
                "id": 43,
                "side": "SELL",
                "status": "FILLED",
                "instrument": {"ticker": "MSFT_US_EQ", "isin": "US5949181045", "name": "Microsoft"}
            },
            "fill": {
                "id": 8,
                "filledAt": "2026-11-11T09:00:00Z",
                "type": "TRADE",
                "quantity": -1.0,
                "walletImpact": {"currency": "EUR", "netValue": -100.0}
            }
        });
        let (cash, security) =
            map_order("c", "d", &item, "EUR", &Default::default()).expect("mapped");
        assert_eq!(cash.amount_cents, 100_00);
        assert_eq!(security.transaction.direction, SecurityDirection::Sell);
        assert_eq!(security.transaction.quantity, 1.0);
    }

    #[test]
    fn trade_value_is_gross_in_the_account_currency() {
        let item = json!({
            "order": {
                "id": 45,
                "side": "BUY",
                "status": "FILLED",
                "instrument": {
                    "ticker": "AAPL_US_EQ",
                    "isin": "US0378331005",
                    "name": "Apple Inc.",
                    "currency": "USD"
                }
            },
            "fill": {
                "id": 10,
                "filledAt": "2026-11-12T09:00:00Z",
                "type": "TRADE",
                "quantity": 2.0,
                "price": 100.0,
                "walletImpact": {
                    "currency": "EUR",
                    "fxRate": 0.9,
                    "netValue": -181.0,
                    "taxes": [{"name": "TRANSACTION_FEE", "quantity": 1.0, "currency": "EUR"}]
                }
            }
        });
        let (cash, security) =
            map_order("c", "d", &item, "EUR", &Default::default()).expect("mapped");
        assert_eq!(cash.amount_cents, -181_00);
        assert_eq!(security.transaction.value_cents, 180_00);
        assert_eq!(security.transaction.price_cents, 90_00);
        assert_eq!(security.transaction.fees_cents, 1_00);
        assert_eq!(security.transaction.taxes_cents, 0);
    }

    #[test]
    fn non_trade_fill_is_not_a_buy_or_sell() {
        let item = json!({
            "order": {"id": 44, "side": "BUY", "status": "FILLED"},
            "fill": {"id": 9, "type": "STOCK_SPLIT", "quantity": 10.0, "filledAt": "2026-11-11T09:00:00Z"}
        });
        assert!(map_order("c", "d", &item, "EUR", &Default::default()).is_none());
    }

    #[test]
    fn cancelled_order_with_executed_trade_fill_is_kept() {
        let item = json!({
            "order": {
                "id": 46,
                "side": "BUY",
                "status": "CANCELLED",
                "createdAt": "2026-11-10T12:48:01.000Z",
                "currency": "EUR",
                "instrument": {"ticker": "AAPL_US_EQ", "isin": "US0378331005", "name": "Apple Inc.", "currency": "USD"}
            },
            "fill": {
                "id": 11,
                "filledAt": "2026-11-10T12:48:02.000Z",
                "type": "TRADE",
                "quantity": 1.0,
                "price": 200.0,
                "walletImpact": {"currency": "EUR", "fxRate": 1.0, "netValue": -200.0}
            }
        });
        let (cash, security) =
            map_order("c", "d", &item, "EUR", &Default::default()).expect("mapped");
        assert_eq!(security.transaction.direction, SecurityDirection::Buy);
        assert_eq!(security.transaction.quantity, 1.0);
        assert_eq!(cash.external_id, "t212:fill:11");
    }

    #[test]
    fn date_only_values_are_validated_against_the_calendar() {
        assert_eq!(local_date(&json!("2026-11-10")), "2026-11-10");
        assert_eq!(local_date(&json!("2024-02-29")), "2024-02-29");
        assert_eq!(local_date(&json!("2026-02-30")), "");
        assert_eq!(local_date(&json!("2026-13-01")), "");
    }

    #[test]
    fn dividend_creates_a_cash_booking_and_an_activity() {
        let item = json!({
            "reference": "div-1",
            "ticker": "AAPL_US_EQ",
            "paidOn": "2026-11-12T00:00:00Z",
            "amount": 12.34,
            "currency": "EUR",
            "quantity": 10.0,
            "type": "ORDINARY",
            "instrument": {"isin": "US0378331005", "name": "Apple Inc."}
        });
        let (cash, security) =
            map_dividend("c", "d", &item, "EUR", &Default::default()).expect("mapped");
        assert_eq!(cash.amount_cents, 12_34);
        assert_eq!(security.transaction.direction, SecurityDirection::Dividend);
        assert_eq!(security.transaction.value_cents, 12_34);
        assert_eq!(security.cash_external_id, cash.external_id);
    }

    #[test]
    fn dividend_without_cash_is_skipped() {
        let item = json!({
            "reference": "div-2",
            "ticker": "AAPL_US_EQ",
            "paidOn": "2026-11-12T00:00:00Z",
            "amount": 0.0,
            "currency": "EUR",
            "quantity": 10.0,
            "type": "DEMERGER",
            "instrument": {"isin": "US0378331005", "name": "Apple Inc."}
        });
        assert!(map_dividend("c", "d", &item, "EUR", &Default::default()).is_none());
    }

    #[test]
    fn cash_transaction_sign_follows_its_type() {
        let item = json!({
            "reference": "tx-1",
            "dateTime": "2026-11-13T10:00:00Z",
            "type": "WITHDRAW",
            "amount": 200.0,
            "currency": "EUR"
        });
        let t = map_cash_transaction("c", &item, "EUR").expect("mapped");
        assert_eq!(t.amount_cents, -200_00);
        assert_eq!(t.external_id, "t212:tx:tx-1");
    }

    #[test]
    fn holdings_use_the_account_currency_and_keep_native_prices() {
        let p = json!({
            "quantity": 10.0,
            "averagePricePaid": 100.0,
            "currentPrice": 110.0,
            "instrument": {"isin": "US0378331005", "name": "Apple Inc.", "ticker": "AAPL_US_EQ", "currency": "USD"},
            "walletImpact": {"currency": "EUR", "currentValue": 1000.0, "totalCost": 900.0, "unrealizedProfitLoss": 100.0}
        });
        let h = map_holding("d", &p, "EUR").expect("mapped").holding;
        assert_eq!(h.value_cents, 1000_00);
        assert_eq!(h.current_price_cents, 100_00);
        assert_eq!(h.purchase_price_cents, 90_00);
        assert_eq!(h.currency, "USD");
        assert_eq!(h.native_price_cents, Some(110_00));
        assert_eq!(h.native_value_cents, Some(1100_00));
        assert_eq!(h.profit_loss_purchase_cents, Some(100_00));
    }

    #[test]
    fn next_path_must_stay_on_the_api() {
        assert_eq!(
            next_path("/api/v0/equity/history/orders?limit=2&cursor=1").as_deref(),
            Some("/api/v0/equity/history/orders?limit=2&cursor=1")
        );
        assert!(next_path("https://evil.example/api/v0/x").is_none());
        assert!(next_path("/other").is_none());
    }

    #[tokio::test]
    async fn begin_requires_both_credentials() {
        let mut c = Trading212Connector::new();
        let ctx = ConnectContext {
            login_name: " ".into(),
            secret: SecretString::new("x".into()),
            ..Default::default()
        };
        assert!(matches!(
            c.begin(&ctx).await,
            Err(CoreError::Authentication { .. })
        ));
    }
}
