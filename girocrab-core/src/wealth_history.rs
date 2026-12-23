//! Total wealth history: cash, securities, tangibles and liabilities per day, composed from
//! the existing series (no own SQL).

use crate::error::CoreError;
use crate::models::*;
use crate::vault::Vault;

type Series = Vec<(String, i64)>;

/// Merges four date-ascending series into one point per date (the sorted union of all dates).
/// A series keeps its last known value on dates between its first and last point and
/// contributes 0 before its first and after its last point (a depot series ends when its
/// depots are archived, #2781). Order: cash, securities, tangibles, liabilities.
pub(crate) fn merge_series(series: [Series; 4]) -> Vec<WealthHistoryPoint> {
    let mut dates: Vec<&str> = series
        .iter()
        .flat_map(|s| s.iter().map(|(d, _)| d.as_str()))
        .collect();
    dates.sort_unstable();
    dates.dedup();
    let mut cursor = [0usize; 4];
    let mut last = [0i64; 4];
    dates
        .into_iter()
        .map(|date| {
            for (i, s) in series.iter().enumerate() {
                while let Some((d, v)) = s.get(cursor[i]) {
                    if d.as_str() > date {
                        break;
                    }
                    last[i] = *v;
                    cursor[i] += 1;
                }
                if s.last().is_some_and(|(d, _)| d.as_str() < date) {
                    last[i] = 0;
                }
            }
            WealthHistoryPoint {
                date: date.to_string(),
                cash_cents: last[0],
                securities_cents: last[1],
                tangibles_cents: last[2],
                liabilities_cents: last[3],
            }
        })
        .collect()
}

#[uniffi::export]
impl Vault {
    /// Daily wealth by class, oldest first, for the last `days` days (at least 1; `0` counts as
    /// 1, like `depot_value_history`). Unlike `balance_history`, an empty id list means NONE of
    /// that class (not "all"): pass exactly the accounts/items that belong to each class.
    /// `cash_ids` and `liability_ids` are booking-based accounts (aggregate archive cutoff);
    /// Sachwerte and depot accounts and accounts in another currency than EUR (#569) are
    /// dropped from them, so nothing is counted twice. `depot_ids` are depots (EUR only);
    /// `item_ids` are Sachwerte items.
    /// Liabilities are the sum over `liability_ids` of each account's negative balance per day.
    pub fn wealth_history(
        &self,
        cash_ids: Vec<i64>,
        depot_ids: Vec<i64>,
        item_ids: Vec<i64>,
        liability_ids: Vec<i64>,
        days: u32,
    ) -> Result<Vec<WealthHistoryPoint>, CoreError> {
        let days = days.max(1);
        let (booked, depots) = self.eur_booked_and_depot_ids()?;
        let cash_ids: Vec<i64> = cash_ids
            .into_iter()
            .filter(|i| booked.contains(i))
            .collect();
        let liability_ids: Vec<i64> = liability_ids
            .into_iter()
            .filter(|i| booked.contains(i))
            .collect();
        let depot_ids: Vec<i64> = depot_ids
            .into_iter()
            .filter(|i| depots.contains(i))
            .collect();
        let balances = |ids: Vec<i64>| -> Result<Series, CoreError> {
            if ids.is_empty() {
                return Ok(vec![]);
            }
            Ok(self
                .balance_history_aggregate(ids, days)?
                .into_iter()
                .map(|p| (p.date, p.balance_cents))
                .collect())
        };
        let cash = balances(cash_ids)?;
        // clamp per account like the app's liabilities (a card credit is no debt)
        let mut debt = std::collections::BTreeMap::<String, i64>::new();
        for id in liability_ids {
            for (d, v) in balances(vec![id])? {
                *debt.entry(d).or_default() += v.min(0);
            }
        }
        let liabilities: Series = debt.into_iter().collect();
        let securities = if depot_ids.is_empty() {
            vec![]
        } else {
            self.depot_value_history_aggregate(depot_ids, days)?
                .into_iter()
                .map(|p| (p.date, p.value_cents))
                .collect()
        };
        let tangibles = if item_ids.is_empty() {
            vec![]
        } else {
            self.asset_items_history(item_ids, days)?
                .into_iter()
                .map(|p| (p.date, p.balance_cents))
                .collect()
        };
        Ok(merge_series([cash, securities, tangibles, liabilities]))
    }
}

impl Vault {
    /// EUR accounts whose balance history comes from bookings (not Sachwerte, not depots), and
    /// EUR depots that are not Sachwerte accounts.
    fn eur_booked_and_depot_ids(&self) -> Result<(Vec<i64>, Vec<i64>), CoreError> {
        let tangible = crate::assets::tangible_account_ids(&*self.db()?)?;
        let (mut booked, mut depots) = (vec![], vec![]);
        for a in self.list_accounts()? {
            if a.currency != "EUR" || tangible.contains(&a.id) {
                continue;
            }
            if a.kind == AccountKind::Brokerage {
                depots.push(a.id);
            } else {
                booked.push(a.id);
            }
        }
        Ok((booked, depots))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[(&str, i64)]) -> Series {
        v.iter().map(|(d, c)| (d.to_string(), *c)).collect()
    }

    #[test]
    fn merge_carries_forward_and_zero_fills_before_start() {
        let out = merge_series([
            s(&[("2025-01-02", 100), ("2025-01-04", 150)]),
            s(&[("2025-01-03", 50)]),
            vec![],
            s(&[("2025-01-01", -10), ("2025-01-04", -5)]),
        ]);
        let rows: Vec<_> = out
            .iter()
            .map(|p| {
                (
                    p.date.as_str(),
                    p.cash_cents,
                    p.securities_cents,
                    p.tangibles_cents,
                    p.liabilities_cents,
                )
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                ("2025-01-01", 0, 0, 0, -10),
                ("2025-01-02", 100, 0, 0, -10),
                ("2025-01-03", 100, 50, 0, -10),
                ("2025-01-04", 150, 0, 0, -5),
            ]
        );
        assert!(merge_series([vec![], vec![], vec![], vec![]]).is_empty());
    }

    #[test]
    fn merge_drops_a_series_after_its_last_point() {
        let out = merge_series([
            s(&[("2025-01-01", 100), ("2025-01-03", 100)]),
            s(&[("2025-01-01", 50)]),
            vec![],
            vec![],
        ]);
        let sec: Vec<i64> = out.iter().map(|p| p.securities_cents).collect();
        assert_eq!(sec, vec![50, 0]);
    }
}
