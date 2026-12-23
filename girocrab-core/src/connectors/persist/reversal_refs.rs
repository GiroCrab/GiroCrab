//! Some banks give a booking and its reversal (purchase and refund) the same
//! reference (#3705). Stored under one id, one of the two would be dropped.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::*;

/// Gives a booking whose reference already names one of the other direction
/// (stored, or earlier in this fetch) the id `<reference>#in` or `#out`.
/// Stored rows keep their id, whatever the order or window of a later fetch.
pub(super) fn separate_reversals(
    tx: &Connection,
    connection_id: i64,
    transactions: &mut [RemoteTransaction],
) -> CoreResult<()> {
    let mut stored = tx.prepare_cached(
        // includes soft-deleted rows, they keep their id
        "SELECT t.amount_cents < 0 FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND a.external_ref = ?2 AND t.external_id = ?3",
    )?;
    // per account and reference: whether the booking under the plain id is a debit
    let mut claimed: HashMap<(String, String), bool> = HashMap::new();
    for t in transactions {
        let debit = t.amount_cents < 0;
        let mut debit_under = |id: &str| -> CoreResult<Option<bool>> {
            Ok(stored
                .query_row(params![connection_id, t.account_ref, id], |r| r.get(0))
                .optional()?)
        };
        let own = format!("{}#{}", t.external_id, if debit { "out" } else { "in" });
        let other = debit_under(&own)?.is_some() || {
            let plain = debit_under(&t.external_id)?;
            let key = (t.account_ref.clone(), t.external_id.clone());
            *claimed.entry(key).or_insert(plain.unwrap_or(debit)) != debit
        };
        if other {
            t.external_id = own;
        }
    }
    Ok(())
}
