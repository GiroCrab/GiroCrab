//! Value history of the Vermögen view (#3728): the series of `Vault::wealth_history` as path
//! commands for the Slint `Path` element. All amounts come ready from the core; the stack only
//! adds up heights for drawing, never amounts for display.

use std::fmt::Write;
use std::sync::Mutex;

use girocrab_core::{CurrencyWealthHistory, DailyBalance, DepotValuePoint, WealthHistoryPoint};
use slint::{ModelRc, SharedString, VecModel};

use crate::daily::mask;
use crate::portfolio::{WealthTab, today_iso};
use crate::views_ui::depot_chart::range_period;
use crate::{MainWindow, WealthLayer, hex_color};

const W: f32 = 1000.0;
const H: f32 = 100.0;
/// Colours of the stacked parts (cash, card credit in the cash colour, securities, tangibles).
const COLORS: [&str; 4] = ["#14B8A6", "#14B8A6", "#3B82F6", "#F59E0B"];
const LIABILITY_COLOR: &str = "#EF4444";

/// Asset class of a series; the index is the legend entry (`wealth-series`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Cash,
    Securities,
    Tangibles,
}

impl Class {
    pub fn from_index(i: i32) -> Option<Self> {
        match i {
            0 => Some(Self::Cash),
            1 => Some(Self::Securities),
            2 => Some(Self::Tangibles),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        ["Cash", "Wertpapiere", "Sachwerte"][self as usize]
    }
}

/// One day: the values per class as the core delivers them (`WealthHistoryPoint`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Day {
    pub date: String,
    pub cash: i64,
    pub card: i64,
    pub securities: i64,
    pub tangibles: i64,
    /// <= 0
    pub liabilities: i64,
    pub net: i64,
    pub covered: u32,
    pub total: u32,
}

impl Day {
    fn from_core(p: WealthHistoryPoint) -> Self {
        Self {
            date: p.date,
            cash: p.cash_cents,
            card: p.card_credit_cents,
            securities: p.securities_cents,
            tangibles: p.tangibles_cents,
            liabilities: p.liabilities_cents,
            net: p.net_cents,
            covered: p.covered_depots,
            total: p.total_depots,
        }
    }
    /// Stacked parts bottom to top: cash, card credit (cash colour), securities, tangibles.
    fn parts(&self) -> [i64; 4] {
        [self.cash, self.card, self.securities, self.tangibles]
    }
    fn of(&self, c: Class) -> i64 {
        match c {
            Class::Cash => self.cash,
            Class::Securities => self.securities,
            Class::Tangibles => self.tangibles,
        }
    }
}

/// The loaded series, written by the load worker and read by `render`. The class tabs have
/// their own core series; `Day` carries their value in the field of the class.
#[derive(Debug, Clone, Default)]
pub struct History {
    pub all: Vec<Day>,
    pub cash: Vec<Day>,
    pub securities: Vec<Day>,
    pub tangibles: Vec<Day>,
    /// Net value of the last day per foreign currency (cents of that currency, never summed).
    pub other: Vec<(String, i64)>,
}

impl Day {
    /// A day of a class-tab series: the value sits in the class's field (and `net`).
    fn series(date: String, value: i64, set: fn(&mut Day, i64)) -> Self {
        let mut d = Day {
            date,
            net: value,
            ..Day::default()
        };
        set(&mut d, value);
        d
    }
}

impl History {
    pub fn from_core(
        all: Vec<WealthHistoryPoint>,
        cash: Vec<DailyBalance>,
        securities: Vec<DepotValuePoint>,
        tangibles: Vec<DailyBalance>,
        other: Vec<CurrencyWealthHistory>,
    ) -> Self {
        let balances = |v: Vec<DailyBalance>, set: fn(&mut Day, i64)| -> Vec<Day> {
            v.into_iter()
                .map(|b| Day::series(b.date, b.balance_cents, set))
                .collect()
        };
        let securities = securities
            .into_iter()
            .map(|p| Day {
                covered: p.covered_depots,
                total: p.total_depots,
                ..Day::series(p.date, p.value_cents, |d, v| d.securities = v)
            })
            .collect();
        Self {
            all: all.into_iter().map(Day::from_core).collect(),
            cash: balances(cash, |d, v| d.cash = v),
            securities,
            tangibles: balances(tangibles, |d, v| d.tangibles = v),
            other: other
                .into_iter()
                .filter_map(|c| Some((c.currency, c.points.last()?.net_cents)))
                .collect(),
        }
    }
}

