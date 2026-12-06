//! Reconstructs Bitvavo-only positions from EUR trades and daily closing prices.
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use jiff::{Timestamp, civil::Date};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::{Balance, Event};
use crate::dates::{days, iso, utc_date};
use crate::error::CoreResult;
use crate::models::{Holding, SecurityDirection, SecurityTransaction};
use crate::money::{cents_rounded, decimal};
use crate::secret::SecretJson;

const HISTORY_DAYS: u32 = 365;

#[derive(Default, Deserialize, Serialize)]
pub(super) struct Ledger {
    pub through_ms: i64,
    pub events: BTreeMap<String, Entry>,
    candles: BTreeMap<String, Candles>,
    pub report: Report,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Entry {
    pub stamp: i64,
    movement: Movement,
}

#[derive(Deserialize, Serialize)]
enum Movement {
    Trade {
        symbol: String,
        buy: bool,
        units: String,
        euros: String,
    },
    Unsupported(Vec<String>),
}

#[derive(Default, Deserialize, Serialize)]
struct Candles {
    checked: String,
    /// UTC calendar day and the last trade price in that daily candle.
    closes: BTreeMap<String, String>,
}

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Report {
    cost: HashMap<String, (String, i64, i64)>,
    realized: HashMap<String, i64>,
    pub daily_values: BTreeMap<String, i64>,
    previous_values: HashMap<String, (String, i64)>,
}

impl Report {
    pub(crate) fn apply(&self, holding: &mut Holding) {
        let market_value_known = holding.current_price_cents > 0 || holding.value_cents > 0;
        if !market_value_known {
            return;
        }
        if holding.purchase_price_cents == 0
            && holding.profit_loss_purchase_cents.is_none()
            && let Some((quantity, basis, unit_price)) = self.cost.get(&holding.wkn)
            && quantity.parse::<f64>().ok() == Some(holding.quantity)
        {
            holding.purchase_price_cents = *unit_price;
            holding.calculated_cost_cents = Some(*basis);
        }
        if let Some((quantity, prior_value)) = self.previous_values.get(&holding.wkn)
            && quantity.parse::<f64>().ok() == Some(holding.quantity)
        {
            holding.prev_day_value_cents = Some(*prior_value);
        }
    }

