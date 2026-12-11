//! Distributions of depots over time: sums by month and by security, gross, taxes and net,
//! and the payment rhythm of each security, all from the stored `dividend` rows of
//! `security_transactions` (#314). Nothing is converted: every currency is its own group
//! (#569), EUR first.
//!
//! Taxes and fees are the ones the bank booked on the distribution itself. Separate tax
//! lines (`direction = 'tax'`) belong to no single distribution and stay out.

use std::collections::{BTreeMap, HashSet};

use crate::error::CoreError;
use crate::vault::Vault;

/// Gross, withheld taxes, fees and what was paid out. Taxes and fees are positive costs.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DistributionAmounts {
    pub gross_cents: i64,
    pub taxes_cents: i64,
    pub fees_cents: i64,
    /// Gross minus taxes and fees.
    pub net_cents: i64,
    pub count: u32,
}

impl DistributionAmounts {
    fn add(&mut self, p: &Payment) {
        self.gross_cents += p.gross_cents;
        self.taxes_cents += p.taxes_cents;
        self.fees_cents += p.fees_cents;
        self.net_cents += p.net_cents();
        self.count += 1;
    }
}

/// How often a security pays, read from the gaps between its payments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DistributionRhythm {
    Monthly,
    Quarterly,
    SemiAnnual,
    Annual,
    /// Paid more than once, but without a steady gap.
    Irregular,
    /// Only one payment so far.
    Unknown,
}

/// One month (`YYYY-MM`) of one currency.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DistributionMonth {
    pub month: String,
    pub amounts: DistributionAmounts,
}

/// What one security paid in one month: the parts of a stacked month bar.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DistributionCell {
    pub month: String,
    /// [`DistributionSecurity::key`].
    pub security_key: String,
    pub amounts: DistributionAmounts,
}

/// One security that paid in the period.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DistributionSecurity {
    /// ISIN, else WKN, else the name.
    pub key: String,
    pub isin: String,
    /// The name of its newest payment.
    pub name: String,
    /// In the period.
    pub amounts: DistributionAmounts,
    /// From every payment of the chosen depots, not only the period's.
    pub rhythm: DistributionRhythm,
    pub last_date: String,
    pub last_net_cents: i64,
}

/// All distributions of the period in one currency.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DistributionCurrency {
    pub currency: String,
    pub amounts: DistributionAmounts,
    /// Months with a payment, oldest first.
    pub months: Vec<DistributionMonth>,
    /// By month (oldest first), then by security key.
    pub cells: Vec<DistributionCell>,
    /// Largest net first.
    pub securities: Vec<DistributionSecurity>,
}

/// A stored distribution row, reduced to what the summary needs.
#[derive(Debug, Clone, Default)]
pub(crate) struct Payment {
    pub date: String,
    pub isin: String,
    pub wkn: String,
    pub name: String,
    pub currency: String,
    pub gross_cents: i64,
    pub taxes_cents: i64,
    pub fees_cents: i64,
}

impl Payment {
    fn net_cents(&self) -> i64 {
        self.gross_cents - self.taxes_cents - self.fees_cents
    }

    fn key(&self) -> &str {
        [&self.isin, &self.wkn, &self.name]
            .into_iter()
            .find(|s| !s.is_empty())
            .map_or("", |s| s.as_str())
    }
}

/// Payments closer than this count as one (two depots, a correction).
const SAME_PAYMENT_DAYS: i64 = 14;
/// Only the newest gaps decide, so a changed rhythm shows soon.
const RHYTHM_GAPS: usize = 6;

/// Reads the rhythm from payment dates (ISO, oldest first): the median of the newest gaps.
pub(crate) fn rhythm(dates: &[&str]) -> DistributionRhythm {
    let mut events: Vec<jiff::civil::Date> = Vec::new();
    for d in dates.iter().filter_map(|d| crate::dates::parse_iso(d)) {
        match events.last() {
            Some(&last) if crate::dates::days_between(last, d) < SAME_PAYMENT_DAYS => {}
            _ => events.push(d),
        }
    }
    let mut gaps: Vec<i64> = events
        .windows(2)
        .map(|w| crate::dates::days_between(w[0], w[1]))
        .collect();
    if gaps.is_empty() {
        return DistributionRhythm::Unknown;
    }
    let mut newest = gaps.split_off(gaps.len().saturating_sub(RHYTHM_GAPS));
    newest.sort_unstable();
    match newest[newest.len() / 2] {
        25..=40 => DistributionRhythm::Monthly,
        75..=105 => DistributionRhythm::Quarterly,
        160..=200 => DistributionRhythm::SemiAnnual,
        330..=400 => DistributionRhythm::Annual,
        _ => DistributionRhythm::Irregular,
    }
}

