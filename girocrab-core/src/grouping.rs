//! Groups the bookings of a filter and adds each group up: who got how much, which category
//! costs what. The groups of one side (expenses or income) add up to the sum the booking list
//! shows for the same filter, because both use `kpi_side` and the same entries.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

use crate::error::CoreError;
use crate::merchants::MerchantRules;
use crate::models::{BookingFilter, CategorySelection, FlowSide, KpiSide, kpi_side};
use crate::vault::Vault;
use crate::vault::bookings::{GroupedEntry, net_currency, sql_int_list, totals_set};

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

/// Counts bookings whose entries follow each other.
#[derive(Default)]
struct Distinct {
    last: Option<i64>,
    count: u32,
}

impl Distinct {
    fn add(&mut self, id: i64) {
        if self.last != Some(id) {
            self.last = Some(id);
            self.count += 1;
        }
    }
}

/// Counts bookings with neutral entries only; the entries of a booking follow each other.
#[derive(Default)]
struct Neutral {
    last: Option<i64>,
    is_counted: bool,
    count: u32,
}

impl Neutral {
    fn see(&mut self, id: i64, is_neutral: bool) {
        if self.last != Some(id) {
            self.last = Some(id);
            self.is_counted = is_neutral;
            self.count += u32::from(is_neutral);
        } else if self.is_counted && !is_neutral {
            self.is_counted = false;
            self.count -= 1;
        }
    }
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

#[derive(Default)]
struct Tally {
    bookings: Distinct,
    sum: i64,
    /// Date and id of the newest booking, whose text gives a counterparty its name.
    newest: (String, i64),
}

impl Tally {
    fn add(&mut self, e: &GroupedEntry<'_>, cents: i64) {
        self.bookings.add(e.booking_id);
        self.sum += cents;
        if (e.date, e.booking_id) > (self.newest.0.as_str(), self.newest.1) {
            self.newest.0.clear();
            self.newest.0.push_str(e.date);
            self.newest.1 = e.booking_id;
        }
    }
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
        let scope = totals_set(&db, &filter)?;
        let currency = net_currency(&db, &filter)?;
        let sign = match side {
            FlowSide::Expenses => -1,
            FlowSide::Income => 1,
        };
        // one level below the one chosen category; several have no common one, so their top ones
        let base = filter
            .category_id
            .filter(|_| filter.category_ids.is_empty());
        let (mut neutral, mut other_currency) = (Neutral::default(), Distinct::default());
        let mut tallies: HashMap<Key, Tally> = HashMap::new();
        self.visit_kept_entries(&db, &filter, |e| {
            if !scope.has(e.account_id) {
                return;
            }
            // also within one account: a loan lists rates paid in another currency
            if !e.currency.is_empty() && !e.currency.eq_ignore_ascii_case(&currency) {
                other_currency.add(e.booking_id);
                return;
            }
            neutral.see(e.booking_id, kpi_side(e.flow, e.share) == KpiSide::Neutral);
            if side.holds(e.flow, e.share) {
                let key = lookup.key(by, base, &e);
                tallies.entry(key).or_default().add(&e, sign * e.share);
            }
        })?;

        let parties = if by == BookingGroupBy::Counterparty {
            let newest: Vec<i64> = tallies.values().map(|t| t.newest.1).collect();
            counterparty_names(&db, &*self.merchant_rules(&db)?, &newest)?
        } else {
            HashMap::new()
        };
        let mut groups: Vec<BookingGroup> = tallies
            .into_iter()
            .map(|(key, tally)| {
                let (key, name) = lookup.named(key, tally.newest.1, &parties);
                BookingGroup {
                    key,
                    name,
                    booking_count: tally.bookings.count,
                    sum_cents: tally.sum,
                }
            })
            .collect();
        // equal sums by name: hash maps have no order, and the list must not jump
        groups.sort_by_cached_key(|g| {
            let key = format!("{:?}", g.key);
            (Reverse(g.sum_cents), g.name.clone(), key)
        });
        Ok(BookingGroups {
            total_cents: groups.iter().map(|g| g.sum_cents).sum(),
            groups,
            neutral_count: neutral.count,
            other_currency_count: other_currency.count,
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