static HISTORY: Mutex<Option<History>> = Mutex::new(None);

pub fn store(h: History) {
    *HISTORY.lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
}

/// One drawn layer: a filled area (`line == false`) or the stroke of the top line.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub path: String,
    pub color_hex: &'static str,
    pub line: bool,
}

#[derive(Debug, PartialEq)]
pub struct Chart {
    pub layers: Vec<Layer>,
    pub top_cents: i64,
    pub bottom_cents: i64,
}

/// "Nur Summe": the days reduced to the total the core delivers (`net_cents`: Windows has no
/// switch for liabilities, so always "Nettovermögen"). No class stack, no liabilities area,
/// so `chart` draws the line only and `readout` names only date and total.
pub fn sum_only(days: &[Day]) -> Vec<Day> {
    days.iter()
        .map(|d| Day {
            date: d.date.clone(),
            net: d.net,
            covered: d.covered,
            total: d.total,
            ..Day::default()
        })
        .collect()
}

/// "Alles" with a selected class shows the rows of that class's tab (the legend filter).
pub fn effective_tab(tab: WealthTab, series: i32) -> WealthTab {
    match (tab, series) {
        (WealthTab::All, 0) => WealthTab::Cash,
        (WealthTab::All, 1) => WealthTab::Securities,
        (WealthTab::All, 2) => WealthTab::Tangibles,
        _ => tab,
    }
}

/// Whether stack part `part` (see `Day::parts`) is drawn: all without a filter, otherwise the
/// part of the class. Card credit belongs to no filter, like on the Cash tab.
fn shown(only: Option<Class>, part: usize) -> bool {
    matches!(
        (only, part),
        (None, _)
            | (Some(Class::Cash), 0)
            | (Some(Class::Securities), 2)
            | (Some(Class::Tangibles), 3)
    )
}

/// Stacked areas (cash, securities, tangibles), liabilities below zero and a line: the net
/// value, or the top of the stack of the selected class. Layers without a value are left out.
pub fn chart(days: &[Day], only: Option<Class>) -> Option<Chart> {
    if days.is_empty() {
        return None;
    }
    // Cumulative upper edge per part (hidden parts add nothing).
    let tops: Vec<[i64; 4]> = days
        .iter()
        .map(|d| {
            let mut t = [0; 4];
            let mut acc = 0;
            for (i, v) in d.parts().into_iter().enumerate() {
                acc += if shown(only, i) { v } else { 0 };
                t[i] = acc;
            }
            t
        })
        .collect();
    let line: Vec<i64> = days
        .iter()
        .zip(&tops)
        .map(|(d, t)| if only.is_some() { t[3] } else { d.net })
        .collect();
    let liab: Vec<i64> = days
        .iter()
        .map(|d| if only.is_some() { 0 } else { d.liabilities })
        .collect();
    // every edge of the stack counts: a negative cash day reaches below zero
    let edges = || tops.iter().flatten().copied();
    let hi = edges().chain(line.iter().copied()).max()?;
    let lo = edges()
        .chain(liab.iter().copied())
        .chain(line.iter().copied())
        .min()?;
    let (top, bottom) = (hi.max(0), lo.min(0));
    let (top, bottom) = if top == bottom {
        (top + 100, bottom)
    } else {
        (top, bottom)
    };
    let span = (top - bottom) as f32;
    let n = days.len();
    let x = |i: usize| {
        if n == 1 {
            W / 2.0
        } else {
            i as f32 * W / (n - 1) as f32
        }
    };
    let y = |v: i64| H - (v - bottom) as f32 / span * H;
    let area = |upper: &dyn Fn(usize) -> i64, lower: &dyn Fn(usize) -> i64| {
        let mut p = String::new();
        for i in 0..n {
            let _ = write!(
                p,
                "{} {:.1} {:.1} ",
                if i == 0 { 'M' } else { 'L' },
                x(i),
                y(upper(i))
            );
        }
        for i in (0..n).rev() {
            let _ = write!(p, "L {:.1} {:.1} ", x(i), y(lower(i)));
        }
        p.push('Z');
        p
    };
    let mut layers = Vec::new();
    if n > 1 {
        for part in 0..4 {
            let below = |i: usize| if part == 0 { 0 } else { tops[i][part - 1] };
            if shown(only, part) && (0..n).any(|i| tops[i][part] != below(i)) {
                layers.push(Layer {
                    path: area(&|i| tops[i][part], &below),
                    color_hex: COLORS[part],
                    line: false,
                });
            }
        }
        if liab.iter().any(|v| *v != 0) {
            layers.push(Layer {
                path: area(&|_| 0, &|i| liab[i]),
                color_hex: LIABILITY_COLOR,
                line: false,
            });
        }
    }
    let mut path = String::new();
    if n == 1 {
        let (a, b) = ((x(0) - 4.0).max(0.0), (x(0) + 4.0).min(W));
        let _ = write!(path, "M {a:.1} {0:.1} L {b:.1} {0:.1}", y(line[0]));
    } else {
        for (i, v) in line.iter().enumerate() {
            let _ = write!(
                path,
                "{} {:.1} {:.1} ",
                if i == 0 { 'M' } else { 'L' },
                x(i),
                y(*v)
            );
        }
        path.pop();
    }
    layers.push(Layer {
        path,
        color_hex: "#0a84ff",
        line: true,
    });
    Some(Chart {
        layers,
        top_cents: top,
        bottom_cents: bottom,
    })
}

