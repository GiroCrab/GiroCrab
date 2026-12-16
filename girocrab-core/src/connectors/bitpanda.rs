//! Bitpanda: depot positions (crypto, stocks/ETFs, metals) and fiat wallets
//! with their bookings via the official Bitpanda Public API
//! (<https://docs.public.bitpanda.com>). Authentication is an API key with the
//! reading scopes `balance`, `transaction` and `trading` in the header
//! `x-api-key`: no login form, no second factor.
//!
//!  GET /v1/portfolio            -> data[]: positions (`asset_id`, `balance` = quantity,
//!                                  `currency_balance` = market value in EUR,
//!                                  `average_buy_price`, `total_return`) and fiat wallets
//!                                  (`currency_id` without `asset_id`, `balance`)
//!  GET /v1/assets?id=a,b        -> data[]: `id`, `name`, `symbol`, `isin` (securities only),
//!                                  `type`, `group`
//!  GET /v1/currencies           -> data[]: fiat currencies `id`, `symbol`
//!  GET /v1/operations?currency_id=…&page_size=100[&cursor=…]
//!                               -> data[]: `operation_id`, `operation_type`, `transactions[]`,
//!                                  newest first; `has_next_page`, `next_cursor`
//!
//! A transaction of an operation carries `asset_id` or `currency_id`, `flow`
//! (INCOMING / OUTGOING), `asset_amount` (always positive), `fee_amount`,
//! `credited_at` (UTC), `status` and `asset_balance_after`. Only the status
//! `BOOKED_BALANCE_CHANGED` changed the balance: cancelled, rejected and refunded
//! transactions are left out. Bookings of a fiat wallet are
//! the net of its transactions per operation over all wallets (Fusion moves
//! money to `advanced-trading` and back: reserve and release net to zero and
//! are left out). Transactions with `asset_balance_after` "-1" are duplicates
//! of real deposits from Bitpanda's legacy system: with them the bookings do
//! not add up to the balance, so they are skipped.
//! Only `https://api.public.bitpanda.com` receives the key. The API allows 50
//! reading requests per second; a 429 is waited out (`Retry-After`) and retried.

use std::collections::HashMap;

use async_trait::async_trait;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::Value;

use super::{
    BankConnector, CancelFlag, ChallengeResponse, ConnectContext, FetchResult, Phase,
    RemoteAccount, RemoteHolding, RemoteTransaction,
};
use crate::asset_classification::{AssetClass, ClassificationValues};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::{AccountKind, Holding};
use crate::money::{cents_rounded, loose_decimal};
use crate::secret::SecretString;

const BASE: &str = "https://api.public.bitpanda.com/v1";
/// The depot with every asset position of a login.
pub(crate) const DEPOT_REF: &str = "bitpanda:depot";
/// Fiat wallets: `bitpanda:fiat:<ISO code>`.
pub(crate) const FIAT_PREFIX: &str = "bitpanda:fiat:";
/// Counterparty of every booking, as other programs imported them.
const COUNTERPARTY: &str = "Bitpanda";
/// Largest page the API accepts (more: `400 page_size.invalid`).
const PAGE_SIZE: &str = "100";
/// Asset ids per `/assets` request, keeps the address short.
const ASSET_CHUNK: usize = 50;
/// Stop after this many pages (20 000 operations) instead of looping forever.
const MAX_PAGES: usize = 200;
/// Tries per request while the API answers 429.
const RATE_LIMIT_TRIES: u32 = 4;
/// Longest wait for one retry, whatever `Retry-After` says.
const RATE_LIMIT_WAIT_CAP: u64 = 10;
/// The only transaction status that changed a balance.
const BOOKED: &str = "BOOKED_BALANCE_CHANGED";
/// The fiat wallet that is always listed, even when empty.
const HOME_CURRENCY: &str = "EUR";

fn unexpected(status: u16) -> CoreError {
    CoreError::protocol(trf(
        "Bitpanda: Unerwartete Antwort der API (HTTP {0}).",
        &[&status],
    ))
}

fn incomplete() -> CoreError {
    CoreError::protocol(tr(
        "Bitpanda: Unvollständige Daten in der Antwort. Es wurden keine Daten übernommen.",
    ))
}

// ------------------------------------------------------------------ parsing

/// An amount object `{"value": "1.23"}` or a plain decimal string / number.
fn decimal(v: &Value) -> Option<Decimal> {
    match v {
        Value::Object(o) => o.get("value").and_then(decimal),
        Value::String(s) if !s.trim().is_empty() => loose_decimal(s.trim()),
        Value::Number(n) => loose_decimal(&n.to_string()),
        _ => None,
    }
}

/// An optional amount: missing or null is zero, anything else must be a number.
fn optional_decimal(v: &Value) -> Option<Decimal> {
    if v.is_null() || v.get("value").is_some_and(Value::is_null) {
        Some(Decimal::ZERO)
    } else {
        decimal(v)
    }
}

fn text(v: &Value) -> &str {
    v.as_str().map(str::trim).unwrap_or_default()
}

/// `data` of an answer as a list.
fn items(v: &Value) -> CoreResult<&Vec<Value>> {
    v["data"].as_array().ok_or_else(|| unexpected(200))
}

#[derive(Debug, Clone, PartialEq)]
struct Position {
    asset_id: String,
    quantity: Decimal,
    value: Decimal,
    average_price: Decimal,
    total_return: Option<Decimal>,
}

