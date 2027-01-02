//! Adds up the bookings of a filter per period and group: which entries count, as what and in
//! which currency, and how many bookings they come from. The periods, what a group is, its name
//! and the order of the groups are the caller's (`grouping.rs`).

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

use crate::error::CoreError;
use crate::merchants::FlowKind;
use crate::models::{BookingFilter, FlowSide, KpiSide, kpi_side};
use crate::vault::Vault;
use crate::vault::bookings::{GroupedEntry, net_currency, totals_set};

/// Counts bookings whose entries follow each other.
#[derive(Default)]
pub(crate) struct Distinct {
    last: Option<i64>,
    pub(crate) count: u32,
}

impl Distinct {
    fn add(&mut self, id: i64) {
        if self.last != Some(id) {
            self.last = Some(id);
            self.count += 1;
        }
    }
}

/// Counts bookings with neutral entries only; the entries of a booking follow each other.
#[derive(Default)]
struct Neutral {
    last: Option<i64>,
    is_counted: bool,
    count: u32,
}

impl Neutral {
    fn see(&mut self, id: i64, is_neutral: bool) {
        if self.last != Some(id) {
            self.last = Some(id);
            self.is_counted = is_neutral;
            self.count += u32::from(is_neutral);
        } else if self.is_counted && !is_neutral {
            self.is_counted = false;
            self.count -= 1;
        }
    }
}

/// A period with both days in it. Its bounds work like `date_from` and `date_to` of a
/// `BookingFilter`, so it holds the bookings that filter lists; an empty one is open.
#[derive(Clone, Copy, Default)]
pub(crate) struct DateSpan<'a> {
    pub(crate) from: &'a str,
    pub(crate) to: &'a str,
}

impl DateSpan<'_> {
    fn holds(&self, date: &str) -> bool {
        self.from <= date && (self.to.is_empty() || date <= self.to)
    }
}

/// One figure: its money and the bookings it comes from.
#[derive(Default)]
pub(crate) struct Measure {
    bookings: Distinct,
    sum: i64,
    /// Date and id of the newest booking.
    newest: (String, i64),
}

impl Measure {
    fn add(&mut self, e: &GroupedEntry<'_>, cents: i64) {
        self.bookings.add(e.booking_id);
        self.sum += cents;
        if (e.date, e.booking_id) > (self.newest.0.as_str(), self.newest.1) {
            self.newest.0.clear();
            self.newest.0.push_str(e.date);
            self.newest.1 = e.booking_id;
        }
    }

    /// Bookings with an entry in it; a split booking counts once.
    pub(crate) fn booking_count(&self) -> u32 {
        self.bookings.count
    }

    pub(crate) fn sum_cents(&self) -> i64 {
        self.sum
    }
}

/// What the entries of a selection add up to. A split booking can be in several measures, so
/// their counts do not add up to a number of bookings.
#[derive(Default)]
pub(crate) struct Sums {
    pub(crate) income: Measure,
    /// Spending and loan instalments, positive. Refunds reduce it, also below zero.
    pub(crate) expenses: Measure,
    /// Money put into investments, positive. Sale proceeds are neutral and do not reduce it.
    pub(crate) invested: Measure,
    /// Bookings in `expenses` or `invested`.
    outflows: Distinct,
}

/// `Sums` of one side.
pub(crate) struct SideSums {
    pub(crate) booking_count: u32,
    pub(crate) sum_cents: i64,
    pub(crate) newest_booking: i64,
}

impl Sums {
    fn add(&mut self, e: &GroupedEntry<'_>, side: KpiSide) {
        match side {
            KpiSide::Neutral => {}
            KpiSide::Income => self.income.add(e, e.share),
            KpiSide::Expense => {
                self.outflows.add(e.booking_id);
                let measure = match e.flow {
                    FlowKind::Investment => &mut self.invested,
                    _ => &mut self.expenses,
                };
                measure.add(e, -e.share);
            }
        }
    }

