//! Depot, Sachwerte and Vermögen view-models without Slint: KPI tiles, composition and the
//! position / activity tables. A figure the core does not deliver is `None` and shows as
//! "Nicht verfügbar"; it is never replaced by 0. Pure functions, unit-tested on every platform.

use std::collections::BTreeMap;

use girocrab_core::asset_classification::AssetClass;
use girocrab_core::{Account, AccountKind, Holding, SecurityDirection, SecurityTransaction};

pub const UNAVAILABLE: &str = "Nicht verfügbar";

/// A KPI tile: `value` is the finished text, `negative` colours it.
#[derive(Debug, Clone, PartialEq)]
pub struct Kpi {
    pub label: String,
    pub value: String,
    pub negative: bool,
}

/// One bar of the composition: `share` 0.0..=1.0 of the positive total.
#[derive(Debug, Clone, PartialEq)]
pub struct Share {
    pub label: String,
    pub value: String,
    pub share: f32,
    pub color_hex: String,
}

/// A table row: up to six cells plus an id the view can act on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cells {
    pub id: i64,
    pub cells: [String; 6],
    pub negative: bool,
    /// Shown emphasized (Belege: document not yet seen).
    pub unread: bool,
}

/// Period of the header selector. It limits distributions, fees/taxes and the activity table;
/// the position value is always today's snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Period {
    #[default]
    All,
    Year,
    ThisYear,
    Quarter,
    Month,
}

impl Period {
    pub const LABELS: [&'static str; 5] = [
        "Gesamt",
        "12 Monate",
        "Seit Jahresbeginn",
        "3 Monate",
        "1 Monat",
    ];

    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::Year,
            2 => Self::ThisYear,
            3 => Self::Quarter,
            4 => Self::Month,
            _ => Self::All,
        }
    }

    /// First day (ISO) of the period ending `today`; `None` = no lower bound.
    pub fn start(self, today: &str) -> Option<String> {
        let (y, m, d) = parse_date(today)?;
        match self {
            Self::All => None,
            Self::Year => Some(fmt_date(y - 1, m, d.min(days_in_month(y - 1, m)))),
            Self::ThisYear => Some(fmt_date(y, 1, 1)),
            Self::Quarter => Some(shift_months(y, m, d, 3)),
            Self::Month => Some(shift_months(y, m, d, 1)),
        }
    }
}

fn parse_date(iso: &str) -> Option<(i32, u32, u32)> {
    let mut p = iso.get(..10)?.split('-');
    let (y, m, d) = (p.next()?, p.next()?, p.next()?);
    let (y, m, d): (i32, u32, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

pub(crate) fn fmt_date(y: i32, m: u32, d: u32) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn shift_months(y: i32, m: u32, d: u32, back: u32) -> String {
    let total = y * 12 + m as i32 - 1 - back as i32;
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    fmt_date(ny, nm, d.min(days_in_month(ny, nm)))
}

/// Today's date as ISO text (UTC), from the system clock.
pub fn today_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400) as i32 + i32::from(m <= 2);
    fmt_date(y, m, d)
}

pub fn class_label(c: AssetClass) -> &'static str {
    match c {
        AssetClass::Equity => "Aktien",
        AssetClass::Bond => "Anleihen",
        AssetClass::RealEstate => "Immobilien",
        AssetClass::Commodity => "Rohstoffe",
        AssetClass::Crypto => "Krypto",
        AssetClass::Cash => "Liquidität",
        AssetClass::MultiAsset => "Mischfonds",
        AssetClass::Other => "Sonstiges",
        AssetClass::Unclassified => "Nicht klassifiziert",
    }
}

fn class_color(c: AssetClass) -> &'static str {
    match c {
        AssetClass::Equity => "#3B82F6",
        AssetClass::Bond => "#10B981",
        AssetClass::RealEstate => "#F59E0B",
        AssetClass::Commodity => "#EAB308",
        AssetClass::Crypto => "#8B5CF6",
        AssetClass::Cash => "#14B8A6",
        AssetClass::MultiAsset => "#EC4899",
        AssetClass::Other => "#64748B",
        AssetClass::Unclassified => "#94A3B8",
    }
}

/// Bars of `(label, cents, colour)` sorted by size; only positive values take a share.
pub fn composition(parts: Vec<(String, i64, String)>, money: &dyn Fn(i64) -> String) -> Vec<Share> {
    let total: i64 = parts.iter().map(|p| p.1.max(0)).sum();
    let mut parts: Vec<_> = parts.into_iter().filter(|p| p.1 > 0).collect();
    parts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    parts
        .into_iter()
        .map(|(label, cents, color_hex)| Share {
            label,
            value: money(cents),
            share: if total > 0 {
                cents as f32 / total as f32
            } else {
                0.0
            },
            color_hex,
        })
        .collect()
}

fn signed(cents: i64, money: &dyn Fn(i64) -> String) -> (String, bool) {
    let text = money(cents);
    (if cents > 0 { format!("+{text}") } else { text }, cents < 0)
}

fn kpi(label: &str, cents: Option<i64>, with_sign: bool, money: &dyn Fn(i64) -> String) -> Kpi {
    match cents {
        Some(c) if with_sign => {
            let (value, negative) = signed(c, money);
            Kpi {
                label: label.into(),
                value,
                negative,
            }
        }
        Some(c) => Kpi {
            label: label.into(),
            value: money(c),
            negative: false,
        },
        None => Kpi {
            label: label.into(),
            value: UNAVAILABLE.into(),
            negative: false,
        },
    }
}

/// Unrealised profit/loss: the bank's figure per position, else value minus cost where a
/// purchase price is known. `None` as soon as one position has neither.
pub fn unrealized_pl(holdings: &[Holding]) -> Option<i64> {
    if holdings.is_empty() {
        return None;
    }
    holdings.iter().try_fold(0i64, |sum, h| {
        let pl = h.profit_loss_purchase_cents.or_else(|| {
            (h.purchase_price_cents > 0).then(|| {
                h.value_cents - (h.purchase_price_cents as f64 * h.quantity).round() as i64
            })
        })?;
        Some(sum + pl)
    })
}

/// Change against the previous day; `None` unless every position reports it.
pub fn day_change(holdings: &[Holding]) -> Option<i64> {
    if holdings.is_empty() {
        return None;
    }
    holdings.iter().try_fold(0i64, |sum, h| {
        let d = h
            .profit_loss_prev_day_cents
            .or_else(|| h.prev_day_value_cents.map(|p| h.value_cents - p))?;
        Some(sum + d)
    })
}

fn in_period(date: &str, start: &Option<String>) -> bool {
    match start {
        Some(s) => date.get(..10).is_some_and(|d| d >= s.as_str()),
        None => true,
    }
}

/// Sum of dividend payouts in the period; `None` without any securities transaction (no data).
pub fn distributions(txs: &[SecurityTransaction], start: &Option<String>) -> Option<i64> {
    if txs.is_empty() {
        return None;
    }
    Some(
        txs.iter()
            .filter(|t| t.direction == SecurityDirection::Dividend)
            .filter(|t| in_period(&t.booking_date, start))
            .map(|t| t.value_cents.abs())
            .sum(),
    )
}