#[derive(Debug, Default, PartialEq)]
struct Portfolio {
    positions: Vec<Position>,
    /// `(currency id, balance)` of every fiat wallet.
    fiats: Vec<(String, Decimal)>,
}

/// `/portfolio`; positions with a quantity of zero are left out.
fn parse_portfolio(v: &Value) -> CoreResult<Portfolio> {
    let mut out = Portfolio::default();
    for e in items(v)? {
        let asset_id = text(&e["asset_id"]);
        let currency_id = text(&e["currency_id"]);
        let balance = decimal(&e["balance"]).ok_or_else(incomplete)?;
        if !asset_id.is_empty() {
            if balance.is_zero() {
                continue;
            }
            out.positions.push(Position {
                asset_id: asset_id.into(),
                quantity: balance,
                value: decimal(&e["currency_balance"]).ok_or_else(incomplete)?,
                average_price: optional_decimal(&e["average_buy_price"]).ok_or_else(incomplete)?,
                total_return: decimal(&e["total_return"]),
            });
        } else if !currency_id.is_empty() {
            out.fiats.push((currency_id.into(), balance));
        } else {
            return Err(incomplete());
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Asset {
    name: String,
    symbol: String,
    isin: String,
    /// `type` and `group` of the API, lower case ("cryptocoin", "crypto", "metal", …).
    kind: String,
}

impl Asset {
    /// The API names coins "cryptocoin" or "crypto" in `type` or `group`.
    fn is_crypto(&self) -> bool {
        self.kind.contains("crypto")
    }

    fn is_metal(&self) -> bool {
        self.kind.contains("metal")
    }
}

/// Seconds to wait before the retry of a 429: `Retry-After`, at least one and at
/// most [`RATE_LIMIT_WAIT_CAP`]; one second when the header is missing or no number.
fn retry_wait(retry_after: Option<&str>) -> u64 {
    retry_after
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(1)
        .clamp(1, RATE_LIMIT_WAIT_CAP)
}

fn parse_asset(a: &Value) -> Option<(String, Asset)> {
    let id = text(&a["id"]);
    if id.is_empty() {
        return None;
    }
    Some((
        id.into(),
        Asset {
            name: text(&a["name"]).into(),
            symbol: text(&a["symbol"]).into(),
            isin: text(&a["isin"]).into(),
            kind: format!("{} {}", text(&a["type"]), text(&a["group"])).to_lowercase(),
        },
    ))
}

/// Whether `/assets` named every position of the depot.
fn depot_identified(portfolio: &Portfolio, assets: &HashMap<String, Asset>) -> bool {
    portfolio
        .positions
        .iter()
        .all(|p| assets.contains_key(&p.asset_id))
}

/// The fiat wallets of a fetch as `(currency id, ISO code, balance)`: the home
/// currency always, another one while it holds money or while GiroCrab has its
/// account (`known`), so that the last withdrawal and the balance of zero of an
/// emptied wallet still arrive. Home currency first, then by ISO code.
fn wallets(
    currencies: &HashMap<String, String>,
    portfolio: &Portfolio,
    known: impl Fn(&str) -> bool,
) -> Vec<(String, String, Decimal)> {
    let mut out: Vec<(String, String, Decimal)> = Vec::new();
    for (id, symbol) in currencies {
        let balance = portfolio
            .fiats
            .iter()
            .find(|(c, _)| c == id)
            .map(|(_, b)| *b);
        if symbol == HOME_CURRENCY
            || balance.is_some_and(|b| !b.is_zero())
            || known(&format!("{FIAT_PREFIX}{symbol}"))
        {
            out.push((id.clone(), symbol.clone(), balance.unwrap_or_default()));
        }
    }
    out.sort_by(|a, b| (a.1 != HOME_CURRENCY, &a.1).cmp(&(b.1 != HOME_CURRENCY, &b.1)));
    out
}

/// The warning for a wallet the API did not answer for (network, 5xx, a rate
/// limit that outlasted the retries): only this wallet is left out of the
/// fetch. Every other error (key refused, cancelled, incomplete data) rejects
/// the whole fetch.
fn wallet_warning(symbol: &str, e: CoreError) -> CoreResult<String> {
    match e {
        CoreError::Network { .. } => Ok(trf(
            "Bitpanda: Das Guthaben {0} konnte nicht abgerufen werden ({1}). Der gespeicherte Stand bleibt.",
            &[&symbol, &e],
        )),
        e => Err(e),
    }
}

/// The cursor of the next page, `None` on the last one. The API documents
/// `has_next_page` (false on the last page) and leaves `next_cursor` out there.
/// A list that announces another page without a cursor, or whose
/// `has_next_page` is no boolean, is incomplete. Without `has_next_page` the
/// cursor decides: not every list is known to send the field.
fn next_cursor(v: &Value) -> CoreResult<Option<String>> {
    let next = text(&v["next_cursor"]);
    match &v["has_next_page"] {
        Value::Bool(false) => Ok(None),
        Value::Bool(true) | Value::Null if !next.is_empty() => Ok(Some(next.to_string())),
        Value::Null => Ok(None),
        _ => Err(incomplete()),
    }
}

/// The depot as one account with one holding per position. Values come in
/// EUR from `/portfolio`; the price is derived from them, so the depot value
/// matches the Bitpanda app to the cent.
fn depot(
    portfolio: &Portfolio,
    assets: &HashMap<String, Asset>,
    out: &mut FetchResult,
) -> CoreResult<()> {
    let mut total = 0i64;
    for p in &portfolio.positions {
        // callers check `depot_identified` first: a position without its asset
        // would replace an identified holding by a nameless one
        let asset = assets.get(&p.asset_id).ok_or_else(incomplete)?;
        let value_cents = cents_rounded(p.value).ok_or_else(incomplete)?;
        total += value_cents;
        let crypto = asset.is_crypto();
        let price = p
            .value
            .checked_div(p.quantity)
            .and_then(cents_rounded)
            .unwrap_or_default();
        let purchase_price = cents_rounded(p.average_price).unwrap_or_default();
        let name = match (asset.name.is_empty(), asset.symbol.is_empty()) {
            (false, _) => asset.name.clone(),
            (true, false) => asset.symbol.clone(),
            (true, true) => p.asset_id.clone(),
        };
        let invested = (p.average_price * p.quantity).to_f64().unwrap_or_default();
        let profit = (purchase_price > 0)
            .then_some(p.total_return)
            .flatten()
            .and_then(cents_rounded);
        out.holdings.push(RemoteHolding {
            classification: ClassificationValues {
                asset_class: if crypto {
                    Some(AssetClass::Crypto)
                } else if asset.is_metal() {
                    Some(AssetClass::Commodity)
                } else {
                    None
                },
                instrument: None,
            },
            // coins held by Bitpanda for the customer, no fund or certificate
            direct_crypto: crypto,
            account_ref: DEPOT_REF.into(),
            holding: Holding {
                isin: asset.isin.clone(),
                // the ticker lets GiroCrab recognise the coin; a stock symbol is no WKN
                wkn: if crypto {
                    asset.symbol.clone()
                } else {
                    String::new()
                },
                name,
                quantity: p.quantity.to_f64().unwrap_or_default(),
                current_price_cents: price,
                purchase_price_cents: purchase_price,
                value_cents,
                profit_loss_purchase_cents: profit,
                profit_loss_purchase_rel: profit
                    .filter(|_| invested > 0.0)
                    .map(|c| (c as f64 / 100.0) / invested * 100.0),
                ..Default::default()
            },
        });
    }
    out.accounts.push(RemoteAccount {
        external_ref: DEPOT_REF.into(),
        name: "Bitpanda Depot".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: HOME_CURRENCY.into(),
        kind: AccountKind::Brokerage,
        balance_cents: total,
        balance_date: super::today(),
    });
    // an empty depot is a complete inventory too
    out.holdings_fetched.push(DEPOT_REF.into());
    out.balances_reported.push(DEPOT_REF.into());
    Ok(())
}

/// Readable kind of an operation; unknown types keep their API name.
fn label(operation_type: &str) -> String {
    match operation_type {
        "deposit" => tr("Einzahlung").into(),
        "withdrawal" => tr("Auszahlung").into(),
        "buy" => tr("Kauf").into(),
        "sell" => tr("Verkauf").into(),
        "dividend" => tr("Dividende").into(),
        "advanced_trading_buy" => tr("Kauf (Fusion)").into(),
        "advanced_trading_sell" => tr("Verkauf (Fusion)").into(),
        "trading_premium" => tr("Trading-Prämie").into(),
        "savings_plan" => tr("Sparplan").into(),
        "card_payment" => tr("Kartenzahlung").into(),
        "fee" => tr("Gebühr").into(),
        other => other.to_string(),
    }
}

/// Two decimals as the bookings imported from MoneyMoney show them ("97634.15").
fn two_places(d: Decimal) -> String {
    format!(
        "{:.2}",
        d.round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero)
    )
}

/// "Kauf 0.00504485 BTC zu 97634.15 EUR, Gebühr 4.98 EUR": quantity and symbol
/// from the asset side, rate and fee from the `trade` of the fiat side (the
/// asset side names the same EUR fee, but labelled with the asset id).
fn trade_purpose(op: &Value, label: &str, fiat: &str, assets: &HashMap<String, Asset>) -> String {
    let txs = op["transactions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let Some(asset_tx) = txs.iter().find(|t| !text(&t["asset_id"]).is_empty()) else {
        return label.to_string();
    };
    let symbol = assets
        .get(text(&asset_tx["asset_id"]))
        .map(|a| a.symbol.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("?");
    let quantity = match &asset_tx["asset_amount"]["value"] {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => "?".into(),
    };
    let mut purpose = format!("{label} {quantity} {symbol}");
    let trade = txs
        .iter()
        .find(|t| text(&t["asset_id"]).is_empty() && t["trade"].is_object())
        .map(|t| &t["trade"]);
    if let Some(trade) = trade {
        if let Some(rate) = decimal(&trade["rate"]) {
            purpose = trf("{0} zu {1} {2}", &[&purpose, &two_places(rate), &fiat]);
        }
        if let Some(fee) = decimal(&trade["fee"]).filter(|f| *f > Decimal::ZERO) {
            purpose = trf("{0}, Gebühr {1} {2}", &[&purpose, &two_places(fee), &fiat]);
        }
    }
    purpose
}

/// UTC timestamp ("2026-10-30T17:35:21.248Z") -> booking day in the local time zone.
fn local_day(credited_at: &str) -> Option<String> {
    let ts: jiff::Timestamp = credited_at.trim().parse().ok()?;
    Some(crate::dates::iso(crate::dates::local_date(ts)))
}

/// The booking of one operation on the fiat wallet `currency_id`: `Ok(None)`
/// when the wallet's transactions net to zero (Fusion reserve / release) or
/// when the operation has none (only legacy duplicates).
fn booking(
    op: &Value,
    currency_id: &str,
    fiat: &str,
    assets: &HashMap<String, Asset>,
) -> CoreResult<Option<RemoteTransaction>> {
    let id = text(&op["operation_id"]);
    let txs = op["transactions"].as_array().ok_or_else(incomplete)?;
    if id.is_empty() {
        return Err(incomplete());
    }
    let mut net = Decimal::ZERO;
    let mut fee = Decimal::ZERO;
    let mut day: Option<String> = None;
    for t in txs {
        if text(&t["currency_id"]) != currency_id || !text(&t["asset_id"]).is_empty() {
            continue;
        }
        // a transaction without a status is an old answer of the API: booked
        let status = text(&t["status"]);
        if !status.is_empty() && status != BOOKED {
            continue;
        }
        if t["asset_balance_after"]["value"].as_str().map(str::trim) == Some("-1") {
            continue;
        }
        let amount = decimal(&t["asset_amount"]).ok_or_else(incomplete)?;
        net += match text(&t["flow"]) {
            "INCOMING" => amount,
            "OUTGOING" => -amount,
            _ => return Err(incomplete()),
        };
        fee += optional_decimal(&t["fee_amount"]).ok_or_else(incomplete)?;
        if day.is_none() {
            day = Some(local_day(text(&t["credited_at"])).ok_or_else(incomplete)?);
        }
    }
    let Some(day) = day else { return Ok(None) };
    let amount_cents = cents_rounded(net).ok_or_else(incomplete)?;
    if amount_cents == 0 {
        return Ok(None);
    }
    let operation_type = text(&op["operation_type"]);
    let booking_text = label(operation_type);
    let mut purpose = if operation_type.contains("buy") || operation_type.contains("sell") {
        trade_purpose(op, &booking_text, fiat, assets)
    } else {
        booking_text.clone()
    };
    if fee > Decimal::ZERO {
        purpose = trf("{0} (Gebühr {1} {2})", &[&purpose, &two_places(fee), &fiat]);
    }
    Ok(Some(RemoteTransaction {
        account_ref: format!("{FIAT_PREFIX}{fiat}"),
        external_id: format!("bitpanda:{id}"),
        booking_date: day.clone(),
        value_date: day,
        amount_cents,
        currency: fiat.into(),
        counterparty: COUNTERPARTY.into(),
        purpose,
        booking_text,
        ..Default::default()
    }))
}

/// Asset ids an operation names, to look up their symbols.
fn asset_ids(ops: &[Value]) -> impl Iterator<Item = &str> {
    ops.iter()
        .filter_map(|op| op["transactions"].as_array())
        .flatten()
        .map(|t| text(&t["asset_id"]))
        .filter(|id| !id.is_empty())
}

// ------------------------------------------------------------------ connector

#[derive(Default)]
pub struct BitpandaConnector {
    client: Option<reqwest::Client>,
    key: SecretString,
    portfolio: Option<Value>,
}

impl BitpandaConnector {
    pub fn new() -> Self {
        Self::default()
    }

    /// One GET; nothing is sent once the user cancelled the sync, not even the
    /// retry after a rate limit.
    async fn get(
        &self,
        cancelled: &CancelFlag,
        path: &str,
        query: &[(&str, &str)],
    ) -> CoreResult<Value> {
        let client = self.client.as_ref().ok_or(CoreError::SessionClosed)?;
        let mut tries = 0;
        let resp = loop {
            if cancelled.is_set() {
                return Err(CoreError::SessionClosed);
            }
            let resp = client
                .get(format!("{BASE}{path}"))
                .query(query)
                .header("x-api-key", self.key.expose())
                .header("Accept", "application/json")
                .send()
                .await?;
            tries += 1;
            if resp.status().as_u16() != 429 || tries >= RATE_LIMIT_TRIES {
                break resp;
            }
            let wait = retry_wait(
                resp.headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|h| h.to_str().ok()),
            );
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        };
        let status = resp.status().as_u16();
        let v = super::read_json_or_null(resp).await;
        match status {
            401 | 403 => Err(CoreError::Authentication {
                message: tr("Bitpanda: API-Schlüssel ungültig, abgelaufen oder ohne die Bereiche „balance“, „transaction“ und „trading“. Bitte bei Bitpanda unter Kontoeinstellungen → API-Schlüssel prüfen oder neu anlegen.").into(),
            }),
            429 | 500..=599 => Err(CoreError::Network {
                message: trf(
                    "Bitpanda: Die API antwortet nicht (HTTP {0}). Bitte später erneut versuchen.",
                    &[&status],
                ),
            }),
            200..=299 if v["data"].is_array() => Ok(v),
            _ => Err(unexpected(status)),
        }
    }

    /// Every page of a cursor-paginated list.
    async fn all_pages(
        &self,
        cancelled: &CancelFlag,
        path: &str,
        query: &[(&str, &str)],
    ) -> CoreResult<Vec<Value>> {
        let mut out = Vec::new();
        let mut cursor = String::new();
        for _ in 0..MAX_PAGES {
            let mut q = query.to_vec();
            q.push(("page_size", PAGE_SIZE));
            if !cursor.is_empty() {
                q.push(("cursor", cursor.as_str()));
            }
            let v = self.get(cancelled, path, &q).await?;
            let page = items(&v)?;
            out.extend(page.iter().cloned());
            match next_cursor(&v)? {
                Some(next) => cursor = next,
                None => return Ok(out),
            }
        }
        Err(CoreError::protocol(tr(
            "Bitpanda: Die Liste wurde nicht vollständig geliefert. Bitte den Abruf erneut starten.",
        )))
    }

    async fn assets(
        &self,
        cancelled: &CancelFlag,
        ids: Vec<&str>,
    ) -> CoreResult<HashMap<String, Asset>> {
        let mut ids: Vec<&str> = ids;
        ids.sort_unstable();
        ids.dedup();
        let mut out = HashMap::new();
        for chunk in ids.chunks(ASSET_CHUNK) {
            let joined = chunk.join(",");
            for a in self
                .all_pages(cancelled, "/assets", &[("id", joined.as_str())])
                .await?
            {
                out.extend(parse_asset(&a));
            }
        }
        Ok(out)
    }
}

#[async_trait]
impl BankConnector for BitpandaConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        let key = ctx.secret.expose().trim();
        if key.is_empty() {
            return Err(CoreError::Authentication {
                message: tr("Bitpanda: API-Schlüssel erforderlich.").into(),
            });
        }
        self.key = SecretString::new(key.to_string());
        self.client = Some(
            super::client_builder(std::time::Duration::from_secs(60))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        );
        // checks the key; the answer is the first part of the fetch
        self.portfolio = Some(self.get(&ctx.cancelled, "/portfolio", &[]).await?);
        Ok(Phase::Ready)
    }

    async fn respond(&mut self, _ctx: &ConnectContext, _r: ChallengeResponse) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let cancelled = &ctx.cancelled;
        let portfolio = match self.portfolio.take() {
            Some(v) => v,
            None => self.get(cancelled, "/portfolio", &[]).await?,
        };
        let portfolio = parse_portfolio(&portfolio)?;
        let currencies: HashMap<String, String> =
            items(&self.get(cancelled, "/currencies", &[]).await?)?
                .iter()
                .map(|c| (text(&c["id"]).to_string(), text(&c["symbol"]).to_string()))
                .filter(|(id, symbol)| !id.is_empty() && !symbol.is_empty())
                .collect();

        let fiats = wallets(&currencies, &portfolio, |account_ref| {
            ctx.since_by_account.contains_key(account_ref)
        });

        let mut out = FetchResult::default();
        let mut ops_by_fiat = Vec::new();
        for (id, symbol, balance) in fiats {
            // always the whole history (a few pages): an account's start date or
            // last sync must not cut it, or the bookings stop adding up to the
            // balance – an earlier start date later never fetches what is missing
            match self
                .all_pages(cancelled, "/operations", &[("currency_id", id.as_str())])
                .await
            {
                Ok(ops) => ops_by_fiat.push((id, symbol, balance, ops)),
                // left out: its stored bookings and balance stay, the others are stored
                Err(e) => out.warnings.push(wallet_warning(&symbol, e)?),
            }
        }

        let mut ids: Vec<&str> = portfolio
            .positions
            .iter()
            .map(|p| p.asset_id.as_str())
            .collect();
        for (.., ops) in &ops_by_fiat {
            ids.extend(asset_ids(ops));
        }
        let assets = self.assets(cancelled, ids).await?;

        if depot_identified(&portfolio, &assets) {
            depot(&portfolio, &assets, &mut out)?;
        } else {
            // left out as a whole: the stored positions stay as they are
            out.warnings.push(tr(
                "Bitpanda: Zu einer Depotposition fehlen die Stammdaten. Der gespeicherte Stand des Depots bleibt.",
            ).into());
        }
        for (id, symbol, balance, ops) in &ops_by_fiat {
            let account_ref = format!("{FIAT_PREFIX}{symbol}");
            for op in ops {
                out.transactions.extend(booking(op, id, symbol, &assets)?);
            }
            out.accounts.push(RemoteAccount {
                external_ref: account_ref.clone(),
                name: format!("Bitpanda Cash ({symbol})"),
                owner: String::new(),
                iban: String::new(),
                account_number: String::new(),
                currency: symbol.clone(),
                kind: AccountKind::Checking,
                balance_cents: cents_rounded(*balance).ok_or_else(incomplete)?,
                balance_date: super::today(),
            });
            out.balances_reported.push(account_ref);
        }
        Ok(out)
    }

    async fn finish(&mut self, _ctx: &ConnectContext) {
        self.client = None;
        self.key = SecretString::default();
        self.portfolio = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Invented entries in the shape of the API; no real data.
    const EUR: &str = "eur-id";
    const BTC: &str = "btc-id";
    const SAP: &str = "sap-id";

    fn assets() -> HashMap<String, Asset> {
        [
            json!({"id": BTC, "name": "Bitcoin", "symbol": "BTC", "type": "cryptocoin"}),
            json!({"id": SAP, "name": "SAP", "symbol": "SAP", "isin": "DE0007164600", "type": "security"}),
        ]
        .iter()
        .filter_map(parse_asset)
        .collect()
    }

    fn fiat_tx(flow: &str, amount: &str, at: &str) -> Value {
        json!({"currency_id": EUR, "wallet_owner": "shared-default", "flow": flow,
               "asset_amount": {"value": amount}, "fee_amount": {"value": "0"},
               "credited_at": at, "asset_balance_after": {"value": "10.00"}})
    }

    #[test]
    fn portfolio_splits_positions_and_fiat_wallets_and_drops_empty_positions() {
        let p = parse_portfolio(&json!({"data": [
            {"asset_id": BTC, "balance": {"value": "0.01733"}, "currency_balance": {"value": "1209.49"},
             "average_buy_price": {"value": "69276.97634160"}, "total_return": {"value": "8.92"}},
            {"asset_id": SAP, "balance": {"value": "0"}, "currency_balance": {"value": "0"}},
            {"currency_id": EUR, "balance": {"value": "0.29"}}
        ]}))
        .unwrap();
        assert_eq!(p.positions.len(), 1);
        assert_eq!(p.positions[0].asset_id, BTC);
        assert_eq!(p.fiats, vec![(EUR.to_string(), Decimal::new(29, 2))]);
        // an entry that is neither position nor wallet, or a missing value, rejects the fetch
        assert!(parse_portfolio(&json!({"data": [{"balance": {"value": "1"}}]})).is_err());
        assert!(
            parse_portfolio(&json!({"data": [{"asset_id": BTC, "balance": {"value": "1"}}]}))
                .is_err()
        );
        assert!(parse_portfolio(&json!({"data": null})).is_err());
    }

    #[test]
    fn depot_value_is_the_sum_of_the_market_values_and_crypto_keeps_its_ticker() {
        let p = parse_portfolio(&json!({"data": [
            {"asset_id": BTC, "balance": {"value": "0.01733"}, "currency_balance": {"value": "1209.49"},
             "average_buy_price": {"value": "69276.97634160"}, "total_return": {"value": "8.92"}},
            {"asset_id": SAP, "balance": {"value": "2"}, "currency_balance": {"value": "400.00"},
             "average_buy_price": {"value": "0"}, "total_return": {"value": "400"}}
        ]}))
        .unwrap();
        let mut out = FetchResult::default();
        depot(&p, &assets(), &mut out).unwrap();
        assert_eq!(out.accounts[0].balance_cents, 160_949);
        assert_eq!(out.accounts[0].kind, AccountKind::Brokerage);
        assert_eq!(out.holdings_fetched, vec![DEPOT_REF.to_string()]);
        let btc = &out.holdings[0];
        assert!(btc.direct_crypto);
        assert_eq!(btc.classification.asset_class, Some(AssetClass::Crypto));
        assert_eq!(
            (btc.holding.name.as_str(), btc.holding.wkn.as_str()),
            ("Bitcoin", "BTC")
        );
        assert_eq!(btc.holding.value_cents, 120_949);
        assert_eq!(btc.holding.current_price_cents, 6_979_169);
        assert_eq!(btc.holding.purchase_price_cents, 6_927_698);
        assert_eq!(btc.holding.profit_loss_purchase_cents, Some(892));
        let sap = &out.holdings[1];
        assert!(!sap.direct_crypto);
        assert_eq!(
            (sap.holding.isin.as_str(), sap.holding.wkn.as_str()),
            ("DE0007164600", "")
        );
        // a gift (no purchase price) has no profit against it
        assert_eq!(sap.holding.purchase_price_cents, 0);
        assert_eq!(sap.holding.profit_loss_purchase_cents, None);
    }

    #[test]
    fn buy_nets_the_fiat_side_and_names_quantity_rate_and_fee() {
        let op = json!({"operation_id": "op-1", "operation_type": "buy", "transactions": [
            fiat_tx("OUTGOING", "500.00", "2026-10-30T17:35:21.248Z")
                .as_object().cloned().map(|mut o| { o.insert("trade".into(), json!({"rate": "97634.1500", "fee": "4.98"})); Value::Object(o) }).unwrap(),
            {"asset_id": BTC, "flow": "INCOMING", "asset_amount": {"value": "0.00504485"},
             "credited_at": "2026-10-30T17:35:21.248Z", "trade": {"rate": "97634.15", "fee": "4.98"}}
        ]});
        let b = booking(&op, EUR, "EUR", &assets()).unwrap().unwrap();
        assert_eq!(b.external_id, "bitpanda:op-1");
        assert_eq!(b.account_ref, "bitpanda:fiat:EUR");
        assert_eq!(b.amount_cents, -50_000);
        assert_eq!(b.counterparty, "Bitpanda");
        assert_eq!(b.booking_text, "Kauf");
        assert_eq!(
            b.purpose,
            "Kauf 0.00504485 BTC zu 97634.15 EUR, Gebühr 4.98 EUR"
        );
    }

    #[test]
    fn fusion_reserve_and_release_net_to_nothing() {
        let mut reserve = fiat_tx("OUTGOING", "100.00", "2026-10-01T10:00:00Z");
        reserve["wallet_owner"] = json!("shared-default");
        let mut moved = fiat_tx("INCOMING", "100.00", "2026-10-01T10:00:00Z");
        moved["wallet_owner"] = json!("advanced-trading");
        let op = json!({"operation_id": "op-2", "operation_type": "advanced_trading_reserve",
                        "transactions": [reserve, moved]});
        assert!(booking(&op, EUR, "EUR", &assets()).unwrap().is_none());
    }

    #[test]
    fn legacy_duplicates_are_skipped() {
        let mut dup = fiat_tx("INCOMING", "1000.00", "2025-08-01T12:25:00Z");
        dup["asset_balance_after"] = json!({"value": "-1"});
        let op =
            json!({"operation_id": "op-3", "operation_type": "deposit", "transactions": [dup]});
        assert!(booking(&op, EUR, "EUR", &assets()).unwrap().is_none());
        let real = json!({"operation_id": "op-4", "operation_type": "deposit",
                          "transactions": [fiat_tx("INCOMING", "1000.00", "2025-08-01T18:07:00Z")]});
        let b = booking(&real, EUR, "EUR", &assets()).unwrap().unwrap();
        assert_eq!(
            (b.amount_cents, b.purpose.as_str()),
            (100_000, "Einzahlung")
        );
    }

    #[test]
    fn only_transactions_that_changed_the_balance_are_booked() {
        let with = |status: &str| {
            let mut t = fiat_tx("OUTGOING", "50.00", "2026-10-01T10:00:00Z");
            t["status"] = json!(status);
            json!({"operation_id": "op-6", "operation_type": "withdrawal", "transactions": [t]})
        };
        for status in [
            "CANCELLED",
            "REJECTED",
            "REFUNDED",
            "BOOKED_BALANCE_UNCHANGED",
            "OTHER",
        ] {
            assert!(
                booking(&with(status), EUR, "EUR", &assets())
                    .unwrap()
                    .is_none(),
                "{status}"
            );
        }
        let b = booking(&with(BOOKED), EUR, "EUR", &assets())
            .unwrap()
            .unwrap();
        assert_eq!(b.amount_cents, -5_000);
        // a cancelled part next to a booked one: only the booked one counts
        let mut cancelled = fiat_tx("OUTGOING", "70.00", "2026-10-01T09:00:00Z");
        cancelled["status"] = json!("CANCELLED");
        let mut booked = fiat_tx("OUTGOING", "50.00", "2026-10-02T10:00:00Z");
        booked["status"] = json!(BOOKED);
        let op = json!({"operation_id": "op-7", "operation_type": "withdrawal",
                        "transactions": [cancelled, booked]});
        let b = booking(&op, EUR, "EUR", &assets()).unwrap().unwrap();
        assert_eq!(b.amount_cents, -5_000);
        assert_eq!(b.booking_date, local_day("2026-10-02T10:00:00Z").unwrap());
    }

    #[test]
    fn asset_kind_is_read_from_type_or_group_in_any_case() {
        let kind = |a: Value| parse_asset(&a).unwrap().1;
        assert!(kind(json!({"id": "a", "type": "cryptocoin"})).is_crypto());
        assert!(kind(json!({"id": "a", "type": "CRYPTO"})).is_crypto());
        assert!(kind(json!({"id": "a", "type": "x", "group": "CRYPTOCOIN"})).is_crypto());
        assert!(kind(json!({"id": "a", "type": "metal"})).is_metal());
        let stock = kind(json!({"id": "a", "type": "equity_security", "group": "STOCK"}));
        assert!(!stock.is_crypto() && !stock.is_metal());
        assert!(parse_asset(&json!({"name": "ohne Kennung"})).is_none());
    }

    #[test]
    fn a_page_that_announces_more_without_a_cursor_rejects_the_fetch() {
        let next = |v: Value| next_cursor(&v).map_err(|e| e.to_string());
        assert_eq!(next(json!({"data": [], "has_next_page": false})), Ok(None));
        // the last page may still name a cursor: `has_next_page` decides
        assert_eq!(
            next(json!({"has_next_page": false, "next_cursor": "c2"})),
            Ok(None)
        );
        assert_eq!(
            next(json!({"has_next_page": true, "next_cursor": " c2 "})),
            Ok(Some("c2".to_string()))
        );
        // a list without the field: the cursor decides
        assert_eq!(next(json!({"data": []})), Ok(None));
        assert_eq!(
            next(json!({"next_cursor": "c2"})),
            Ok(Some("c2".to_string()))
        );
        for broken in [
            json!({"has_next_page": true}),
            json!({"has_next_page": true, "next_cursor": ""}),
            json!({"has_next_page": true, "next_cursor": null}),
            json!({"has_next_page": "true", "next_cursor": "c2"}),
            json!({"has_next_page": 1}),
        ] {
            let got = next(broken.clone());
            assert!(
                got.is_err(),
                "accepted as a complete list: {broken} -> {got:?}"
            );
        }
    }

    #[test]
    fn an_emptied_wallet_is_fetched_while_girocrab_has_its_account() {
        const USD: &str = "usd-id";
        const CHF: &str = "chf-id";
        let currencies: HashMap<String, String> = [(EUR, "EUR"), (USD, "USD"), (CHF, "CHF")]
            .iter()
            .map(|(id, symbol)| (id.to_string(), symbol.to_string()))
            .collect();
        let symbols = |p: &Portfolio, known: &[&str]| -> Vec<(String, Decimal)> {
            wallets(&currencies, p, |r| known.contains(&r))
                .into_iter()
                .map(|(_, symbol, balance)| (symbol, balance))
                .collect()
        };
        let money = |cents: i64| Decimal::new(cents, 2);
        // EUR always, also when the portfolio does not list it; CHF holds money
        let p = Portfolio {
            positions: vec![],
            fiats: vec![(USD.into(), Decimal::ZERO), (CHF.into(), money(500))],
        };
        assert_eq!(
            symbols(&p, &[]),
            vec![
                ("EUR".to_string(), Decimal::ZERO),
                ("CHF".to_string(), money(500))
            ],
            "an empty wallet GiroCrab never had is no account"
        );
        // USD was synced before and is empty now, listed with zero or not at all
        for fiats in [vec![(USD.to_string(), Decimal::ZERO)], vec![]] {
            let p = Portfolio {
                positions: vec![],
                fiats,
            };
            assert_eq!(
                symbols(&p, &["bitpanda:fiat:USD", "bitpanda:depot"]),
                vec![
                    ("EUR".to_string(), Decimal::ZERO),
                    ("USD".to_string(), Decimal::ZERO)
                ],
                "the emptied USD wallet must still be fetched, portfolio: {p:?}"
            );
        }
    }

    #[test]
    fn only_an_unanswered_request_leaves_a_single_wallet_out() {
        let network = CoreError::Network {
            message: "HTTP 503".into(),
        };
        let warning = wallet_warning("USD", network).expect("a network error is a warning");
        assert!(
            warning.contains("USD") && warning.contains("503"),
            "warning: {warning}"
        );
        for fatal in [
            CoreError::Authentication {
                message: "key".into(),
            },
            CoreError::SessionClosed,
            incomplete(),
        ] {
            let text = fatal.to_string();
            assert!(
                wallet_warning("USD", fatal).is_err(),
                "must reject the fetch: {text}"
            );
        }
    }

    #[test]
    fn a_position_without_its_asset_leaves_the_depot_out() {
        let p = parse_portfolio(&json!({"data": [
            {"asset_id": BTC, "balance": {"value": "0.01"}, "currency_balance": {"value": "700.00"},
             "average_buy_price": {"value": "60000"}, "total_return": {"value": "1"}},
            {"asset_id": "unknown-id", "balance": {"value": "1"}, "currency_balance": {"value": "5.00"},
             "average_buy_price": {"value": "5"}, "total_return": {"value": "0"}}
        ]}))
        .unwrap();
        assert!(!depot_identified(&p, &assets()));
        // and `depot` itself never stores a nameless position
        let mut out = FetchResult::default();
        assert!(depot(&p, &assets(), &mut out).is_err());
        let known = Portfolio {
            positions: p.positions[..1].to_vec(),
            fiats: vec![],
        };
        assert!(depot_identified(&known, &assets()));
        assert!(
            depot_identified(&Portfolio::default(), &HashMap::new()),
            "an empty depot is complete"
        );
    }

    #[tokio::test]
    async fn nothing_is_requested_once_the_sync_was_cancelled() {
        let connector = BitpandaConnector {
            client: Some(reqwest::Client::new()),
            key: SecretString::new("test-key".to_string()),
            portfolio: None,
        };
        let cancelled = CancelFlag::default();
        cancelled.set();
        // answers without a request: a request would fail as a network error or reach the API
        for got in [
            connector
                .get(&cancelled, "/portfolio", &[])
                .await
                .map(|_| ()),
            connector
                .all_pages(&cancelled, "/operations", &[])
                .await
                .map(|_| ()),
            connector.assets(&cancelled, vec![BTC]).await.map(|_| ()),
        ] {
            assert!(matches!(got, Err(CoreError::SessionClosed)), "got {got:?}");
        }
    }

    #[test]
    fn a_rate_limit_is_waited_out_within_bounds() {
        assert_eq!(retry_wait(Some("3")), 3);
        assert_eq!(retry_wait(Some(" 0 ")), 1);
        assert_eq!(retry_wait(Some("600")), RATE_LIMIT_WAIT_CAP);
        assert_eq!(retry_wait(Some("bald")), 1);
        assert_eq!(retry_wait(None), 1);
    }

    #[test]
    fn other_currencies_and_asset_sides_are_not_booked_on_the_wallet() {
        let mut usd = fiat_tx("INCOMING", "5.00", "2026-10-01T10:00:00Z");
        usd["currency_id"] = json!("usd-id");
        let op =
            json!({"operation_id": "op-5", "operation_type": "deposit", "transactions": [usd]});
        assert!(booking(&op, EUR, "EUR", &assets()).unwrap().is_none());
    }

    #[test]
    fn broken_operations_reject_the_fetch() {
        let no_id = json!({"operation_type": "deposit", "transactions": [fiat_tx("INCOMING", "1", "2026-10-01T10:00:00Z")]});
        assert!(booking(&no_id, EUR, "EUR", &assets()).is_err());
        let no_flow = json!({"operation_id": "x", "operation_type": "deposit",
                             "transactions": [fiat_tx("SIDEWAYS", "1", "2026-10-01T10:00:00Z")]});
        assert!(booking(&no_flow, EUR, "EUR", &assets()).is_err());
        let no_date = json!({"operation_id": "x", "operation_type": "deposit",
                             "transactions": [fiat_tx("INCOMING", "1", "gestern")]});
        assert!(booking(&no_date, EUR, "EUR", &assets()).is_err());
        let no_amount = json!({"operation_id": "x", "operation_type": "deposit",
                               "transactions": [fiat_tx("INCOMING", "", "2026-10-01T10:00:00Z")]});
        assert!(booking(&no_amount, EUR, "EUR", &assets()).is_err());
    }

    #[test]
    fn utc_late_evening_is_booked_on_the_local_day() {
        // 23:30 UTC is already the next day in Berlin; the test checks the conversion in any zone
        let utc: jiff::Timestamp = "2026-10-31T23:30:00Z".parse().unwrap();
        assert_eq!(
            local_day("2026-10-31T23:30:00Z"),
            Some(crate::dates::iso(crate::dates::local_date(utc)))
        );
        assert_eq!(
            local_day("2026-10-31T23:30:00.123Z"),
            local_day("2026-10-31T23:30:00Z")
        );
        assert_eq!(local_day("31.10.2026"), None);
    }
}