/// Sums `payments` (oldest first) whose date lies in `from..=to` (ISO, empty = open).
/// Rhythm and last payment look at all of them.
pub(crate) fn summarize(payments: &[Payment], from: &str, to: &str) -> Vec<DistributionCurrency> {
    let in_period = |d: &str| (from.is_empty() || d >= from) && (to.is_empty() || d <= to);
    let mut out: BTreeMap<(bool, &str), DistributionCurrency> = BTreeMap::new();
    for p in payments.iter().filter(|p| in_period(&p.date)) {
        let c = out
            .entry((p.currency != "EUR", p.currency.as_str()))
            .or_insert_with(|| DistributionCurrency {
                currency: p.currency.clone(),
                amounts: DistributionAmounts::default(),
                months: Vec::new(),
                cells: Vec::new(),
                securities: Vec::new(),
            });
        c.amounts.add(p);
        let month = p.date.get(..7).unwrap_or(&p.date);
        if c.months.last().is_none_or(|m| m.month != month) {
            c.months.push(DistributionMonth {
                month: month.to_string(),
                amounts: DistributionAmounts::default(),
            });
        }
        c.months.last_mut().expect("pushed").amounts.add(p);
        match c
            .cells
            .iter_mut()
            .find(|x| x.month == month && x.security_key == p.key())
        {
            Some(x) => x.amounts.add(p),
            None => {
                let mut amounts = DistributionAmounts::default();
                amounts.add(p);
                c.cells.push(DistributionCell {
                    month: month.to_string(),
                    security_key: p.key().to_string(),
                    amounts,
                });
            }
        }
        match c.securities.iter_mut().find(|s| s.key == p.key()) {
            Some(s) => s.amounts.add(p),
            None => {
                let mut amounts = DistributionAmounts::default();
                amounts.add(p);
                c.securities.push(DistributionSecurity {
                    key: p.key().to_string(),
                    isin: p.isin.clone(),
                    name: String::new(),
                    amounts,
                    rhythm: DistributionRhythm::Unknown,
                    last_date: String::new(),
                    last_net_cents: 0,
                });
            }
        }
    }
    let mut result: Vec<DistributionCurrency> = out.into_values().collect();
    for c in &mut result {
        c.cells
            .sort_by(|a, b| (&a.month, &a.security_key).cmp(&(&b.month, &b.security_key)));
        for s in &mut c.securities {
            let all: Vec<&Payment> = payments
                .iter()
                .filter(|p| p.currency == c.currency && p.key() == s.key)
                .collect();
            let dates: Vec<&str> = all.iter().map(|p| p.date.as_str()).collect();
            s.rhythm = rhythm(&dates);
            if let Some(last) = all.last() {
                s.name = last.name.clone();
                s.last_date = last.date.clone();
                s.last_net_cents = last.net_cents();
            }
        }
        c.securities.sort_by(|a, b| {
            b.amounts
                .net_cents
                .cmp(&a.amounts.net_cents)
                .then_with(|| a.name.cmp(&b.name))
        });
    }
    result
}

#[uniffi::export]
impl Vault {
    /// Distributions of the depots `account_ids` (empty: all) booked in `from..=to`
    /// (ISO dates, empty = open end), one group per currency, EUR first.
    pub fn distribution_summary(
        &self,
        account_ids: Vec<i64>,
        from: String,
        to: String,
    ) -> Result<Vec<DistributionCurrency>, CoreError> {
        for (name, bound) in [("from", &from), ("to", &to)] {
            if !bound.is_empty()
                && crate::dates::parse_iso(bound).is_none_or(|d| crate::dates::iso(d) != *bound)
            {
                return Err(CoreError::InvalidInput {
                    message: format!("{name}: kein Datum (JJJJ-MM-TT): {bound}"),
                });
            }
        }
        let db = self.db()?;
        let mut q = db.prepare(
            "SELECT s.account_id, s.booking_date, s.isin, s.wkn, s.name, s.currency,
                    s.value_cents, s.taxes_cents, s.fees_cents
             FROM security_transactions s
             JOIN accounts a ON a.id = s.account_id AND a.deleted_ms IS NULL
             WHERE s.direction = 'dividend' AND s.deleted_ms IS NULL AND s.booking_date <> ''
             ORDER BY s.booking_date, s.id",
        )?;
        let wanted: HashSet<i64> = account_ids.into_iter().collect();
        let mut payments = Vec::new();
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            if !wanted.is_empty() && !wanted.contains(&r.get::<_, i64>(0)?) {
                continue;
            }
            let currency: String = r.get(5)?;
            payments.push(Payment {
                date: r.get(1)?,
                isin: r.get(2)?,
                wkn: r.get(3)?,
                name: r.get(4)?,
                currency: if currency.is_empty() {
                    "EUR".into()
                } else {
                    currency
                },
                gross_cents: r.get(6)?,
                taxes_cents: r.get(7)?,
                fees_cents: r.get(8)?,
            });
        }
        Ok(summarize(&payments, &from, &to))
    }
}

#[cfg(test)]
mod tests;