/// Fees plus taxes in the period (positive = paid); `None` without any transaction.
pub fn fees_and_taxes(txs: &[SecurityTransaction], start: &Option<String>) -> Option<i64> {
    if txs.is_empty() {
        return None;
    }
    Some(
        txs.iter()
            .filter(|t| in_period(&t.booking_date, start))
            .map(|t| {
                let fee = match t.direction {
                    SecurityDirection::Fee if t.fees_cents == 0 => t.value_cents.abs(),
                    _ => t.fees_cents.abs(),
                };
                let tax = match t.direction {
                    SecurityDirection::Tax if t.taxes_cents == 0 => t.value_cents.abs(),
                    _ => t.taxes_cents.abs(),
                };
                fee + tax
            })
            .sum(),
    )
}

pub fn quantity_text(q: f64) -> String {
    if (q - q.round()).abs() < 1e-9 {
        format!("{}", q.round() as i64)
    } else {
        let t = format!("{q:.4}");
        t.trim_end_matches('0')
            .trim_end_matches('.')
            .replace('.', ",")
    }
}

impl Cells {
    /// Replaces the personal cells (`cols`) by the mask in privacy mode; amounts and dates are
    /// masked or kept by the caller.
    pub fn mask(&mut self, cols: &[usize], privacy: bool) {
        if privacy {
            for &c in cols {
                if let Some(cell) = self.cells.get_mut(c) {
                    *cell = crate::daily::mask(cell, true);
                }
            }
        }
    }
}

pub const POSITION_COLUMNS: [&str; 5] = ["Position", "Menge", "Kurs", "Wert", "G/V"];
pub const ACTIVITY_COLUMNS: [&str; 5] = ["Datum", "Art", "Wertpapier", "Menge", "Betrag"];

pub fn direction_label(d: SecurityDirection) -> &'static str {
    match d {
        SecurityDirection::Buy => "Kauf",
        SecurityDirection::Sell => "Verkauf",
        SecurityDirection::Dividend => "Ausschüttung",
        SecurityDirection::Fee => "Gebühr",
        SecurityDirection::Tax => "Steuer",
        SecurityDirection::TaxRefund => "Steuererstattung",
        SecurityDirection::Other => "Sonstiges",
    }
}

/// A position as a table row (value and G/V respect privacy through the caller's `money`).
pub fn position_row(
    id: i64,
    h: &Holding,
    money: &dyn Fn(i64) -> String,
    date: &dyn Fn(&str) -> String,
) -> Cells {
    let _ = date;
    let pl = unrealized_pl(std::slice::from_ref(h));
    let (mut pl_text, neg) = match pl {
        Some(c) => signed(c, money),
        None => ("–".into(), false),
    };
    if let Some(rel) = h.profit_loss_purchase_rel {
        pl_text = format!("{pl_text} ({rel:+.1} %)").replace('.', ",");
    }
    // Native holding currency (#625): shown when it differs from the account currency.
    let native = |cents: Option<i64>, fallback: i64| -> String {
        match (cents, h.currency.is_empty()) {
            (Some(c), false) => format!("{} {}", native_amount(c), h.currency),
            _ => money(fallback),
        }
    };
    let mut price = native(h.native_price_cents, h.current_price_cents);
    if h.purchase_price_cents != 0 || h.native_purchase_price_cents.is_some() {
        let buy = native(h.native_purchase_price_cents, h.purchase_price_cents);
        price = format!("{price} (Kauf {buy})");
    }
    let name = position_name(h);
    Cells {
        id,
        cells: [
            name,
            quantity_text(h.quantity),
            price,
            money(h.value_cents),
            pl_text,
            String::new(),
        ],
        negative: neg,
        unread: false,
    }
}

/// Holdings in table order (largest value first): row `i` of the positions tab is entry `i`.
pub fn sorted_positions(data: &DepotData) -> Vec<&(Holding, AssetClass)> {
    let mut positions: Vec<&(Holding, AssetClass)> = data.holdings.iter().collect();
    positions.sort_by_key(|a| std::cmp::Reverse(a.0.value_cents));
    positions
}

/// What the position history dialog (#578) needs of one position, detached from the depot data.
#[derive(Clone, Debug, PartialEq)]
pub struct PositionTarget {
    pub account_id: i64,
    /// Identity of the row in the table (ISIN, else name); not Core's history key.
    pub key: String,
    /// ISIN of the holding, empty when unknown (used to find Core's series).
    pub isin: String,
    pub name: String,
    pub currency: String,
    pub quantity: f64,
    /// Booking date and signed quantity change of each buy/sell of this position.
    pub trades: Vec<(String, f64)>,
}

fn same_security(h: &Holding, t: &SecurityTransaction) -> bool {
    if !h.isin.is_empty() && !t.isin.is_empty() {
        h.isin == t.isin
    } else {
        h.name == t.name
    }
}

/// A value series Core reports for a depot: (history key, name, currency, still held).
pub type SeriesInfo = (String, String, String, bool);

fn collapsed_lower(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Finds Core's series of a position: by ISIN, else by name (a held position wins over a sold
/// one). Core's own key is used, so its `name:` / `cash` rule is not duplicated here.
pub fn resolve_series<'a>(
    series: &'a [SeriesInfo],
    isin: &str,
    name: &str,
) -> Option<&'a SeriesInfo> {
    let isin = isin.trim();
    if !isin.is_empty()
        && let Some(s) = series.iter().find(|s| s.0.eq_ignore_ascii_case(isin))
    {
        return Some(s);
    }
    let wanted = collapsed_lower(name);
    if wanted.is_empty() {
        return None;
    }
    series
        .iter()
        .filter(|s| collapsed_lower(&s.1) == wanted)
        .max_by_key(|s| s.3)
}

pub fn position_targets(data: &DepotData) -> Vec<PositionTarget> {
    sorted_positions(data)
        .into_iter()
        .map(|(h, _)| PositionTarget {
            account_id: data.account.id,
            key: if h.isin.is_empty() {
                h.name.clone()
            } else {
                h.isin.clone()
            },
            isin: h.isin.clone(),
            name: h.name.clone(),
            // Fallback label only: the history shows the currency of Core's series.
            currency: if h.currency.is_empty() {
                data.account.currency.clone()
            } else {
                h.currency.clone()
            },
            quantity: h.quantity,
            trades: data
                .transactions
                .iter()
                .filter(|t| same_security(h, t))
                .filter_map(|t| {
                    let sign = match t.direction {
                        SecurityDirection::Buy => 1.0,
                        SecurityDirection::Sell => -1.0,
                        _ => return None,
                    };
                    Some((t.booking_date.clone(), sign * t.quantity.abs()))
                })
                .collect(),
        })
        .collect()
}

/// One row of the position history, newest first.
pub struct HistoryRow {
    pub date: String,
    pub value_cents: i64,
    pub quantity: f64,
    /// Change against the previous (older) point, `None` when unchanged.
    pub quantity_change: Option<f64>,
    /// Value relative to the largest value of the series, for the bar.
    pub share: f32,
}