/// "Stand …" of the last day: the net value, or the value of the selected class, with a note
/// when fewer depots than exist stand behind the securities.
pub fn readout(
    days: &[Day],
    only: Option<Class>,
    money: &dyn Fn(i64) -> String,
    date: &dyn Fn(&str) -> String,
) -> String {
    let Some(last) = days.last() else {
        return "Keine Werte im Zeitraum".into();
    };
    let (label, value) = match only {
        None => ("Nettovermögen", last.net),
        Some(c) => (c.label(), last.of(c)),
    };
    let mut s = format!("Stand {}: {label} {}", date(&last.date), money(value));
    if only.is_none() && last.liabilities != 0 {
        let _ = write!(s, " · Verbindlichkeiten {}", money(last.liabilities));
    }
    if matches!(only, None | Some(Class::Securities)) && last.covered < last.total {
        let _ = write!(
            s,
            " · Wertpapiere: {} von {} Depots erfasst",
            last.covered, last.total
        );
    }
    s
}

/// `Zusätzlich: 1.200,00 $ · 300,00 CHF`: the net value per other currency, "" when there is
/// none; masked in privacy mode like the other amounts.
pub fn extra_line(
    other: &[(String, i64)],
    money: &dyn Fn(i64, &str) -> String,
    privacy: bool,
) -> String {
    if other.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = other
        .iter()
        .map(|(cur, cents)| mask(&money(*cents, cur), privacy))
        .collect();
    format!("Zusätzlich: {}", parts.join(" · "))
}

