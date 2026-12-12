//! The positions of the three demo depots and their buys and sales over the years, priced on each
//! depot's market path (`super::demo_depot_levels`). Holdings, activities and the value history
//! are all derived from here, so they agree: a position holds its buys minus its sales, bought at
//! the price of the day, and is worth the shares held on a day at that day's price.
//!
//! Every security here was issued or listed before its first buy (dates as of December 2026):
//! iShares Core MSCI World 2009, Vanguard FTSE All-World (USD Dist) 2012, Xtrackers EUR Overnight 2007,
//! iShares Core MSCI EM IMI 2014, Bund 2032 on 14 January 2022 (bought 120 days ago), Xetra-Gold 2007,
//! the stocks and Bitcoin/Ether long before.

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

/// How far the market paths reach back, in days; the oldest buy is a little younger.
pub(super) const HISTORY_DAYS: usize = 1700;
/// The Einzeltitel-Depot is fetched since a little over a year; its values before come from an import.
pub(super) const SINGLES_CONNECTED: i64 = 400;

pub(super) struct Position {
    pub account: &'static str,
    /// Empty for crypto, whose ticker stands in the WKN.
    pub isin: &'static str,
    pub wkn: &'static str,
    pub name: &'static str,
    /// Shares held today: its buys minus its sales (0: sold).
    pub quantity: f64,
    /// Price today, cents.
    pub price: i64,
    /// How much of the depot's moves the price follows.
    beta: f64,
    /// Its own drift: its price relative to the path at the start of the history (below 1: it did
    /// better than the depot).
    tilt: f64,
    /// Daily volatility of its own moves, besides the depot's (0: it follows the path only).
    idio: f64,
    /// A money market fund: no path, a rate paid out day by day.
    accrual: bool,
}