/// Value series with the quantity held on each day: the current quantity minus the trades
/// booked after that day (a trade on the day itself is already held).
pub fn position_history_rows(
    points: &[(String, i64)],
    trades: &[(String, f64)],
    current_quantity: f64,
) -> Vec<HistoryRow> {
    let max = points.iter().map(|p| p.1).max().unwrap_or(0).max(1);
    let mut sorted: Vec<&(String, i64)> = points.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut previous: Option<f64> = None;
    let mut rows: Vec<HistoryRow> = sorted
        .into_iter()
        .map(|(date, value)| {
            let later: f64 = trades.iter().filter(|t| t.0 > *date).map(|t| t.1).sum();
            let quantity = current_quantity - later;
            let quantity_change = previous.map(|p| quantity - p).filter(|d| d.abs() > 1e-9);
            previous = Some(quantity);
            HistoryRow {
                date: date.clone(),
                value_cents: *value,
                quantity,
                quantity_change,
                share: (*value).max(0) as f32 / max as f32,
            }
        })
        .collect();
    rows.reverse();
    rows
}

/// Date, value and quantity text of a history row; value and quantity are masked in privacy mode.
pub fn history_texts(
    row: &HistoryRow,
    currency: &str,
    privacy: bool,
    date: &dyn Fn(&str) -> String,
) -> (String, String, String) {
    let value = format!("{} {currency}", native_amount(row.value_cents));
    let mut quantity = quantity_text(row.quantity);
    if let Some(d) = row.quantity_change {
        let sign = if d > 0.0 { '+' } else { '−' };
        quantity = format!("{quantity} ({sign}{})", quantity_text(d.abs()));
    }
    (
        date(&row.date),
        crate::daily::mask(&value, privacy),
        crate::daily::mask(&quantity, privacy),
    )
}

#[cfg(test)]
mod position_history_tests {
    use super::*;

    fn p(date: &str, cents: i64) -> (String, i64) {
        (date.to_string(), cents)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn series_of(key: &str, name: &str, currency: &str, held: bool) -> SeriesInfo {
        (key.into(), name.into(), currency.into(), held)
    }

    #[test]
    fn series_resolves_by_isin_then_by_name_with_series_currency() {
        let series = vec![
            series_of("DE1", "Welt-ETF", "EUR", true),
            series_of("name:gold barren", "Gold  Barren", "EUR", false),
            series_of("name:alt", "Alt", "EUR", false),
            series_of("name:alt", "Alt", "USD", true),
            series_of("cash", "Liquidität", "EUR", true),
        ];
        let by_isin = resolve_series(&series, "de1", "egal").unwrap();
        assert_eq!(by_isin.0, "DE1");
        let gold = resolve_series(&series, "", "gold barren").unwrap();
        assert_eq!(gold.0, "name:gold barren");
        assert_eq!(resolve_series(&series, "", "LIQUIDITÄT").unwrap().0, "cash");
        // Held series wins; its currency is the one the amounts are in.
        assert_eq!(resolve_series(&series, "", "Alt").unwrap().2, "USD");
        assert!(resolve_series(&series, "", "Unbekannt").is_none());
        assert!(resolve_series(&series, "", "  ").is_none());
    }

    #[test]
    fn target_changes_show_up_in_equality() {
        let mut h = Holding {
            isin: "DE1".into(),
            name: "ETF".into(),
            quantity: 5.0,
            value_cents: 100,
            ..Default::default()
        };
        let mk = |h: &Holding| DepotData {
            account: crate::nav::testing::account(1, "K", "Bank", AccountKind::Brokerage, 0),
            holdings: vec![(h.clone(), AssetClass::Equity)],
            transactions: vec![],
        };
        let a = position_targets(&mk(&h));
        h.quantity = 7.0;
        let b = position_targets(&mk(&h));
        assert_eq!(a[0].key, b[0].key);
        assert_eq!(a[0].isin, "DE1");
        assert_ne!(a[0], b[0]);
    }

    #[test]
    fn empty_history_gives_no_rows() {
        assert!(position_history_rows(&[], &[("2026-01-01".into(), 5.0)], 5.0).is_empty());
    }

    #[test]
    fn quantity_follows_buys_and_sells_newest_first() {
        let points = [
            p("2026-01-10", 1000),
            p("2026-03-10", 1600),
            p("2026-02-10", 2000),
        ];
        let trades = [
            ("2026-02-01".to_string(), 10.0),
            ("2026-03-01".to_string(), -4.0),
        ];
        let rows = position_history_rows(&points, &trades, 16.0);
        let dates: Vec<&str> = rows.iter().map(|r| r.date.as_str()).collect();
        assert_eq!(dates, ["2026-03-10", "2026-02-10", "2026-01-10"]);
        assert!(close(rows[0].quantity, 16.0) && close(rows[1].quantity, 20.0));
        assert!(close(rows[2].quantity, 10.0));
        assert_eq!(rows[0].quantity_change, Some(-4.0));
        assert_eq!(rows[1].quantity_change, Some(10.0));
        assert_eq!(rows[2].quantity_change, None);
        assert!((rows[1].share - 1.0).abs() < 1e-6);
    }

    #[test]
    fn trade_after_last_point_and_on_the_day() {
        let points = [p("2026-03-31", 500), p("2026-04-01", 1000)];
        let trades = [("2026-04-01".to_string(), 5.0)];
        let rows = position_history_rows(&points, &trades, 5.0);
        assert!(close(rows[0].quantity, 5.0) && close(rows[1].quantity, 0.0));
    }

    #[test]
    fn privacy_masks_value_and_quantity_but_not_date() {
        let rows = position_history_rows(&[p("2026-05-01", 123_456)], &[], 20.0);
        let date = |d: &str| d.to_string();
        let (d, value, quantity) = history_texts(&rows[0], "USD", true, &date);
        assert_eq!(d, "2026-05-01");
        assert!(!value.contains("1.234") && !quantity.contains("20"));
        let (_, plain, _) = history_texts(&rows[0], "USD", false, &date);
        assert_eq!(plain, format!("{} USD", native_amount(123_456)));
    }
}

/// Plain amount with German separators, without a currency symbol.
fn native_amount(cents: i64) -> String {
    let abs = cents.unsigned_abs();
    let mut int = (abs / 100).to_string();
    let mut grouped = String::new();
    while int.len() > 3 {
        let tail = int.split_off(int.len() - 3);
        grouped = format!(".{tail}{grouped}");
    }
    format!(
        "{}{int}{grouped},{:02}",
        if cents < 0 { "-" } else { "" },
        abs % 100
    )
}

pub fn activity_row(
    t: &SecurityTransaction,
    money: &dyn Fn(i64) -> String,
    date: &dyn Fn(&str) -> String,
) -> Cells {
    let amount = match t.direction {
        SecurityDirection::Buy | SecurityDirection::Fee | SecurityDirection::Tax => {
            -t.value_cents.abs()
        }
        SecurityDirection::Sell
        | SecurityDirection::Dividend
        | SecurityDirection::TaxRefund
        | SecurityDirection::Other => t.value_cents.abs(),
    };
    Cells {
        id: t.id,
        cells: [
            date(&t.booking_date),
            direction_label(t.direction).into(),
            t.name.clone(),
            if t.quantity == 0.0 {
                String::new()
            } else {
                quantity_text(t.quantity)
            },
            money(amount),
            String::new(),
        ],
        negative: amount < 0,
        unread: false,
    }
}

/// Which table the depot view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DepotTab {
    #[default]
    Positions,
    Activities,
}

