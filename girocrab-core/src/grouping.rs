//! Groups the bookings of a filter and adds each group up: who got how much, which category
//! costs what. The groups of one side (expenses or income) add up to the sum the booking list
//! shows for the same filter, because both use `kpi_side` and the same entries. The adding up
//! itself is in `aggregation.rs`.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

use crate::aggregation::{DateSpan, SideSums};
use crate::error::CoreError;
use crate::merchants::MerchantRules;
use crate::models::{BookingFilter, CategorySelection, FlowSide};
use crate::vault::Vault;
use crate::vault::bookings::{GroupedEntry, sql_int_list};

/// What the bookings are grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BookingGroupBy {
    /// The other party as the list shows it: recipient of expenses, sender of income.
    Counterparty,
    /// One level of the category tree: the subcategories of the filter's category, without
    /// one the top categories.
    Category,
    Account,
}

/// What a group stands for; names the filter that shows its bookings.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BookingGroupKey {
    Counterparty {
        merchant_key: String,
    },
    /// `direct`: only the bookings in the category itself, next to its subcategories.
    Category {
        category_id: i64,
        direct: bool,
    },
    Uncategorized,
    Account {
        account_id: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookingGroup {
    pub key: BookingGroupKey,
    /// Name of the counterparty, category or account; empty for `Uncategorized`.
    pub name: String,
    /// Bookings with an entry in the group; a split booking counts once.
    pub booking_count: u32,
    /// Money of the asked side, positive. Refunds reduce expenses, so a group can be negative.
    pub sum_cents: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookingGroups {
    /// Largest sum first.
    pub groups: Vec<BookingGroup>,
    /// Sum of all groups.
    pub total_cents: i64,
    /// Bookings of the filter that count on neither side: transfers between own accounts, sale
    /// proceeds, loan payouts. In an opened group those its list leaves out; a split booking
    /// with a part that counts is not one of them.
    pub neutral_count: u32,
    /// Bookings left out because their currency is not the one of the sums (#569): the account's
    /// if exactly one is chosen, else EUR.
    pub other_currency_count: u32,
}

/// A group while adding up. Unlike `BookingGroupKey` it shares the merchant key with the
/// class cache, so a booking costs no new string.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Counterparty(Arc<str>),
    Category { id: i64, direct: bool },
    Uncategorized,
    Account(i64),
}

/// The names and the category tree; only what `by` asks for is read.
#[derive(Default)]
struct Lookup {
    /// Parent and name of every live category.
    categories: HashMap<i64, (Option<i64>, String)>,
    accounts: HashMap<i64, String>,
}

impl Lookup {
    fn load(db: &rusqlite::Connection, by: BookingGroupBy) -> Result<Self, CoreError> {
        let mut out = Self::default();
        match by {
            BookingGroupBy::Counterparty => {}
            BookingGroupBy::Category => {
                out.categories = Vault::category_rows(db)?
                    .into_iter()
                    .map(|c| (c.0, (c.1, c.2)))
                    .collect();
            }
            BookingGroupBy::Account => {
                out.accounts = db
                    .prepare("SELECT id, name FROM accounts")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?;
            }
        }
        Ok(out)
    }

    /// The group of `e`; categories one level below `base`, without one the top ones.
    fn key(&self, by: BookingGroupBy, base: Option<i64>, e: &GroupedEntry<'_>) -> Key {
        match by {
            BookingGroupBy::Counterparty => Key::Counterparty(e.merchant.clone()),
            BookingGroupBy::Category => self.category_key(base, e.category_id),
            BookingGroupBy::Account => Key::Account(e.account_id),
        }
    }

    fn category_key(&self, base: Option<i64>, category: Option<i64>) -> Key {
        let Some(mut id) = category.filter(|c| self.categories.contains_key(c)) else {
            return Key::Uncategorized;
        };
        if Some(id) == base {
            return Key::Category { id, direct: true };
        }
        // a parent missing here was deleted, so the category is a top one; bounded like the
        // other walks up the tree
        for _ in 0..32 {
            match self.categories[&id].0 {
                Some(p) if Some(p) != base && self.categories.contains_key(&p) => id = p,
                _ => break,
            }
        }
        Key::Category { id, direct: false }
    }

    /// Key and name for the app; `parties` names a counterparty by its newest booking.
    fn named(
        &self,
        key: Key,
        newest: i64,
        parties: &HashMap<i64, String>,
    ) -> (BookingGroupKey, String) {
        match key {
            Key::Counterparty(key) => (
                BookingGroupKey::Counterparty {
                    merchant_key: key.to_string(),
                },
                parties.get(&newest).cloned().unwrap_or_default(),
            ),
            Key::Category { id, direct } => (
                BookingGroupKey::Category {
                    category_id: id,
                    direct,
                },
                self.categories[&id].1.clone(),
            ),
            Key::Uncategorized => (BookingGroupKey::Uncategorized, String::new()),
            Key::Account(id) => (
                BookingGroupKey::Account { account_id: id },
                self.accounts.get(&id).cloned().unwrap_or_default(),
            ),
        }
    }
}

/// Name of the counterparty of each booking in `ids`.
fn counterparty_names(
    db: &rusqlite::Connection,
    merchants: &MerchantRules,
    ids: &[i64],
) -> Result<HashMap<i64, String>, CoreError> {
    let mut stmt = db.prepare(
        "SELECT id, counterparty, purpose FROM transactions \
         WHERE id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = stmt.query([format!("[{}]", sql_int_list(ids))])?;
    let mut out = HashMap::new();
    while let Some(r) = rows.next()? {
        let text = |i| r.get_ref(i)?.as_str().map_err(rusqlite::Error::from);
        let (info, _) = merchants.for_classification(text(1)?, text(2)?);
        out.insert(r.get(0)?, info.name.clone());
    }
    Ok(out)
}

#[uniffi::export]
impl Vault {
    /// Groups the bookings `filter` keeps by `by` and adds up their expenses or income.
    /// `limit`, `offset` and `cursor` of the filter do not apply.
    pub fn group_bookings(
        &self,
        filter: BookingFilter,
        by: BookingGroupBy,
        side: FlowSide,
    ) -> Result<BookingGroups, CoreError> {
        // the entries of an opened group's side are picked below, after the neutral ones are counted
        let filter = BookingFilter {
            side: filter.side.filter(|s| *s != side),
            ..filter
        };
        let db = self.db()?;
        let lookup = Lookup::load(&db, by)?;
        // one level below the one chosen category; several have no common one, so their top ones
        let base = filter
            .category_id
            .filter(|_| filter.category_ids.is_empty());
        // the filter has the dates
        let sums = self
            .aggregate_bookings(&db, &filter, &[DateSpan::default()], |e| {
                lookup.key(by, base, e)
            })?
            .spans
            .remove(0);
        let (neutral_count, other_currency_count) =
            (sums.neutral_count(), sums.other_currency_count());
        let total_cents = sums.total.side(side).sum_cents;
        let of_side: Vec<(Key, SideSums)> = sums
            .groups
            .into_iter()
            .map(|(key, sums)| (key, sums.side(side)))
            .filter(|(_, sums)| sums.booking_count > 0)
            .collect();

        let parties = if by == BookingGroupBy::Counterparty {
            let newest: Vec<i64> = of_side.iter().map(|(_, s)| s.newest_booking).collect();
            counterparty_names(&db, &*self.merchant_rules(&db)?, &newest)?
        } else {
            HashMap::new()
        };
        let mut groups: Vec<BookingGroup> = of_side
            .into_iter()
            .map(|(key, sums)| {
                let (key, name) = lookup.named(key, sums.newest_booking, &parties);
                BookingGroup {
                    key,
                    name,
                    booking_count: sums.booking_count,
                    sum_cents: sums.sum_cents,
                }
            })
            .collect();
        // equal sums by name: hash maps have no order, and the list must not jump
        groups.sort_by_cached_key(|g| {
            let key = format!("{:?}", g.key);
            (Reverse(g.sum_cents), g.name.clone(), key)
        });
        Ok(BookingGroups {
            total_cents,
            groups,
            neutral_count,
            other_currency_count,
        })
    }
}

/// The filter that shows the bookings of group `key`, which `Vault::group_bookings` returned for
/// `filter` and `side`. Its sum is the group's; like every list it also shows bookings no sum
/// counts (other currencies, accounts outside the totals). Grouping it again is one step deeper.
pub fn open_booking_group(
    filter: BookingFilter,
    side: FlowSide,
    key: BookingGroupKey,
) -> BookingFilter {
    let mut f = BookingFilter {
        side: Some(side),
        // from the first booking on, as `group_bookings` counted it
        offset: 0,
        cursor: None,
        ..filter
    };
    match key {
        BookingGroupKey::Counterparty { merchant_key } => f.merchant_key = Some(merchant_key),
        BookingGroupKey::Category {
            category_id,
            direct,
        } => {
            // one of several chosen categories may lie partly outside them
            if !f.category_ids.is_empty() {
                let mut category_ids = std::mem::take(&mut f.category_ids);
                category_ids.extend(f.category_id);
                f.opened_in = Some(CategorySelection {
                    category_ids,
                    include_subcategories: f.include_subcategories,
                });
            }
            f.category_id = Some(category_id);
            f.include_subcategories = !direct;
        }
        BookingGroupKey::Uncategorized => f.uncategorized_only = true,
        BookingGroupKey::Account { account_id } => f.opened_account = Some(account_id),
    }
    f
}

#[cfg(test)]
mod tests;