const fn pos(
    account: &'static str,
    (isin, wkn, name): (&'static str, &'static str, &'static str),
    quantity: f64,
    price: i64,
    beta: f64,
    tilt: f64,
    idio: f64,
    accrual: bool,
) -> Position {
    Position {
        account,
        isin,
        wkn,
        name,
        quantity,
        price,
        beta,
        tilt,
        idio,
        accrual,
    }
}

const W: &str = "demo-depot";
const E: &str = "demo-einzeltitel";
const K: &str = "demo-krypto";

/// In order of the holdings: the Welt-Depot's second position has a gap in its history, the
/// Einzeltitel-Depot's last one (gold) no history at all; the emerging-markets ETF is sold.
#[rustfmt::skip] // a table: one position per line
pub(super) const POSITIONS: &[Position] = &[
    pos(W, ("IE00B4L5Y983", "A0RPWH", "iShares Core MSCI World UCITS ETF USD (Acc)"), 140.0, 104_25, 1.0, 1.0, 0.001, false),
    pos(W, ("IE00B3RBWM25", "A1JX52", "Vanguard FTSE All-World UCITS ETF USD (Dist)"), 50.0, 107_00, 1.0, 0.97, 0.001, false),
    pos(W, ("LU0290358497", "DBX0AN", "Xtrackers II EUR Overnight Rate Swap UCITS ETF 1C (Acc)"), 20.0, 146_50, 0.0, 1.0, 0.0, true),
    pos(W, ("IE00BKM4GZ66", "A111X9", "iShares Core MSCI EM IMI UCITS ETF USD (Acc)"), 0.0, 30_00, 1.1, 1.1, 0.004, false),
    pos(E, ("DE0007236101", "723610", "Siemens AG"), 15.0, 180_00, 1.0, 0.95, 0.010, false),
    pos(E, ("US0378331005", "865985", "Apple Inc."), 12.0, 210_00, 1.1, 0.95, 0.013, false),
    pos(E, ("DE0007164600", "716460", "SAP SE"), 10.0, 240_00, 1.0, 0.75, 0.013, false),
    pos(E, ("US5949181045", "870747", "Microsoft Corp."), 6.0, 400_00, 1.0, 0.9, 0.011, false),
    pos(E, ("DE0008404005", "840400", "Allianz SE"), 8.0, 285_00, 0.8, 0.95, 0.009, false),
    pos(E, ("DE0001102580", "110258", "Bundesrepublik Deutschland Anleihe 2032"), 20.0, 85_50, 0.02, 0.98, 0.0010, false),
    pos(E, ("DE000A0S9GB0", "A0S9GB", "Xetra-Gold"), 30.0, 78_00, 0.0, 0.62, 0.004, false),
    pos(K, ("", "BTC", "Bitcoin"), 0.05, 88_000_00, 1.0, 1.0, 0.004, false),
    pos(K, ("", "ETH", "Ethereum"), 0.8, 2_250_00, 1.1, 4.0, 0.015, false),
];

impl Position {
    /// Its place among the positions of its depot.
    pub fn index(&self) -> usize {
        POSITIONS
            .iter()
            .filter(|p| p.account == self.account)
            .position(|p| p.code() == self.code())
            .unwrap_or(0)
    }

    /// The ISIN, else the ticker.
    pub fn code(&self) -> &'static str {
        if self.isin.is_empty() {
            self.wkn
        } else {
            self.isin
        }
    }

    /// The price on each day (`[ago]`, cents, not rounded; exactly `price` today). A money market
    /// fund earns a rate on every trading day. Anything else follows the depot's path `levels`
    /// (weekends stand still on it) with a drift and moves of its own: a random walk that is pulled
    /// back over the months, and now and then a jump.
    pub fn series(&self, levels: &[f64]) -> Vec<f64> {
        let k = self.index() as u64;
        let mut state = 0x6E1D_0F00_u64 ^ (k + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut next = move || -> f64 {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            (z >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut log = vec![0.0_f64; HISTORY_DAYS + 1];
        if !self.accrual {
            log[HISTORY_DAYS] = self.beta * levels[HISTORY_DAYS].ln();
        }
        let mut own = 0.0_f64;
        for ago in (0..HISTORY_DAYS).rev() {
            let moved = levels[ago] != levels[ago + 1];
            log[ago] = log[ago + 1];
            if !moved {
                continue;
            }
            if self.accrual {
                // about 1 % a year at first, then 3 %, lately a little less
                let rate = match ago {
                    1250.. => 0.010,
                    750.. => 0.032,
                    _ => 0.024,
                };
                log[ago] += rate / 252.0;
            } else {
                let gauss = (next() + next() + next() + next() - 2.0) * 3.0_f64.sqrt();
                own = own * 0.996 + self.idio * gauss;
                // the odd company news
                if self.idio >= 0.008 && next() < 0.004 {
                    own += (0.04 + 0.05 * next()) * if next() < 0.5 { -1.0 } else { 1.0 };
                }
                log[ago] = self.beta * levels[ago].ln() + own;
            }
        }
        let today = log[0];
        let tilt = self.tilt.ln() / HISTORY_DAYS as f64;
        (0..=HISTORY_DAYS)
            .map(|ago| self.price as f64 * (log[ago] - today + tilt * ago as f64).exp())
            .collect()
    }
}

/// A buy (`quantity` > 0) or sale of `POSITIONS[pos]`.
pub(super) struct Trade {
    pub pos: usize,
    pub ago: i64,
    pub quantity: f64,
    pub price: i64,
    pub value: i64,
    pub fees: i64,
    /// Settled this many days after the trade (0: not shown).
    pub settle_after: i64,
    pub text: &'static str,
}

/// Easter Sunday (Gregorian calendar).
fn easter(year: i16) -> Option<Date> {
    let y = i32::from(year);
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    Date::new(year, (n / 31) as i8, (n % 31 + 1) as i8).ok()
}

/// Whether the German exchanges are open: not on weekends or their holidays.
pub(super) fn is_trading_day(d: Date) -> bool {
    let weekend = matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday);
    let fixed = matches!(
        (d.month(), d.day()),
        (1, 1) | (5, 1) | (12, 24..=26) | (12, 31)
    );
    // Good Friday and Easter Monday
    let movable =
        easter(d.year()).is_some_and(|e| matches!(crate::dates::days_between(e, d), -2 | 1));
    !(weekend || fixed || movable)
}

/// `ago` moved forward to the next trading day (itself if it is one); negative while that day is
/// still to come.
fn trading_day(today: Date, mut ago: i64) -> i64 {
    while !is_trading_day(today - crate::dates::days(ago)) {
        ago -= 1;
    }
    ago
}

/// The day `n` trading days after `ago`, as days ago: the value date of a trade.
pub(super) fn settled(today: Date, mut ago: i64, n: i64) -> i64 {
    for _ in 0..n {
        ago = trading_day(today, ago - 1);
    }
    ago
}

/// A savings plan on day `dom` of a month, `months` back from this month: carried out on the next
/// trading day; `None` while that is still to come.
fn plan_day(today: Date, dom: i8, months: i64) -> Option<i64> {
    let month = today.first_of_month().checked_sub(months.months()).ok()?;
    let ago = crate::dates::days_between(month.with().day(dom).build().ok()?, today);
    let ago = trading_day(today, ago);
    (ago >= 0).then_some(ago)
}

/// A savings plan: `pos` on day `dom` of a month, from `since` months back to `until` months back
/// (`0`: still running), without the months of `pause`. `steps`: from this many months back on, this
/// many euros (the first match counts).
pub(super) struct Plan {
    pub pos: usize,
    dom: i8,
    since: i64,
    until: i64,
    pause: Option<(i64, i64)>,
    steps: &'static [(i64, i64)],
}

pub(super) const PLANS: &[Plan] = &[
    // Welt-Depot: iShares on the 1st, Vanguard on the 15th; 50 €, later 100 €, the last 14 months
    // 250 €; three months paused
    Plan {
        pos: 0,
        dom: 1,
        since: 54,
        until: 0,
        pause: Some((32, 34)),
        steps: &[(41, 50), (15, 100), (0, 250)],
    },
    Plan {
        pos: 1,
        dom: 15,
        since: 49,
        until: 0,
        pause: Some((32, 34)),
        steps: &[(41, 50), (15, 100), (0, 250)],
    },
    // Einzeltitel-Depot: Siemens ended 9 months ago (inactive), Allianz still runs
    Plan {
        pos: 4,
        dom: 1,
        since: 40,
        until: 9,
        pause: None,
        steps: &[(28, 25), (0, 50)],
    },
    Plan {
        pos: 8,
        dom: 15,
        since: 24,
        until: 0,
        pause: None,
        steps: &[(15, 25), (0, 50)],
    },
];

/// Every plan execution: (position, days ago, euros).
fn plans(today: Date) -> Vec<(usize, i64, i64)> {
    let mut out = Vec::new();
    for plan in PLANS {
        for months in (plan.until..=plan.since).rev() {
            if plan
                .pause
                .is_some_and(|(from, to)| (from..=to).contains(&months))
            {
                continue;
            }
            let euros = plan.steps.iter().find(|s| months >= s.0).map_or(0, |s| s.1);
            if let Some(ago) = plan_day(today, plan.dom, months) {
                out.push((plan.pos, ago, euros));
            }
        }
    }
    out
}

/// All buys and sales of the demo depots, oldest first. `prices` are the price series of the
/// positions (`Position::series`).
pub(super) fn trades(today: Date, prices: &[Vec<f64>]) -> Vec<Trade> {
    let at = |pos: usize, ago: i64| -> i64 { prices[pos][ago as usize].round() as i64 };
    let mut out = Vec::new();
    // the savings plans at the price of the day
    let mut planned = vec![0.0_f64; POSITIONS.len()];
    for (pos, ago, euros) in plans(today) {
        let price = at(pos, ago);
        let quantity = (euros as f64 * 100.0 / price as f64 * 10_000.0).round() / 10_000.0;
        planned[pos] += quantity;
        out.push(Trade {
            pos,
            ago,
            quantity,
            price,
            value: euros * 100,
            fees: 0,
            settle_after: 0,
            text: "Sparplan",
        });
    }
    // Siemens and Allianz: whole shares bought one-off; the first plan execution is the one that
    // makes up the exact holding (a first, odd amount)
    for (pos, singles) in [(4_usize, 4.0_f64), (8, 3.0)] {
        let first = out
            .iter_mut()
            .filter(|t| t.pos == pos)
            .max_by_key(|t| t.ago)
            .unwrap();
        let others = planned[pos] - first.quantity;
        first.quantity =
            ((POSITIONS[pos].quantity - singles - others) * 10_000.0).round() / 10_000.0;
        first.value = (first.quantity * first.price as f64).round() as i64;
    }
    let mut push = |pos: usize, ago: i64, quantity: f64, fees: i64, text: &'static str| {
        let ago = trading_day(today, ago);
        let price = at(pos, ago);
        out.push(Trade {
            pos,
            ago,
            quantity,
            price,
            value: (quantity.abs() * price as f64).round() as i64,
            fees,
            settle_after: 2,
            text,
        });
    };
    let rest = |pos: usize, planned: f64| {
        ((POSITIONS[pos].quantity - planned) * 10_000.0).round() / 10_000.0
    };
    // a one-off investment near the low of the weak stretch, and a partial sale: together with the
    // plans they make up today's holdings
    push(0, 703, rest(0, planned[0]), 1_00, "Einmalanlage");
    push(1, 233, rest(1, planned[1]), 1_00, "Teilverkauf");
    push(2, 611, 15.0, 1_00, "Kauf");
    push(2, 100, 10.0, 4_90, "Kauf");
    push(2, 40, -5.0, 1_50, "Verkauf");
    push(3, 1147, 40.0, 1_00, "Kauf");
    push(3, 738, 20.0, 1_00, "Kauf");
    push(3, 60, -60.0, 1_00, "Verkauf");
    // Einzeltitel-Depot: irregular buys over four years, buying more of some, one partial sale with
    // a gain; Siemens and Allianz are also bought by savings plan (the one-off buy makes up the rest)
    push(4, 1468, 3.0, 4_90, "Kauf");
    push(8, 982, 3.0, 4_90, "Kauf");
    for (pos, ago, quantity) in [
        (6, 1391, 6.0),
        (5, 1302, 8.0),
        (7, 1103, 4.0),
        (4, 731, 1.0),
        (7, 668, 2.0),
        (5, 512, 7.0),
        (6, 297, 4.0),
    ] {
        push(pos, ago, quantity, 4_90, "Kauf");
    }
    push(5, 45, -3.0, 4_90, "Verkauf");
    // the bond (no coupon, so no accrued interest; it hardly moves) and the gold ETC (a calm climb)
    push(9, 120, 20.0, 4_90, "Kauf");
    push(10, 1000, 30.0, 4_90, "Kauf");
    // Krypto-Depot: small buys in coins every few weeks, a larger one after the drop, one sale
    for (pos, ago, quantity) in [
        (11, 905, 0.004),
        (12, 897, 0.08),
        (11, 872, 0.0025),
        (12, 845, 0.05),
        (11, 818, 0.003),
        (12, 799, 0.06),
        (11, 744, 0.0035),
        (12, 733, 0.25),
        (11, 713, 0.02),
        (12, 612, 0.07),
        (11, 560, 0.003),
        (12, 478, 0.06),
        (11, 402, 0.0045),
        (12, 333, 0.08),
        (11, 255, 0.0025),
        (12, 209, 0.05),
        (11, 188, -0.006),
        (11, 131, 0.006),
        (12, 95, 0.1),
        (11, 47, 0.007),
    ] {
        let price = at(pos, ago);
        out.push(Trade {
            pos,
            ago,
            quantity,
            price,
            value: (quantity.abs() * price as f64).round() as i64,
            fees: 1_00,
            settle_after: 0,
            text: if quantity < 0.0 { "Verkauf" } else { "Kauf" },
        });
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.ago));
    out
}