impl DepotTab {
    pub fn from_index(i: i32) -> Self {
        if i == 1 {
            Self::Activities
        } else {
            Self::Positions
        }
    }
}

/// Everything the depot / Sachwerte view shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DepotView {
    pub title: String,
    pub total: String,
    pub note: String,
    pub kpis: Vec<Kpi>,
    pub composition: Vec<Share>,
    pub positions: Vec<Cells>,
    pub activities: Vec<Cells>,
}

/// Input of the depot view, loaded off the UI thread.
pub struct DepotData {
    pub account: Account,
    pub holdings: Vec<(Holding, AssetClass)>,
    pub transactions: Vec<SecurityTransaction>,
}

/// Name cell of a position: name plus ISIN / WKN when known (table and CSV export).
fn position_name(h: &Holding) -> String {
    let ids = [h.isin.as_str(), h.wkn.as_str()]
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" / ");
    if ids.is_empty() {
        h.name.clone()
    } else {
        format!("{} · {ids}", h.name)
    }
}

/// Positions in table order: largest value first (stable sort, equal values keep their order).
fn ordered_holdings(data: &DepotData) -> Vec<&Holding> {
    let mut v: Vec<&Holding> = data.holdings.iter().map(|h| &h.0).collect();
    v.sort_by_key(|h| std::cmp::Reverse(h.value_cents));
    v
}

/// Activities in table order: newest booking first, then the newest id.
fn order_activities(txs: &mut [&SecurityTransaction]) {
    txs.sort_by(|a, b| b.booking_date.cmp(&a.booking_date).then(b.id.cmp(&a.id)));
}

/// One position as the CSV export writes it: raw numbers, never masked. The price stays in
/// the trading currency; nothing is converted or summed (#569).
#[derive(Debug, Clone, PartialEq)]
pub struct PositionLine {
    pub name: String,
    pub quantity: f64,
    pub price_cents: i64,
    pub price_currency: String,
    pub value_cents: i64,
    pub pl_cents: Option<i64>,
}

impl PositionLine {
    fn from_holding(h: &Holding, account_currency: &str) -> Self {
        // Same choice as the table's price cell (#625).
        let (price_cents, price_currency) = match (h.native_price_cents, h.currency.is_empty()) {
            (Some(c), false) => (c, h.currency.clone()),
            _ => (h.current_price_cents, account_currency.to_string()),
        };
        Self {
            name: position_name(h),
            quantity: h.quantity,
            price_cents,
            price_currency,
            value_cents: h.value_cents,
            pl_cents: unrealized_pl(std::slice::from_ref(h)),
        }
    }
}

/// CSV amount like the booking export: decimal comma, no thousands separator, no symbol.
pub(crate) fn csv_amount(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}{},{:02}", abs / 100, abs % 100)
}

/// Quotes a field that holds the separator, a quote or a line break.
fn csv_field(s: &str) -> String {
    if s.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Free text (names, kinds): additionally guarded against spreadsheet formulas.
fn csv_text(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        csv_field(&format!("'{s}"))
    } else {
        csv_field(s)
    }
}

/// UTF-8 BOM, `;` separator, CRLF line ends (dialect of the booking export).
fn csv_document(header: &[String], rows: impl IntoIterator<Item = Vec<String>>) -> String {
    let mut out = String::from("\u{feff}");
    let head: Vec<String> = header.iter().map(|h| csv_field(h)).collect();
    out.push_str(&head.join(";"));
    out.push_str("\r\n");
    for row in rows {
        out.push_str(&row.join(";"));
        out.push_str("\r\n");
    }
    out
}

pub(crate) fn positions_csv(lines: &[PositionLine], account_currency: &str) -> String {
    let header = [
        "Position".to_string(),
        "Menge".into(),
        "Kurs".into(),
        "Handelswährung".into(),
        format!("Wert ({account_currency})"),
        format!("G/V ({account_currency})"),
    ];
    let rows = lines.iter().map(|l| {
        vec![
            csv_text(&l.name),
            csv_field(&quantity_text(l.quantity)),
            csv_amount(l.price_cents),
            csv_field(&l.price_currency),
            csv_amount(l.value_cents),
            l.pl_cents.map(csv_amount).unwrap_or_default(),
        ]
    });
    csv_document(&header, rows)
}

/// CSV of the active depot tab with the shown columns, order and period (never masked).
pub fn depot_csv(
    data: &DepotData,
    tab: DepotTab,
    period: Period,
    today: &str,
    date: &dyn Fn(&str) -> String,
) -> String {
    let cur = if data.account.currency.is_empty() {
        "EUR".to_string()
    } else {
        data.account.currency.clone()
    };
    match tab {
        DepotTab::Positions => {
            let lines: Vec<PositionLine> = ordered_holdings(data)
                .into_iter()
                .map(|h| PositionLine::from_holding(h, &cur))
                .collect();
            positions_csv(&lines, &cur)
        }
        DepotTab::Activities => {
            let start = period.start(today);
            let mut txs: Vec<&SecurityTransaction> = data
                .transactions
                .iter()
                .filter(|t| in_period(&t.booking_date, &start))
                .collect();
            order_activities(&mut txs);
            let header =
                ["Datum", "Art", "Wertpapier", "Menge", "Betrag", "Währung"].map(String::from);
            let rows = txs.iter().map(|t| {
                let c = activity_row(t, &csv_amount, date).cells;
                vec![
                    csv_field(&c[0]),
                    csv_text(&c[1]),
                    csv_text(&c[2]),
                    csv_field(&c[3]),
                    csv_field(&c[4]),
                    csv_field(if t.currency.is_empty() {
                        &cur
                    } else {
                        &t.currency
                    }),
                ]
            });
            csv_document(&header, rows)
        }
    }
}

/// File name without account name or depot number (also safe in privacy mode).
pub fn depot_csv_file_name(tab: DepotTab, today: &str) -> String {
    let kind = match tab {
        DepotTab::Positions => "Positionen",
        DepotTab::Activities => "Aktivitaeten",
    };
    format!("GiroCrab-Depot-{kind}-{today}.csv")
}

/// A sum that leaves out a value nobody reported yet. Private mode hides that too.
fn incomplete(text: String, unknown: bool) -> String {
    if unknown && text != crate::daily::MASK {
        format!("{text} (unvollständig)")
    } else {
        text
    }
}

/// An account's balance, "—" while nobody reported one. Private mode hides both alike.
fn balance_text(a: &Account, money: &dyn Fn(i64) -> String) -> String {
    let text = money(a.balance_cents);
    if a.balance_unknown && text != crate::daily::MASK {
        "—".into()
    } else {
        text
    }
}

/// A position the bank sent neither a price nor a value for; its 0 is a placeholder.
fn unvalued(h: &Holding) -> bool {
    h.value_cents == 0 && h.current_price_cents == 0
}