    pub(crate) fn apply_activity(&self, activity: &mut SecurityTransaction) {
        if activity.direction != SecurityDirection::Sell {
            return;
        }
        let detail = match self.realized.get(&activity.external_id) {
            Some(&cents) => crate::i18n::trf(
                "Realisierte GuV nach FIFO: {0}",
                &[&super::format_decimal(Decimal::new(cents, 2), "EUR")],
            ),
            None => crate::i18n::tr("Realisierte GuV: Einstand nicht nachvollziehbar").into(),
        };
        if !activity.booking_text.is_empty() {
            activity.booking_text.push_str(" · ");
        }
        activity.booking_text.push_str(&detail);
    }
}

pub(crate) fn report(db: &rusqlite::Connection, account_id: i64) -> CoreResult<Option<Report>> {
    use rusqlite::OptionalExtension;
    let state: Option<SecretJson> = db
        .prepare_cached(
            "SELECT c.state_json FROM accounts a JOIN bank_connections c ON c.id = a.connection_id
           WHERE a.id = ?1 AND a.external_ref = ?2 AND c.connector = 'bitvavo'",
        )?
        .query_row(rusqlite::params![account_id, super::DEPOT], |row| {
            row.get(0)
        })
        .optional()?;
    #[derive(Deserialize)]
    struct Stored {
        report: Report,
    }
    Ok(state.map(|state| {
        state
            .decode::<Stored>()
            .map_or_else(|_| Report::default(), |state| state.report)
    }))
}

impl Entry {
    pub(super) fn from_event(event: &Event) -> CoreResult<Option<Self>> {
        let assets: BTreeSet<_> = [
            event.sent_currency.as_deref(),
            event.received_currency.as_deref(),
            event.fees_currency.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter(|symbol| !symbol.is_empty() && *symbol != "EUR")
        .collect();
        if assets.is_empty() {
            return Ok(None);
        }
        let stamp = event
            .executed_at
            .parse::<Timestamp>()
            .map_err(|_| crate::error::CoreError::protocol("Bitvavo: ungültiges Buchungsdatum"))?
            .as_millisecond();
        let movement = Self::trade(event).unwrap_or_else(|| {
            Movement::Unsupported(assets.into_iter().map(str::to_string).collect())
        });
        Ok(Some(Self { stamp, movement }))
    }

    fn trade(event: &Event) -> Option<Movement> {
        let (symbol, buy, units, gross) = match (
            event.kind.as_str(),
            event.sent_currency.as_deref(),
            event.received_currency.as_deref(),
        ) {
            ("buy" | "convert_buy", Some("EUR"), Some(symbol)) if symbol != "EUR" => (
                symbol,
                true,
                event.received_amount.as_deref(),
                event.sent_amount.as_deref(),
            ),
            ("sell" | "convert_sell", Some(symbol), Some("EUR")) if symbol != "EUR" => (
                symbol,
                false,
                event.sent_amount.as_deref(),
                event.received_amount.as_deref(),
            ),
            _ => return None,
        };
        let mut units = decimal(units?, '.')?;
        let mut euros = decimal(gross?, '.')?;
        let fee = event
            .fees_amount
            .as_deref()
            .map(|value| decimal(value, '.'))
            .unwrap_or(Some(Decimal::ZERO))?;
        if !fee.is_zero() {
            match event.fees_currency.as_deref()? {
                "EUR" if buy => euros = euros.checked_add(fee)?,
                "EUR" => euros = euros.checked_sub(fee)?,
                coin if coin == symbol && buy => units = units.checked_sub(fee)?,
                coin if coin == symbol => units = units.checked_add(fee)?,
                _ => return None,
            }
        }
        (units > Decimal::ZERO && euros >= Decimal::ZERO && !symbol.is_empty()).then(|| {
            Movement::Trade {
                symbol: symbol.into(),
                buy,
                units: units.to_string(),
                euros: euros.to_string(),
            }
        })
    }
}

struct Position {
    lots: VecDeque<(Decimal, Decimal)>,
    quantity: Decimal,
    amounts: BTreeMap<Date, Decimal>,
    realized: HashMap<String, i64>,
}

impl Position {
    fn replay(mut events: Vec<(&str, &Entry)>) -> Option<Self> {
        events.sort_unstable_by_key(|(_, entry)| entry.stamp);
        if events
            .windows(2)
            .any(|pair| pair[0].1.stamp == pair[1].1.stamp)
        {
            return None;
        }
        let mut position = Self {
            lots: VecDeque::new(),
            quantity: Decimal::ZERO,
            amounts: BTreeMap::new(),
            realized: HashMap::new(),
        };
        for (id, entry) in events {
            let Movement::Trade {
                buy, units, euros, ..
            } = &entry.movement
            else {
                return None;
            };
            let units = decimal(units, '.')?;
            let euros = decimal(euros, '.')?;
            if *buy {
                position.quantity = position.quantity.checked_add(units)?;
                position.lots.push_back((units, euros));
            } else {
                position.quantity = position.quantity.checked_sub(units)?;
                let cost = position.consume(units)?;
                position
                    .realized
                    .insert(id.into(), cents_rounded(euros.checked_sub(cost)?)?);
            }
            let stamp = Timestamp::from_millisecond(entry.stamp).ok()?;
            position.amounts.insert(utc_date(stamp), position.quantity);
        }
        Some(position)
    }

    fn consume(&mut self, mut units: Decimal) -> Option<Decimal> {
        let mut sum = Decimal::ZERO;
        while units > Decimal::ZERO {
            let (quantity, cost) = self.lots.front_mut()?;
            let used = units.min(*quantity);
            let sold = if used == *quantity {
                *cost
            } else {
                cost.checked_mul(used)?.checked_div(*quantity)?
            };
            sum = sum.checked_add(sold)?;
            *quantity -= used;
            *cost -= sold;
            units -= used;
            if quantity.is_zero() {
                self.lots.pop_front();
            }
        }
        Some(sum)
    }
}

impl Ledger {
    fn reconcile(&self, balances: &[Balance]) -> (Report, BTreeMap<String, Position>, bool) {
        let mut excluded = BTreeSet::new();
        let mut trades = BTreeMap::<&str, Vec<(&str, &Entry)>>::new();
        for (id, entry) in &self.events {
            match &entry.movement {
                Movement::Trade { symbol, .. } => {
                    trades.entry(symbol).or_default().push((id, entry))
                }
                Movement::Unsupported(assets) => excluded.extend(assets.iter().map(String::as_str)),
            }
        }
        let mut inventory = HashMap::new();
        for balance in balances.iter().filter(|balance| balance.symbol != "EUR") {
            let Ok(quantity) = balance.quantity() else {
                return (Report::default(), BTreeMap::new(), false);
            };
            if !quantity.is_zero()
                && inventory
                    .insert(balance.symbol.as_str(), quantity)
                    .is_some()
            {
                return (Report::default(), BTreeMap::new(), false);
            }
        }
        let mut report = Report::default();
        let mut positions = BTreeMap::new();
        let mut complete =
            excluded.is_empty() && inventory.keys().all(|symbol| trades.contains_key(symbol));
        for (symbol, events) in trades {
            let quantity = inventory.get(symbol).copied().unwrap_or_default();
            let Some(mut position) = Position::replay(events)
                .filter(|position| position.quantity == quantity && !excluded.contains(symbol))
            else {
                complete = false;
                continue;
            };
            if quantity > Decimal::ZERO
                && let Some(basis) = position
                    .lots
                    .iter()
                    .try_fold(Decimal::ZERO, |sum, (_, cost)| sum.checked_add(*cost))
                && let Some((total, per_unit)) =
                    cents_rounded(basis).zip(basis.checked_div(quantity).and_then(cents_rounded))
            {
                report
                    .cost
                    .insert(symbol.into(), (quantity.to_string(), total, per_unit));
            }
            report
                .realized
                .extend(std::mem::take(&mut position.realized));
            positions.insert(symbol.into(), position);
        }
        (report, positions, complete)
    }

