//! Two devices can have seen a booking and its reversal (#3705) in opposite
//! order, so the plain reference names the purchase on one and the refund on
//! the other. Before bookings are matched, both sides are brought to one form.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::connectors::{REVERSAL_IN, REVERSAL_OUT};
use crate::error::CoreResult;

/// Where the two sides disagree, the debit takes the plain reference and the
/// credit `<reference>` + [`REVERSAL_IN`], in both vaults.
pub(crate) fn align_reversal_ids(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    // includes soft-deleted rows, they keep their id
    let mut conflicts = conn.prepare(
        "SELECT m.external_id FROM main.transactions m
           JOIN other.transactions o ON o.account_id = ?2 AND o.external_id = m.external_id
           JOIN main.accounts a ON a.id = m.account_id
           JOIN main.bank_connections c ON c.id = a.connection_id
          WHERE m.account_id = ?1 AND c.connector LIKE 'enablebanking%'
            AND (m.amount_cents < 0) <> (o.amount_cents < 0)",
    )?;
    for (&theirs, &ours) in acc_map {
        let refs: Vec<String> = conflicts
            .query_map(params![ours, theirs], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for reference in refs {
            for (schema, account) in [("main", ours), ("other", theirs)] {
                let credit = conn.execute(
                    &format!(
                        "UPDATE OR IGNORE {schema}.transactions SET external_id = ?3
                          WHERE account_id = ?1 AND external_id = ?2 AND amount_cents >= 0"
                    ),
                    params![account, reference, format!("{reference}{REVERSAL_IN}")],
                )?;
                if credit > 0 {
                    conn.execute(
                        &format!(
                            "UPDATE OR IGNORE {schema}.transactions SET external_id = ?2
                              WHERE account_id = ?1 AND external_id = ?3"
                        ),
                        params![account, reference, format!("{reference}{REVERSAL_OUT}")],
                    )?;
                }
            }
        }
    }
    Ok(())
}
