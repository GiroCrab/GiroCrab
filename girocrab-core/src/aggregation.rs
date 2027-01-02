//! Adds up the bookings of a filter per group: which entries count, on which side and in which
//! currency, and how many bookings they come from. What a group is, its name and the order of
//! the groups are the caller's (`grouping.rs`).

use std::collections::HashMap;
use std::hash::Hash;

use crate::error::CoreError;
use crate::models::{BookingFilter, FlowSide, KpiSide, kpi_side};
use crate::vault::Vault;
use crate::vault::bookings::{GroupedEntry, net_currency, totals_set};

/// Counts bookings whose entries follow each other.
#[derive(Default)]
struct Distinct {
    last: Option<i64>,
    count: u32,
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

/// What the entries of one group add up to.
#[derive(Default)]
pub(crate) struct Tally {
    bookings: Distinct,
    sum: i64,
    /// Date and id of the newest booking.
    newest: (String, i64),
}

impl Tally {
    fn add(&mut self, e: &GroupedEntry<'_>, cents: i64) {
        self.bookings.add(e.booking_id);
        self.sum += cents;
        if (e.date, e.booking_id) > (self.newest.0.as_str(), self.newest.1) {
            self.newest.0.clear();
            self.newest.0.push_str(e.date);
            self.newest.1 = e.booking_id;
        }
    }

    /// Bookings with an entry in the group; a split booking counts once.
    pub(crate) fn booking_count(&self) -> u32 {
        self.bookings.count
    }

    /// Money of the asked side, positive; refunds reduce expenses.
    pub(crate) fn sum_cents(&self) -> i64 {
        self.sum
    }

    pub(crate) fn newest_booking(&self) -> i64 {
        self.newest.1
    }
}

/// What `Vault::aggregate_bookings` adds up.
pub(crate) struct Aggregation<K> {
    /// Only groups with an entry on the asked side.
    pub(crate) groups: HashMap<K, Tally>,
    /// Bookings that count on neither side with any entry.
    pub(crate) neutral_count: u32,
    /// Bookings left out because their currency is not the one of the sums (#569).
    pub(crate) other_currency_count: u32,
}

impl Vault {
    /// Adds up the entries of `filter` that count on `side`, each in the group `key` names.
    /// A side in `filter` drops entries before anything is counted, the neutral ones included.
    pub(crate) fn aggregate_bookings<K: Eq + Hash>(
        &self,
        db: &rusqlite::Connection,
        filter: &BookingFilter,
        side: FlowSide,
        key: impl Fn(&GroupedEntry<'_>) -> K,
    ) -> Result<Aggregation<K>, CoreError> {
        let scope = totals_set(db, filter)?;
        let currency = net_currency(db, filter)?;
        let sign = match side {
            FlowSide::Expenses => -1,
            FlowSide::Income => 1,
        };
        let (mut neutral, mut other_currency) = (Neutral::default(), Distinct::default());
        let mut groups: HashMap<K, Tally> = HashMap::new();
        self.visit_kept_entries(db, filter, |e| {
            if !scope.has(e.account_id) {
                return;
            }
            // also within one account: a loan lists rates paid in another currency
            if !e.currency.is_empty() && !e.currency.eq_ignore_ascii_case(&currency) {
                other_currency.add(e.booking_id);
                return;
            }
            neutral.see(e.booking_id, kpi_side(e.flow, e.share) == KpiSide::Neutral);
            if side.holds(e.flow, e.share) {
                groups.entry(key(&e)).or_default().add(&e, sign * e.share);
            }
        })?;
        Ok(Aggregation {
            groups,
            neutral_count: neutral.count,
            other_currency_count: other_currency.count,
        })
    }
}