pub fn depot_view(
    data: &DepotData,
    period: Period,
    today: &str,
    money: &dyn Fn(i64) -> String,
    date: &dyn Fn(&str) -> String,
) -> DepotView {
    let start = period.start(today);
    let holdings: Vec<Holding> = data.holdings.iter().map(|h| h.0.clone()).collect();
    let total: i64 = holdings.iter().map(|h| h.value_cents).sum();
    let has_positions = !holdings.is_empty();
    let tangible = data.account.kind != AccountKind::Brokerage;

    let mut by_class: BTreeMap<&'static str, (i64, AssetClass)> = BTreeMap::new();
    for (h, c) in &data.holdings {
        by_class.entry(class_label(*c)).or_insert((0, *c)).0 += h.value_cents;
    }
    let comp = composition(
        by_class
            .into_iter()
            .map(|(l, (v, c))| (l.to_string(), v, class_color(c).to_string()))
            .collect(),
        money,
    );

    let positions = ordered_holdings(data)
        .into_iter()
        .enumerate()
        .map(|(i, h)| position_row(i as i64, h, money, date))
        .collect();

    let mut txs: Vec<&SecurityTransaction> = data
        .transactions
        .iter()
        .filter(|t| in_period(&t.booking_date, &start))
        .collect();
    order_activities(&mut txs);
    let activities = txs.iter().map(|t| activity_row(t, money, date)).collect();

    DepotView {
        title: data.account.name.clone(),
        total: if has_positions {
            let gap = data.account.balance_unknown && holdings.iter().any(unvalued);
            incomplete(money(total), gap)
        } else {
            balance_text(&data.account, money)
        },
        note: if tangible {
            "Zeitraum: gilt für Aktivitäten, soweit vorhanden.".into()
        } else {
            "Zeitraum: gilt für Ausschüttungen, Gebühren/Steuern und Aktivitäten; der Wert ist der aktuelle Stand."
                .into()
        },
        kpis: vec![
            kpi(
                "Nicht realisierter G/V",
                unrealized_pl(&holdings),
                true,
                money,
            ),
            kpi("Tagesveränderung", day_change(&holdings), true, money),
            kpi(
                "Ausschüttungen",
                distributions(&data.transactions, &start),
                false,
                money,
            ),
            kpi(
                "Gebühren & Steuern",
                fees_and_taxes(&data.transactions, &start),
                false,
                money,
            ),
        ],
        composition: comp,
        positions,
        activities,
    }
}

// ------------------------------------------------------------------------------ Vermögen

/// Tabs of the Vermögen view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WealthTab {
    #[default]
    All,
    Cash,
    Securities,
    Tangibles,
}

impl WealthTab {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::Cash,
            2 => Self::Securities,
            3 => Self::Tangibles,
            _ => Self::All,
        }
    }
}

/// A position of a depot or a Sachwerte account.
#[derive(Debug, Clone)]
pub struct WealthPosition {
    pub holding: Holding,
    pub tangible: bool,
}

