//! What goes with the parts an edit of a split leaves out, for the question before saving (#4049).

use std::collections::HashSet;

use rusqlite::Connection;

use super::part_identities;
use crate::error::CoreResult;
use crate::models::TransactionSplitInput;
use crate::vault::Vault;

/// What an edit of a split loses. All `false`: no question needed. Notes are not in it: the
/// split editor shows them.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SplitLosses {
    /// Whether a part that goes belongs to a refund or to a loan.
    pub refunds: bool,
    pub loans: bool,
    /// Whether a tag goes that no remaining part has.
    pub tags: bool,
}

/// What a stored part carries besides category and amount.
pub(super) struct PartExtras {
    uuid: String,
    pub note: bool,
    pub refund: bool,
    pub loan: bool,
}

pub(super) fn part_extras(conn: &Connection, transaction_id: i64) -> CoreResult<Vec<PartExtras>> {
    let mut parts = conn.prepare_cached(
        "SELECT s.uuid, s.note <> '',
                EXISTS (SELECT 1 FROM refund_links l WHERE l.deleted_ms IS NULL
                    AND ((l.refund_id = s.transaction_id AND l.refund_part = s.uuid)
                      OR (l.original_id = s.transaction_id AND l.original_part = s.uuid))),
                EXISTS (SELECT 1 FROM loan_links l
                    WHERE l.transaction_id = s.transaction_id AND l.part_uuid = s.uuid
                      AND l.source <> 'excluded')
           FROM transaction_splits s WHERE s.transaction_id = ?1",
    )?;
    let parts = parts.query_map([transaction_id], |r| {
        Ok(PartExtras {
            uuid: r.get(0)?,
            note: r.get(1)?,
            refund: r.get(2)?,
            loan: r.get(3)?,
        })
    })?;
    Ok(parts.collect::<Result<_, _>>()?)
}

#[uniffi::export]
impl Vault {
    /// What goes when `splits` replace the stored parts of a booking (empty: its split is removed).
    /// Reads only; `save_tagged_splits` refuses when the split changed after the question.
    pub fn split_losses(
        &self,
        transaction_id: i64,
        splits: Vec<TransactionSplitInput>,
    ) -> CoreResult<SplitLosses> {
        let db = self.db()?;
        let dropped: HashSet<String> = part_identities(&db, transaction_id, &splits)?
            .dropped
            .into_iter()
            .collect();
        let mut lost = SplitLosses {
            refunds: false,
            loans: false,
            tags: false,
        };
        for part in part_extras(&db, transaction_id)? {
            if dropped.contains(&part.uuid) {
                lost.refunds |= part.refund;
                lost.loans |= part.loan;
            }
        }
        // without parts the booking keeps the tags of all of them
        if !splits.is_empty() {
            // new parts get the common tags
            let mut staying: HashSet<i64> = crate::tags::common_tags(&db, transaction_id)?
                .into_iter()
                .collect();
            let mut going = HashSet::new();
            for ((_, uuid), tags) in crate::tags::part_tags_for_bookings(&db, &[transaction_id])? {
                let side = if dropped.contains(&uuid) {
                    &mut going
                } else {
                    &mut staying
                };
                side.extend(tags.into_iter().map(|t| t.id));
            }
            lost.tags = !going.is_subset(&staying);
        }
        Ok(lost)
    }
}

#[cfg(test)]
mod tests;
