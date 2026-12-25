//! Some banks give a booking and its reversal (purchase and refund) the same
//! reference (#3705). Stored under one id, one of the two would be dropped.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::*;

/// Appended to the reference of the second direction. The control character
/// keeps the id apart from any reference a bank sends.
pub(crate) const REVERSAL_IN: &str = "\u{1f}in";
pub(crate) const REVERSAL_OUT: &str = "\u{1f}out";

/// A bank reference that itself holds the control character gets it doubled, so
/// no reference can equal a generated id (`<reference>` + suffix): escaped
/// references hold the character only in even runs, generated ids end in an odd one.
fn escape_reference(reference: &str) -> String {
    reference.replace('\u{1f}', "\u{1f}\u{1f}")
}

/// Gives a booking whose reference already names one of the other direction
/// (stored, or earlier in this fetch) the id `<reference>` + [`REVERSAL_IN`] or
/// [`REVERSAL_OUT`].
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
        if t.external_id.contains('\u{1f}') {
            let raw = std::mem::take(&mut t.external_id);
            let escaped = escape_reference(&raw);
            let mut exists = |id: &str| -> CoreResult<bool> {
                Ok(stored
                    .query_row(params![connection_id, t.account_ref, id], |_| Ok(()))
                    .optional()?
                    .is_some())
            };
            // A row stored before the escaping keeps its id and deletion state, unless the
            // raw id has the shape of a generated one.
            let generated = raw.ends_with(REVERSAL_IN) || raw.ends_with(REVERSAL_OUT);
            let keep_raw = !generated && !exists(&escaped)? && exists(&raw)?;
            t.external_id = if keep_raw { raw } else { escaped };
        }
        let debit = t.amount_cents < 0;
        let mut debit_under = |id: &str| -> CoreResult<Option<bool>> {
            Ok(stored
                .query_row(params![connection_id, t.account_ref, id], |r| r.get(0))
                .optional()?)
        };
        let suffix = if debit { REVERSAL_OUT } else { REVERSAL_IN };
        let own = format!("{}{suffix}", t.external_id);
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