/// Input of the Vermögen view.
pub struct WealthData {
    pub accounts: Vec<Account>,
    pub tangible_account_ids: Vec<i64>,
    /// Positions of depots and Sachwerte accounts: (account id, position).
    pub positions: Vec<(i64, WealthPosition)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct WealthView {
    pub net_worth: String,
    pub note: String,
    pub composition: Vec<Share>,
    pub columns: Vec<String>,
    pub rows: Vec<Cells>,
}

fn is_tangible(data: &WealthData, a: &Account) -> bool {
    data.tangible_account_ids.contains(&a.id)
}

/// Cash accounts: everything that is neither a depot, a Sachwerte account nor a loan.
fn is_cash(data: &WealthData, a: &Account) -> bool {
    a.kind != AccountKind::Brokerage && a.kind != AccountKind::Loan && !is_tangible(data, a)
}

pub fn wealth_view(data: &WealthData, tab: WealthTab, money: &dyn Fn(i64) -> String) -> WealthView {
    // Only EUR accounts that count towards the total; foreign currencies are not converted.
    let counted: Vec<&Account> = data
        .accounts
        .iter()
        .filter(|a| a.in_total && a.currency == "EUR" && a.archived_unix.is_none())
        .collect();
    let skipped = data
        .accounts
        .iter()
        .filter(|a| a.in_total && a.currency != "EUR" && a.archived_unix.is_none())
        .count();

    let value_of = |a: &Account| -> i64 {
        let held: Vec<&WealthPosition> = data
            .positions
            .iter()
            .filter(|p| p.0 == a.id)
            .map(|p| &p.1)
            .collect();
        if held.is_empty() {
            a.balance_cents
        } else {
            held.iter().map(|p| p.holding.value_cents).sum()
        }
    };
    // A sum over an account whose balance nobody reported yet is incomplete. Positions value
    // their account themselves, but only if each of them has a value.
    let any_unknown = |filter: &dyn Fn(&Account) -> bool| {
        counted.iter().any(|a| {
            let mut held = data.positions.iter().filter(|p| p.0 == a.id).peekable();
            a.balance_unknown
                && filter(a)
                && (held.peek().is_none() || held.any(|p| unvalued(&p.1.holding)))
        })
    };
    let cash_unknown = counted
        .iter()
        .any(|a| a.balance_unknown && is_cash(data, a));
    let debts_unknown = any_unknown(&|a| a.kind == AccountKind::Loan);
    let securities_unknown =
        any_unknown(&|a| a.kind == AccountKind::Brokerage && !is_tangible(data, a));
    let net_unknown = cash_unknown
        || debts_unknown
        || securities_unknown
        || any_unknown(&|a| is_tangible(data, a));

    let cash: i64 = counted
        .iter()
        .filter(|a| is_cash(data, a))
        .map(|a| a.balance_cents)
        .sum();
    let securities: i64 = counted
        .iter()
        .filter(|a| a.kind == AccountKind::Brokerage && !is_tangible(data, a))
        .map(|a| value_of(a))
        .sum();
    let tangibles: i64 = counted
        .iter()
        .filter(|a| is_tangible(data, a))
        .map(|a| value_of(a))
        .sum();
    let debts: i64 = counted
        .iter()
        .filter(|a| a.kind == AccountKind::Loan)
        .map(|a| -a.balance_cents.abs())
        .sum();
    let net = cash + securities + tangibles + debts;

    let mut comp = composition(
        vec![
            ("Cash".into(), cash, "#14B8A6".into()),
            ("Wertpapiere".into(), securities, "#3B82F6".into()),
            ("Sachwerte".into(), tangibles, "#F59E0B".into()),
        ],
        money,
    );
    for s in &mut comp {
        let unknown =
            (s.label == "Cash" && cash_unknown) || (s.label == "Wertpapiere" && securities_unknown);
        s.value = incomplete(std::mem::take(&mut s.value), unknown);
    }

    let mut note = String::new();
    let hidden = money(0) == crate::daily::MASK;
    if debts != 0 || (debts_unknown && !hidden) {
        let amount = incomplete(money(debts.abs()), debts_unknown);
        note.push_str(&format!("Abzüglich Darlehen: {amount}. "));
    }
    // a class that is 0 so far has no share the marker could stand on
    for (label, cents, unknown) in [
        ("Cash", cash, cash_unknown),
        ("Wertpapiere", securities, securities_unknown),
    ] {
        if unknown && cents <= 0 && !hidden {
            note.push_str(&format!("{label}: {}. ", incomplete(money(cents), true)));
        }
    }
    if skipped > 0 {
        note.push_str(&format!(
            "{skipped} Konto/Konten in Fremdwährung sind nicht enthalten."
        ));
    }

    let account_rows = |filter: &dyn Fn(&Account) -> bool| -> Vec<Cells> {
        let mut v: Vec<&&Account> = counted.iter().filter(|a| filter(a)).collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.balance_cents));
        v.iter()
            .map(|a| Cells {
                id: a.id,
                cells: [
                    a.name.clone(),
                    [
                        crate::nav::kind_label(a.kind),
                        a.bank_name.as_str(),
                        a.owner.as_str(),
                    ]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" · "),
                    String::new(),
                    balance_text(a, money),
                    String::new(),
                    String::new(),
                ],
                negative: a.balance_cents < 0,
                unread: false,
            })
            .collect()
    };

    // Positions of one kind, merged by ISIN (or name) across accounts.
    let position_rows = |tangible: bool| -> Vec<Cells> {
        let mut merged: BTreeMap<String, Holding> = BTreeMap::new();
        for (aid, p) in &data.positions {
            if p.tangible != tangible || !counted.iter().any(|a| a.id == *aid) {
                continue;
            }
            let key = if p.holding.isin.is_empty() {
                p.holding.name.clone()
            } else {
                p.holding.isin.clone()
            };
            merged
                .entry(key)
                .and_modify(|m| {
                    m.quantity += p.holding.quantity;
                    m.value_cents += p.holding.value_cents;
                    m.purchase_price_cents = 0; // no meaningful average of unrelated lots
                    m.profit_loss_purchase_cents = match (
                        m.profit_loss_purchase_cents,
                        p.holding.profit_loss_purchase_cents,
                    ) {
                        (Some(a), Some(b)) => Some(a + b),
                        _ => None,
                    };
                    m.profit_loss_prev_day_cents = None;
                    m.prev_day_value_cents = None;
                })
                .or_insert_with(|| p.holding.clone());
        }
        let mut v: Vec<Holding> = merged.into_values().collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.value_cents));
        v.iter()
            .enumerate()
            .map(|(i, h)| position_row(i as i64, h, money, &|d| d.to_string()))
            .collect()
    };

    let (columns, rows): (Vec<&str>, Vec<Cells>) = match tab {
        WealthTab::Cash => (
            vec!["Konto", "Art", "", "Saldo", ""],
            account_rows(&|a| is_cash(data, a)),
        ),
        WealthTab::Securities => (POSITION_COLUMNS.to_vec(), position_rows(false)),
        WealthTab::Tangibles => (POSITION_COLUMNS.to_vec(), position_rows(true)),
        WealthTab::All => {
            let mut rows = account_rows(&|a| is_cash(data, a));
            rows.extend(position_rows(false));
            rows.extend(position_rows(true));
            (
                vec!["Bezeichnung", "Menge / Art", "Kurs", "Wert", "G/V"],
                rows,
            )
        }
    };

    WealthView {
        net_worth: incomplete(money(net), net_unknown),
        note,
        composition: comp,
        columns: columns.into_iter().map(String::from).collect(),
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eur(c: i64) -> String {
        format!("{c}€")
    }
    fn plain(d: &str) -> String {
        d.to_string()
    }

    fn holding(name: &str, isin: &str, qty: f64, value: i64) -> Holding {
        Holding {
            isin: isin.into(),
            wkn: String::new(),
            name: name.into(),
            quantity: qty,
            current_price_cents: if qty > 0.0 {
                (value as f64 / qty) as i64
            } else {
                0
            },
            purchase_price_cents: 0,
            value_cents: value,
            prev_day_price_cents: None,
            prev_day_value_cents: None,
            profit_loss_purchase_cents: None,
            profit_loss_purchase_rel: None,
            profit_loss_prev_day_cents: None,
            profit_loss_prev_day_rel: None,
            custody_type: String::new(),
            ..Default::default()
        }
    }

    fn tx(id: i64, date: &str, dir: SecurityDirection, value: i64) -> SecurityTransaction {
        SecurityTransaction {
            id,
            account_id: 1,
            external_id: String::new(),
            booking_date: date.into(),
            settlement_date: date.into(),
            isin: "DE1".into(),
            wkn: String::new(),
            name: "Fonds".into(),
            direction: dir,
            quantity: 2.0,
            price_cents: 100,
            currency: "EUR".into(),
            value_cents: value,
            fees_cents: 0,
            taxes_cents: 0,
            accrued_interest_cents: 0,
            fx_rate: None,
            booking_text: String::new(),
            net_only: false,
            cash_transaction_id: None,
        }
    }

    fn account(id: i64, kind: AccountKind, balance: i64) -> Account {
        crate::nav::testing::account(id, &format!("Konto {id}"), "Bank", kind, balance)
    }

    #[test]
    fn periods_start_on_the_right_day() {
        let t = "2026-11-16";
        assert_eq!(Period::All.start(t), None);
        assert_eq!(Period::Year.start(t).as_deref(), Some("2025-11-16"));
        assert_eq!(Period::ThisYear.start(t).as_deref(), Some("2026-01-01"));
        assert_eq!(Period::Quarter.start(t).as_deref(), Some("2026-08-16"));
        assert_eq!(Period::Month.start(t).as_deref(), Some("2026-10-16"));
        // Month ends and year wrap.
        assert_eq!(
            Period::Month.start("2026-03-31").as_deref(),
            Some("2026-02-28")
        );
        assert_eq!(
            Period::Quarter.start("2026-02-10").as_deref(),
            Some("2025-11-10")
        );
        assert_eq!(
            Period::Year.start("2024-02-29").as_deref(),
            Some("2023-02-28")
        );
        assert_eq!(Period::Month.start("kaputt"), None);
        assert_eq!(Period::from_index(2), Period::ThisYear);
        assert_eq!(Period::from_index(-1), Period::All);
    }

    #[test]
    fn today_is_a_plausible_iso_date() {
        let t = today_iso();
        assert_eq!(t.len(), 10);
        assert!(parse_date(&t).is_some());
        assert!(t.as_str() >= "2025-01-01");
    }

    #[test]
    fn missing_figures_are_unavailable_not_zero() {
        let hs = vec![holding("A", "DE1", 1.0, 1000)];
        assert_eq!(unrealized_pl(&hs), None);
        assert_eq!(day_change(&hs), None);
        assert_eq!(distributions(&[], &None), None);
        assert_eq!(fees_and_taxes(&[], &None), None);
        assert_eq!(unrealized_pl(&[]), None);
        let k = kpi("X", None, true, &eur);
        assert_eq!(k.value, UNAVAILABLE);
        assert!(!k.negative);
    }

    #[test]
    fn unrealized_pl_uses_bank_figure_or_cost_basis() {
        let mut a = holding("A", "DE1", 2.0, 1200);
        a.profit_loss_purchase_cents = Some(-50);
        let mut b = holding("B", "DE2", 2.0, 1000);
        b.purchase_price_cents = 400; // cost 800 -> +200
        assert_eq!(unrealized_pl(&[a.clone(), b.clone()]), Some(150));
        // One position with neither: no partial sum.
        let c = holding("C", "DE3", 1.0, 100);
        assert_eq!(unrealized_pl(&[a, b, c]), None);
    }

    #[test]
    fn day_change_needs_every_position() {
        let mut a = holding("A", "DE1", 1.0, 1100);
        a.prev_day_value_cents = Some(1000);
        let mut b = holding("B", "DE2", 1.0, 480);
        b.profit_loss_prev_day_cents = Some(-20);
        assert_eq!(day_change(&[a.clone(), b]), Some(80));
        assert_eq!(day_change(&[a, holding("C", "DE3", 1.0, 5)]), None);
    }

    #[test]
    fn distributions_and_fees_follow_the_period() {
        let mut fee = tx(3, "2026-09-20", SecurityDirection::Fee, -500);
        fee.fees_cents = 0;
        let mut buy = tx(4, "2026-11-01", SecurityDirection::Buy, -10_000);
        buy.fees_cents = 99;
        buy.taxes_cents = 10;
        let txs = vec![
            tx(1, "2025-03-01", SecurityDirection::Dividend, 700),
            tx(2, "2026-11-05", SecurityDirection::Dividend, 300),
            fee,
            buy,
        ];
        assert_eq!(distributions(&txs, &None), Some(1000));
        let start = Period::Month.start("2026-11-16");
        assert_eq!(distributions(&txs, &start), Some(300));
        assert_eq!(fees_and_taxes(&txs, &None), Some(500 + 99 + 10));
        assert_eq!(fees_and_taxes(&txs, &start), Some(99 + 10));
        // Transactions exist but none in the period: a real zero, not "n/a".
        let later = Period::Month.start("2027-06-01");
        assert_eq!(distributions(&txs, &later), Some(0));
    }

    #[test]
    fn tax_refund_is_excluded_from_fees_and_taxes_and_shows_as_inflow() {
        let tax = tx(1, "2026-11-02", SecurityDirection::Tax, 1_840);
        let refund = tx(2, "2026-11-03", SecurityDirection::TaxRefund, 4_200);
        assert_eq!(fees_and_taxes(&[tax, refund.clone()], &None), Some(1_840));
        let row = activity_row(&refund, &eur, &plain);
        assert_eq!(row.cells[1], "Steuererstattung");
        assert_eq!(row.cells[4], "4200€");
        assert!(!row.negative);
    }

    #[test]
    fn composition_orders_and_ignores_negatives() {
        let c = composition(
            vec![
                ("B".into(), 300, "#111111".into()),
                ("A".into(), 700, "#222222".into()),
                ("Schuld".into(), -50, "#333333".into()),
            ],
            &eur,
        );
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].label, "A");
        assert!((c[0].share - 0.7).abs() < 1e-6);
        assert_eq!(c[1].value, "300€");
        assert!(composition(vec![], &eur).is_empty());
    }

    #[test]
    fn depot_view_has_four_kpis_and_tables() {
        let mut h1 = holding("Welt-ETF", "DE1", 10.0, 5000);
        h1.profit_loss_purchase_cents = Some(400);
        let h2 = holding("Anleihe", "DE2", 1.0, 1000);
        let data = DepotData {
            account: account(1, AccountKind::Brokerage, 6000),
            holdings: vec![(h1, AssetClass::Equity), (h2, AssetClass::Bond)],
            transactions: vec![
                tx(1, "2026-11-01", SecurityDirection::Buy, 5000),
                tx(2, "2026-11-10", SecurityDirection::Dividend, 25),
            ],
        };
        let v = depot_view(&data, Period::All, "2026-11-16", &eur, &plain);
        assert_eq!(v.total, "6000€");
        assert_eq!(v.kpis.len(), 4);
        // G/V is incomplete (one position without it), day change missing: both unavailable.
        assert_eq!(v.kpis[0].value, UNAVAILABLE);
        assert_eq!(v.kpis[1].value, UNAVAILABLE);
        assert_eq!(v.kpis[2].value, "25€");
        assert_eq!(v.kpis[3].value, "0€");
        assert_eq!(v.composition.len(), 2);
        assert_eq!(v.composition[0].label, "Aktien");
        assert_eq!(v.positions.len(), 2);
        assert!(v.positions[0].cells[0].starts_with("Welt-ETF"));
        assert_eq!(v.positions[0].cells[1], "10");
        // Activities: newest first, a purchase is an outflow.
        assert_eq!(v.activities[0].cells[1], "Ausschüttung");
        assert_eq!(v.activities[1].cells[1], "Kauf");
        assert!(v.activities[1].negative);
    }

    #[test]
    fn depot_period_limits_activities() {
        let data = DepotData {
            account: account(1, AccountKind::Brokerage, 0),
            holdings: vec![],
            transactions: vec![
                tx(1, "2024-01-01", SecurityDirection::Buy, 100),
                tx(2, "2026-11-10", SecurityDirection::Buy, 100),
            ],
        };
        assert_eq!(
            depot_view(&data, Period::All, "2026-11-16", &eur, &plain)
                .activities
                .len(),
            2
        );
        assert_eq!(
            depot_view(&data, Period::Month, "2026-11-16", &eur, &plain)
                .activities
                .len(),
            1
        );
        // No positions: the header falls back to the account balance.
        let v = depot_view(&data, Period::All, "2026-11-16", &eur, &plain);
        assert_eq!(v.total, "0€");
        assert!(v.composition.is_empty());
    }

    #[test]
    fn tangible_account_without_transactions_shows_unavailable_flows() {
        let data = DepotData {
            account: account(2, AccountKind::Cash, 9000),
            holdings: vec![(holding("Goldmünze", "", 3.0, 9000), AssetClass::Commodity)],
            transactions: vec![],
        };
        let v = depot_view(&data, Period::All, "2026-11-16", &eur, &plain);
        assert_eq!(v.kpis[2].value, UNAVAILABLE);
        assert_eq!(v.kpis[3].value, UNAVAILABLE);
        assert_eq!(v.composition[0].label, "Rohstoffe");
    }

    #[test]
    fn privacy_masks_only_the_named_cells() {
        let mut c = Cells {
            id: 1,
            cells: [
                "Name".into(),
                "Art".into(),
                "".into(),
                "5".into(),
                "".into(),
                "".into(),
            ],
            negative: false,
            unread: false,
        };
        c.mask(&[0, 2, 9], false);
        assert_eq!(c.cells[0], "Name");
        c.mask(&[0, 2, 9], true);
        assert_eq!(c.cells[0], crate::daily::MASK);
        assert_eq!(c.cells[1], "Art");
        // An empty cell stays empty.
        assert_eq!(c.cells[2], "");
    }

    #[test]
    fn quantities_read_german() {
        assert_eq!(quantity_text(10.0), "10");
        assert_eq!(quantity_text(0.5), "0,5");
        assert_eq!(quantity_text(1.23456), "1,2346");
    }

    fn wealth_data() -> WealthData {
        let mut loan = account(4, AccountKind::Loan, -20_000);
        loan.initial_balance_cents = Some(50_000);
        let mut usd = account(5, AccountKind::Checking, 777);
        usd.currency = "USD".into();
        let mut off = account(6, AccountKind::Checking, 999);
        off.in_total = false;
        WealthData {
            accounts: vec![
                account(1, AccountKind::Checking, 10_000),
                account(2, AccountKind::Brokerage, 0),
                account(3, AccountKind::Cash, 3000),
                loan,
                usd,
                off,
            ],
            tangible_account_ids: vec![3],
            positions: vec![
                (
                    2,
                    WealthPosition {
                        holding: holding("Welt-ETF", "DE1", 4.0, 8000),
                        tangible: false,
                    },
                ),
                (
                    2,
                    WealthPosition {
                        holding: holding("Welt-ETF", "DE1", 1.0, 2000),
                        tangible: false,
                    },
                ),
                (
                    3,
                    WealthPosition {
                        holding: holding("Gold", "", 2.0, 3000),
                        tangible: true,
                    },
                ),
            ],
        }
    }

    #[test]
    fn wealth_header_sums_classes_and_subtracts_loans() {
        let v = wealth_view(&wealth_data(), WealthTab::All, &eur);
        // 10000 cash + 10000 securities + 3000 tangibles - 20000 loan.
        assert_eq!(v.net_worth, "3000€");
        let labels: Vec<&str> = v.composition.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["Cash", "Wertpapiere", "Sachwerte"]);
        assert!(v.note.contains("Darlehen: 20000€"));
        assert!(v.note.contains("1 Konto/Konten in Fremdwährung"));
    }

    #[test]
    fn wealth_tabs_filter_rows_and_merge_positions() {
        let d = wealth_data();
        let cash = wealth_view(&d, WealthTab::Cash, &eur);
        assert_eq!(cash.rows.len(), 1);
        assert_eq!(cash.rows[0].cells[0], "Konto 1");
        let sec = wealth_view(&d, WealthTab::Securities, &eur);
        // Same ISIN in two lots: one aggregated row of 5 units and 10000.
        assert_eq!(sec.rows.len(), 1);
        assert_eq!(sec.rows[0].cells[1], "5");
        assert_eq!(sec.rows[0].cells[3], "10000€");
        let tan = wealth_view(&d, WealthTab::Tangibles, &eur);
        assert_eq!(tan.rows.len(), 1);
        assert_eq!(tan.rows[0].cells[0], "Gold");
        let all = wealth_view(&d, WealthTab::All, &eur);
        assert_eq!(all.rows.len(), 3);
        assert_eq!(WealthTab::from_index(3), WealthTab::Tangibles);
        assert_eq!(DepotTab::from_index(1), DepotTab::Activities);
    }

    #[test]
    fn unknown_balances_mark_cash_debts_and_net_worth_incomplete() {
        // account 1: cash, 2: depot with positions, 4: loan
        let view = |unknown: &[i64]| {
            let mut d = wealth_data();
            for a in d.accounts.iter_mut().filter(|a| unknown.contains(&a.id)) {
                a.balance_unknown = true;
                a.balance_cents = 0;
            }
            let mut savings = account(7, AccountKind::Savings, 500);
            if unknown.contains(&7) {
                savings.balance_unknown = true;
                savings.balance_cents = 0;
            }
            d.accounts.push(savings);
            wealth_view(&d, WealthTab::All, &eur)
        };
        let share = |v: &WealthView, label: &str| {
            let s = v.composition.iter().find(|s| s.label == label);
            s.unwrap().value.clone()
        };

        let v = view(&[1]);
        assert_eq!(v.net_worth, "-6500€ (unvollständig)");
        assert_eq!(share(&v, "Cash"), "500€ (unvollständig)");
        assert_eq!(share(&v, "Wertpapiere"), "10000€");
        assert!(v.note.contains("Darlehen: 20000€. "));
        let row = v.rows.iter().find(|r| r.cells[0] == "Konto 1").unwrap();
        assert_eq!(row.cells[3], "—");

        let v = view(&[4]);
        assert_eq!(v.net_worth, "23500€ (unvollständig)");
        assert_eq!(share(&v, "Cash"), "10500€");
        assert!(v.note.contains("Darlehen: 0€ (unvollständig). "));

        // a class without a known amount is named in the note
        let v = view(&[1, 7]);
        assert!(v.composition.iter().all(|s| s.label != "Cash"));
        assert!(v.note.contains("Cash: 0€ (unvollständig). "));

        // neither a depot valued by its positions nor accounts outside the sums count
        let v = view(&[2, 5, 6]);
        assert_eq!(v.net_worth, "3500€");
        assert_eq!(share(&v, "Wertpapiere"), "10000€");
    }

    #[test]
    fn private_mode_hides_an_unknown_balance_like_an_amount() {
        let hidden = |_: i64| crate::daily::MASK.to_string();
        let view = |unknown: bool| {
            let mut d = wealth_data();
            for a in &mut d.accounts {
                a.balance_cents = 0;
                a.balance_unknown = unknown;
            }
            let depot = DepotData {
                account: d.accounts[1].clone(),
                holdings: vec![],
                transactions: vec![],
            };
            let depot = depot_view(&depot, Period::All, "2026-11-16", &hidden, &plain);
            (wealth_view(&d, WealthTab::All, &hidden), depot.total)
        };
        assert_eq!(view(true), view(false));
    }

    #[test]
    fn a_position_without_a_value_leaves_the_depot_incomplete() {
        let gap = holding("Ohne Kurs", "DE9", 0.0, 0);
        let mut d = wealth_data();
        d.positions.push((
            2,
            WealthPosition {
                holding: gap.clone(),
                tangible: false,
            },
        ));
        let securities = |v: &WealthView| {
            let s = v.composition.iter().find(|s| s.label == "Wertpapiere");
            s.unwrap().value.clone()
        };
        // the bank reported the total: nothing is missing
        let v = wealth_view(&d, WealthTab::All, &eur);
        assert_eq!(v.net_worth, "3000€");
        assert_eq!(securities(&v), "10000€");
        d.accounts[1].balance_unknown = true;
        let v = wealth_view(&d, WealthTab::All, &eur);
        assert_eq!(v.net_worth, "3000€ (unvollständig)");
        assert_eq!(securities(&v), "10000€ (unvollständig)");

        let mut data = DepotData {
            account: d.accounts[1].clone(),
            holdings: vec![
                (holding("Welt-ETF", "DE1", 1.0, 5000), AssetClass::Equity),
                (gap, AssetClass::Equity),
            ],
            transactions: vec![],
        };
        let total = |d: &DepotData| depot_view(d, Period::All, "2026-11-16", &eur, &plain).total;
        assert_eq!(total(&data), "5000€ (unvollständig)");
        data.holdings.pop();
        assert_eq!(total(&data), "5000€");
    }

    #[test]
    fn a_depot_without_positions_and_balance_shows_no_zero() {
        let mut data = DepotData {
            account: account(1, AccountKind::Brokerage, 0),
            holdings: vec![],
            transactions: vec![],
        };
        let total = |d: &DepotData| depot_view(d, Period::All, "2026-11-16", &eur, &plain).total;
        assert_eq!(total(&data), "0€");
        data.account.balance_unknown = true;
        assert_eq!(total(&data), "—");
    }

    #[test]
    fn empty_wealth_is_zero_with_no_bars() {
        let v = wealth_view(
            &WealthData {
                accounts: vec![],
                tangible_account_ids: vec![],
                positions: vec![],
            },
            WealthTab::All,
            &eur,
        );
        assert_eq!(v.net_worth, "0€");
        assert!(v.composition.is_empty());
        assert!(v.rows.is_empty());
    }
}