    pub(super) async fn value(&mut self, http: &reqwest::Client, balances: &[Balance], to: i64) {
        let (mut report, positions, complete) = self.reconcile(balances);
        if complete && let Ok(timestamp) = Timestamp::from_millisecond(to) {
            let today = utc_date(timestamp);
            let first = today - days(i64::from(HISTORY_DAYS));
            self.candles
                .retain(|symbol, _| positions.contains_key(symbol));
            for (symbol, position) in &positions {
                if position
                    .amounts
                    .range(first..today)
                    .any(|(_, quantity)| *quantity > Decimal::ZERO)
                    || position
                        .amounts
                        .range(..first)
                        .next_back()
                        .is_some_and(|(_, quantity)| *quantity > Decimal::ZERO)
                {
                    self.update_candles(http, symbol, today, first).await;
                }
            }
            report.daily_values = daily_values(&positions, &self.candles, first, today);
            let yesterday = iso(today - days(1));
            for balance in balances.iter().filter(|balance| balance.symbol != "EUR") {
                if let Ok(quantity) = balance.quantity()
                    && let Some(previous_value) = self
                        .candles
                        .get(&balance.symbol)
                        .and_then(|candles| decimal(candles.closes.get(&yesterday)?, '.'))
                        .filter(|close| *close > Decimal::ZERO)
                        .and_then(|close| quantity.checked_mul(close))
                        .and_then(cents_rounded)
                {
                    report.previous_values.insert(
                        balance.symbol.clone(),
                        (quantity.to_string(), previous_value),
                    );
                }
            }
        }
        self.report = report;
    }

    async fn update_candles(
        &mut self,
        http: &reqwest::Client,
        symbol: &str,
        today: Date,
        first: Date,
    ) {
        if !symbol.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return;
        }
        let candles = self.candles.entry(symbol.into()).or_default();
        if candles.checked == iso(today) {
            return;
        }
        let path = format!(
            "/v2/{symbol}-EUR/candles?interval=1d&limit={}",
            HISTORY_DAYS + 1
        );
        // Only publicly traded market data is requested. A missing market or
        // temporary failure leaves gaps and cannot fail the account sync.
        if let Ok(rows) =
            super::get::<Vec<(i64, String, String, String, String, String)>>(http, &path, None)
                .await
        {
            for (stamp, _, _, _, close, _) in rows {
                if let Ok(stamp) = Timestamp::from_millisecond(stamp) {
                    let day = utc_date(stamp);
                    if day >= first && day < today {
                        candles.closes.insert(iso(day), close);
                    }
                }
            }
            candles.checked = iso(today);
        }
        let first = iso(first);
        candles.closes.retain(|day, _| day >= &first);
    }
}

fn daily_values(
    positions: &BTreeMap<String, Position>,
    candles: &BTreeMap<String, Candles>,
    first: Date,
    today: Date,
) -> BTreeMap<String, i64> {
    let mut values = BTreeMap::new();
    let Some(earliest) = positions
        .values()
        .filter_map(|p| p.amounts.keys().next())
        .min()
    else {
        return values;
    };
    let mut date = first.max(*earliest);
    while date < today {
        let day = iso(date);
        let total = positions
            .iter()
            .try_fold(Decimal::ZERO, |total, (symbol, position)| {
                let quantity = position
                    .amounts
                    .range(..=date)
                    .next_back()
                    .map_or(Decimal::ZERO, |(_, &q)| q);
                if quantity.is_zero() {
                    return Some(total);
                }
                let close = decimal(candles.get(symbol)?.closes.get(&day)?, '.')?;
                if close <= Decimal::ZERO {
                    return None;
                }
                total.checked_add(quantity.checked_mul(close)?)
            });
        if let Some(value) = total.and_then(cents_rounded) {
            values.insert(day, value);
        }
        date += days(1);
    }
    values
}

#[cfg(test)]
#[path = "../tests/bitvavo_valuation.rs"]
mod tests;