/// Shares of each position held on each day (`[pos][ago]`), from the trades: one pass per position.
pub(super) fn held(trades: &[Trade]) -> Vec<Vec<f64>> {
    let mut on = vec![vec![0.0; HISTORY_DAYS + 1]; POSITIONS.len()];
    for t in trades {
        on[t.pos][t.ago as usize] += t.quantity;
    }
    for days in &mut on {
        for ago in (0..HISTORY_DAYS).rev() {
            days[ago] += days[ago + 1];
        }
        for q in days.iter_mut() {
            *q = (*q * 1e6).round() / 1e6;
        }
    }
    on
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `POSITIONS` is a `const`: a position has no fixed address, its place must not depend on it.
    #[test]
    fn a_position_knows_its_place_wherever_it_is_stored() {
        let copy = Position { ..POSITIONS[1] };
        assert_eq!(copy.index(), 1);
    }

    #[test]
    fn exchange_holidays_are_no_trading_days() {
        let closed = |y, m, d| !is_trading_day(jiff::civil::date(y, m, d));
        for (m, d) in [(1, 1), (4, 3), (4, 6), (5, 1), (12, 24), (12, 25), (12, 31)] {
            assert!(closed(2026, m, d), "{m}-{d}");
        }
        assert!(closed(2024, 3, 29) && closed(2025, 4, 21));
        // Whit Monday and the Day of German Unity are trading days on Xetra
        assert!(!closed(2026, 5, 25) && !closed(2025, 10, 3));
    }
}
