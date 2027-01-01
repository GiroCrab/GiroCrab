//! A category for bookings of which some are split (#1662): their split goes. The app shows what
//! goes with it and hands back the states it asked about, so nothing else is replaced (#4049).

use super::losses::part_extras;
use super::{ensure_live_category, split_booking_amount, split_state, store_splits};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::vault::Vault;

/// A booking to categorise and how its split looked when the user was asked.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CategoryTarget {
    pub transaction_id: i64,
    /// Opaque; empty while the booking has no parts.
    pub split_state: String,
}

/// What a category for several bookings replaces.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CategoryReplacement {
    /// The bookings asked for, in that order, each once; for `replace_splits_with_category`.
    pub targets: Vec<CategoryTarget>,
    /// How many of them are split. 0: nothing is lost, no question needed.
    pub split_count: u32,
    /// Whether a part carries a note, belongs to a refund or to a loan.
    pub notes: bool,
    pub refunds: bool,
    pub loans: bool,
}

#[uniffi::export]
impl Vault {
    /// What goes when these bookings get a category of their own.
    pub fn category_replacement(
        &self,
        mut transaction_ids: Vec<i64>,
    ) -> CoreResult<CategoryReplacement> {
        // before the states are read: a repeat would count the parts of its booking twice
        let mut seen = std::collections::HashSet::new();
        transaction_ids.retain(|id| seen.insert(*id));
        let db = self.db()?;
        let mut states = split_state::load(&db, &transaction_ids)?;
        let mut out = CategoryReplacement {
            targets: Vec::with_capacity(transaction_ids.len()),
            split_count: 0,
            notes: false,
            refunds: false,
            loans: false,
        };
        for transaction_id in transaction_ids {
            let split_state = states.remove(&transaction_id).unwrap_or_default();
            if !split_state.is_empty() {
                out.split_count += 1;
                for part in part_extras(&db, transaction_id)? {
                    out.notes |= part.note;
                    out.refunds |= part.refund;
                    out.loans |= part.loan;
                }
            }
            out.targets.push(CategoryTarget {
                transaction_id,
                split_state,
            });
        }
        Ok(out)
    }

    /// Gives the bookings `category_id` (`None` = uncategorised) and removes their splits, all or
    /// none: when the split of one differs from what the user was shown, nothing is saved.
    pub fn replace_splits_with_category(
        &self,
        targets: Vec<CategoryTarget>,
        category_id: Option<i64>,
    ) -> CoreResult<()> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        if let Some(category) = category_id {
            ensure_live_category(&tx, category)?;
        }
        let ids: Vec<i64> = targets.iter().map(|t| t.transaction_id).collect();
        let now = split_state::load(&tx, &ids)?;
        for t in &targets {
            if now.get(&t.transaction_id).map_or("", String::as_str) != t.split_state {
                return Err(CoreError::invalid(tr(
                    "Die Aufteilung wurde inzwischen geändert. Es wurde nichts gespeichert.",
                )));
            }
        }
        for t in targets {
            let id = t.transaction_id;
            if !t.split_state.is_empty() {
                if split_booking_amount(&tx, id)? == 0 {
                    return Err(CoreError::invalid(tr(
                        "Eine Splitbuchung braucht mindestens zwei Teilbeträge ungleich 0.",
                    )));
                }
                store_splits(&tx, id, &[])?;
            }
            crate::booking_category::write_category(
                &tx,
                id,
                crate::booking_category::Assignment::by_hand(category_id),
                crate::booking_category::Stamp::Edit,
            )?;
            if !t.split_state.is_empty() {
                // a loan link the split took away comes back (#1662)
                crate::loans::apply_loan_rules_for(&tx, id)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
