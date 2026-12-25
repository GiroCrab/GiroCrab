//! Some banks give a booking and its reversal (purchase and refund) the same
//! reference (#3705). Stored under one id, one of the two would be dropped.

use std::collections::HashSet;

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

/// Gives every booking that shares a bank reference its own id. The plain
/// reference names the first booking of its direction; the other direction, and
/// any further booking of the same direction, gets `<reference>` + [`REVERSAL_IN`]
/// or [`REVERSAL_OUT`], numbered from the second one on (`...in1`, `...in2`, ...).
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
    // (account, id) already given to a booking earlier in this fetch
    let mut assigned: HashSet<(String, String)> = HashSet::new();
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
        let base = t.external_id.clone();
        let suffix = if debit { REVERSAL_OUT } else { REVERSAL_IN };
        let plain_dir = debit_under(&base)?;
        // Stored rows of the same direction keep their id (plain before suffixes);
        // only when they are all taken does a new id get assigned, again plain
        // before suffixes. A slot held by the other direction is skipped.
        let mut chosen = None;
        for stored_first in [true, false] {
            let plain_ok = if stored_first {
                plain_dir == Some(debit)
            } else {
                plain_dir.is_none()
            };
            if plain_ok && !assigned.contains(&(t.account_ref.clone(), base.clone())) {
                chosen = Some(base.clone());
                break;
            }
            let mut n = 0usize;
            loop {
                let id = if n == 0 {
                    format!("{base}{suffix}")
                } else {
                    format!("{base}{suffix}{n}")
                };
                let dir = debit_under(&id)?;
                if stored_first && dir.is_none() {
                    break;
                }
                let ok = if stored_first {
                    dir == Some(debit)
                } else {
                    dir.is_none()
                };
                if ok && !assigned.contains(&(t.account_ref.clone(), id.clone())) {
                    chosen = Some(id);
                    break;
                }
                n += 1;
            }
            if chosen.is_some() {
                break;
            }
        }
        t.external_id = chosen.expect("a free suffixed id always exists");
        assigned.insert((t.account_ref.clone(), t.external_id.clone()));
    }
    Ok(())
}
