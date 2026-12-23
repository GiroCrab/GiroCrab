//! Total wealth history: cash, securities, tangibles and liabilities per day, composed from
//! the existing series (no own SQL).

use crate::error::CoreError;
use crate::models::*;
use crate::vault::Vault;

type Series = Vec<(String, i64)>;

/// Merges four date-ascending series into one point per date (the sorted union of all dates).
/// A series keeps its last known value on dates it has no point for and contributes 0 before
/// its first point. Order: cash, securities, tangibles, liabilities.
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
    /// Daily wealth by class, oldest first, for the last `days` days (`0` = whole history,
    /// as in `balance_history`). Unlike `balance_history`, an empty id list means NONE of that
    /// class (not "all"): pass exactly the accounts/items that belong to each class. `cash_ids`
    /// and `liability_ids` are non-Sachwerte accounts (booking balances, with the aggregate
    /// archive cutoff); `depot_ids` are depots; `item_ids` are Sachwerte items.
    /// Liabilities are the per-day aggregate balance of `liability_ids` limited to its negative
    /// part (`min(sum, 0)`); per-account clamping is not available from the aggregate.
    pub fn wealth_history(
        &self,
        cash_ids: Vec<i64>,
        depot_ids: Vec<i64>,
        item_ids: Vec<i64>,
        liability_ids: Vec<i64>,
        days: u32,
    ) -> Result<Vec<WealthHistoryPoint>, CoreError> {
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
        let liabilities = balances(liability_ids)?
            .into_iter()
            .map(|(d, v)| (d, v.min(0)))
            .collect();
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
                ("2025-01-04", 150, 50, 0, -5),
            ]
        );
        assert!(merge_series([vec![], vec![], vec![], vec![]]).is_empty());
    }
}