    /// The sums as `FlowSide` splits them: what is invested is an expense there.
    pub(crate) fn side(&self, side: FlowSide) -> SideSums {
        let (expenses, invested) = (&self.expenses, &self.invested);
        match side {
            FlowSide::Income => SideSums {
                booking_count: self.income.booking_count(),
                sum_cents: self.income.sum_cents(),
                newest_booking: self.income.newest.1,
            },
            FlowSide::Expenses => SideSums {
                booking_count: self.outflows.count,
                sum_cents: expenses.sum_cents() + invested.sum_cents(),
                newest_booking: (&expenses.newest).max(&invested.newest).1,
            },
        }
    }
}

/// What `Vault::aggregate_bookings` adds up.
pub(crate) struct Aggregation<K> {
    /// The only currency added up (`net_currency`), in upper case; the same for every period.
    pub(crate) currency: String,
    /// One for every asked period, in their order.
    pub(crate) spans: Vec<SpanSums<K>>,
}

/// What one period adds up to.
pub(crate) struct SpanSums<K> {
    /// The whole selection: a booking in several groups counts once.
    pub(crate) total: Sums,
    /// Only groups with an entry that counts.
    pub(crate) groups: HashMap<K, Sums>,
    neutral: Neutral,
    /// Bookings left out because their currency is not the one of the sums (#569), by that
    /// currency in upper case.
    pub(crate) other_currencies: BTreeMap<String, Distinct>,
}

impl<K> SpanSums<K> {
    fn new() -> Self {
        Self {
            total: Sums::default(),
            groups: HashMap::new(),
            neutral: Neutral::default(),
            other_currencies: BTreeMap::new(),
        }
    }

    /// Bookings that count on neither side with any entry.
    pub(crate) fn neutral_count(&self) -> u32 {
        self.neutral.count
    }

    /// All bookings of `other_currencies`; the parts of a split one share its currency.
    pub(crate) fn other_currency_count(&self) -> u32 {
        self.other_currencies.values().map(|d| d.count).sum()
    }
}

impl Vault {
    /// Adds up the entries of `filter`, each in the group `key` names, for every period of
    /// `spans`. Each is what its period gives alone, also where they overlap. The dates of
    /// `filter` apply, too; they also limit what is read. A side in `filter` drops entries
    /// before anything is counted, the neutral ones included.
    pub(crate) fn aggregate_bookings<K: Eq + Hash>(
        &self,
        db: &rusqlite::Connection,
        filter: &BookingFilter,
        spans: &[DateSpan<'_>],
        key: impl Fn(&GroupedEntry<'_>) -> K,
    ) -> Result<Aggregation<K>, CoreError> {
        let scope = totals_set(db, filter)?;
        let mut out = Aggregation {
            currency: net_currency(db, filter)?.to_ascii_uppercase(),
            spans: spans.iter().map(|_| SpanSums::new()).collect(),
        };
        // which periods hold the day of the last entry, looked up again when the day changes
        let periods_of = |day: &str, at: &mut Vec<usize>| {
            at.clear();
            at.extend((0..spans.len()).filter(|&i| spans[i].holds(day)));
        };
        let (mut day, mut at) = (String::new(), Vec::new());
        periods_of(&day, &mut at);
        self.visit_kept_entries(db, filter, |e| {
            if !scope.has(e.account_id) {
                return;
            }
            // also within one account: a loan lists rates paid in another currency
            let is_other =
                !e.currency.is_empty() && !e.currency.eq_ignore_ascii_case(&out.currency);
            let side = kpi_side(e.flow, e.share);
            if day != e.date {
                day.clear();
                day.push_str(e.date);
                periods_of(&day, &mut at);
            }
            for &i in &at {
                let sums = &mut out.spans[i];
                if is_other {
                    let currency = e.currency.to_ascii_uppercase();
                    let bookings = sums.other_currencies.entry(currency).or_default();
                    bookings.add(e.booking_id);
                    continue;
                }
                sums.neutral.see(e.booking_id, side == KpiSide::Neutral);
                if side != KpiSide::Neutral {
                    sums.total.add(&e, side);
                    sums.groups.entry(key(&e)).or_default().add(&e, side);
                }
            }
        })?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