/// Draws the series of `tab` (with the legend selection `series` on "Alles"); amounts go
/// through `money` (masked in privacy mode).
pub fn render(
    win: &MainWindow,
    tab: WealthTab,
    series: i32,
    money: &dyn Fn(i64) -> String,
    date: &dyn Fn(&str) -> String,
    privacy: bool,
) {
    let guard = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    let all: &[Day] = match (tab, guard.as_ref()) {
        (WealthTab::All, Some(h)) => &h.all,
        (WealthTab::Cash, Some(h)) => &h.cash,
        (WealthTab::Securities, Some(h)) => &h.securities,
        (WealthTab::Tangibles, Some(h)) => &h.tangibles,
        _ => &[],
    };
    let sum = tab == WealthTab::All && win.get_wealth_style() == 1;
    let only = match tab {
        WealthTab::All if sum => None,
        WealthTab::All => Class::from_index(series),
        WealthTab::Cash => Some(Class::Cash),
        WealthTab::Securities => Some(Class::Securities),
        WealthTab::Tangibles => Some(Class::Tangibles),
    };
    let start = range_period(win.get_wealth_chart_range()).start(&today_iso());
    let days = &all[start.map_or(0, |s| all.partition_point(|d| d.date < s))..];
    let summed;
    let days = if sum {
        summed = sum_only(days);
        &summed[..]
    } else {
        days
    };
    // privacy mode: the plotted values are amounts too, so nothing is drawn (the ticks and the
    // readout are masked by `money`)
    let (layers, ticks) = match chart(days, only) {
        Some(c) if privacy => {
            let mid = c.bottom_cents + (c.top_cents - c.bottom_cents) / 2;
            let ticks = [c.top_cents, mid, c.bottom_cents].map(|v| SharedString::from(money(v)));
            (Vec::new(), ticks.to_vec())
        }
        Some(c) => {
            let mid = c.bottom_cents + (c.top_cents - c.bottom_cents) / 2;
            let ticks = [c.top_cents, mid, c.bottom_cents].map(|v| SharedString::from(money(v)));
            let layers = c
                .layers
                .into_iter()
                .map(|l| WealthLayer {
                    path: l.path.into(),
                    color: hex_color(l.color_hex).unwrap_or_default(),
                    line: l.line,
                })
                .collect::<Vec<_>>();
            (layers, ticks.to_vec())
        }
        None => (Vec::new(), Vec::new()),
    };
    win.set_wealth_chart_shown(!all.is_empty());
    win.set_wealth_layers(ModelRc::new(VecModel::from(layers)));
    win.set_wealth_chart_ticks(ModelRc::new(VecModel::from(ticks)));
    win.set_wealth_chart_readout(readout(days, only, money, date).into());
    let extra = match (tab, guard.as_ref()) {
        (WealthTab::All, Some(h)) => extra_line(&h.other, &crate::money, privacy),
        _ => String::new(),
    };
    win.set_wealth_chart_extra(extra.into());
}

/// Forgets the series and empties the chart (after locking).
pub fn reset(win: &MainWindow) {
    *HISTORY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    win.set_wealth_chart_shown(false);
    win.set_wealth_layers(ModelRc::default());
    win.set_wealth_chart_ticks(ModelRc::default());
    win.set_wealth_chart_readout(SharedString::new());
    win.set_wealth_chart_extra(SharedString::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(date: &str, cash: i64, sec: i64, liab: i64) -> Day {
        Day {
            date: date.into(),
            cash,
            securities: sec,
            liabilities: liab,
            net: cash + sec + liab,
            covered: 1,
            total: 2,
            ..Day::default()
        }
    }

    #[test]
    fn empty_series_has_no_chart_and_readout_masks_amounts() {
        assert_eq!(chart(&[], None), None);
        let s = readout(&[], None, &|c| c.to_string(), &|d| d.to_string());
        assert_eq!(s, "Keine Werte im Zeitraum");
        let days = [day("2026-11-02", 100, 300, -50)];
        let masked = |_: i64| "•••".to_string();
        let s = readout(&days, None, &masked, &|d| d.to_string());
        assert_eq!(
            s,
            "Stand 2026-11-02: Nettovermögen ••• · Verbindlichkeiten ••• · Wertpapiere: 1 von 2 Depots erfasst"
        );
        assert!(!s.contains("350"));
    }

    #[test]
    fn stacks_classes_and_puts_liabilities_below_zero() {
        let days = [
            day("2026-11-01", 100, 100, -50),
            day("2026-11-02", 100, 300, -50),
        ];
        let c = chart(&days, None).unwrap();
        // cash, securities, liabilities, net line; no tangibles layer without a value.
        assert_eq!(c.layers.len(), 4);
        assert!(c.layers[3].line);
        assert_eq!((c.bottom_cents, c.top_cents), (-50, 400));
        let only = chart(&days, Some(Class::Securities)).unwrap();
        assert_eq!(only.layers.len(), 2);
        assert_eq!((only.bottom_cents, only.top_cents), (0, 300));
    }

    #[test]
    fn class_tab_series_carry_their_value_and_depot_coverage() {
        let h = History::from_core(
            vec![],
            vec![DailyBalance {
                date: "2026-11-02".into(),
                balance_cents: 500,
            }],
            vec![DepotValuePoint {
                date: "2026-11-02".into(),
                value_cents: 700,
                covered_depots: 1,
                total_depots: 2,
                coverage_changed: false,
            }],
            vec![],
            vec![],
        );
        let money = |c: i64| c.to_string();
        let r = readout(&h.cash, Some(Class::Cash), &money, &|d| d.to_string());
        assert_eq!(r, "Stand 2026-11-02: Cash 500");
        let r = readout(&h.securities, Some(Class::Securities), &money, &|d| {
            d.to_string()
        });
        assert!(r.ends_with("Wertpapiere 700 · Wertpapiere: 1 von 2 Depots erfasst"));
        assert_eq!(
            chart(&h.securities, Some(Class::Securities))
                .unwrap()
                .top_cents,
            700
        );
        assert!(chart(&h.tangibles, Some(Class::Tangibles)).is_none());
    }

    #[test]
    fn extra_line_lists_currencies_and_masks() {
        let m = |c: i64, cur: &str| format!("{c} {cur}");
        assert_eq!(extra_line(&[], &m, false), "");
        let o = [("CHF".to_string(), 300), ("USD".to_string(), 120)];
        assert_eq!(extra_line(&o, &m, false), "Zusätzlich: 300 CHF · 120 USD");
        assert!(!extra_line(&o, &m, true).contains("300"));
    }

    #[test]
    fn negative_cash_stays_inside_the_range() {
        // cash −100 €, Sachwerte 200 €: the cash edge at −100 € is part of the range
        let d = Day {
            date: "2026-01-01".into(),
            cash: -10_000,
            tangibles: 20_000,
            net: 10_000,
            ..Day::default()
        };
        let c = chart(
            &[
                d.clone(),
                Day {
                    date: "2026-01-02".into(),
                    ..d
                },
            ],
            None,
        )
        .unwrap();
        assert_eq!(c.bottom_cents, -10_000);
        assert_eq!(c.top_cents, 10_000);
    }

    #[test]
    fn sum_only_draws_one_line_with_the_total() {
        let days = [
            day("2026-11-01", 100, 100, -50),
            day("2026-11-02", 100, 300, -50),
        ];
        let sum = sum_only(&days);
        let c = chart(&sum, None).unwrap();
        assert_eq!(c.layers.len(), 1);
        assert!(c.layers[0].line);
        assert_eq!((c.bottom_cents, c.top_cents), (0, 350));
        let r = readout(&sum, None, &|c| c.to_string(), &|d| d.to_string());
        assert_eq!(
            r,
            "Stand 2026-11-02: Nettovermögen 350 · Wertpapiere: 1 von 2 Depots erfasst"
        );
    }

    #[test]
    fn legend_filter_picks_the_tab_and_leaves_card_credit_out_of_cash() {
        assert_eq!(effective_tab(WealthTab::All, 1), WealthTab::Securities);
        assert_eq!(effective_tab(WealthTab::All, -1), WealthTab::All);
        assert_eq!(effective_tab(WealthTab::Cash, 2), WealthTab::Cash);
        // Card credit of 40 on top of cash 100: the Cash filter shows 100 in line and readout.
        let mut d = day("2026-11-02", 100, 0, 0);
        d.card = 40;
        d.net = 140;
        let c = chart(&[d.clone(), d.clone()], Some(Class::Cash)).unwrap();
        assert_eq!(c.top_cents, 100);
        let r = readout(&[d.clone()], Some(Class::Cash), &|c| c.to_string(), &|d| {
            d.to_string()
        });
        assert_eq!(r, "Stand 2026-11-02: Cash 100");
        assert_eq!(chart(&[d.clone(), d], None).unwrap().top_cents, 140);
    }
}
