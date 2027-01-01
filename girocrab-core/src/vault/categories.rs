//! The category tree: listing with period totals, create, edit, delete.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::Vault;
use crate::error::{CoreError, CoreResult};
use crate::i18n::{role_name, tr, trf};
use crate::models::*;
use crate::planning::entry_sql;

pub(crate) type CategoryRow = (
    i64,
    Option<i64>,
    String,
    String,
    String,
    i32,
    Option<i64>,
    Option<CategoryRole>,
    String,
);

type RawCategoryRow = (
    i64,
    Option<i64>,
    String,
    String,
    String,
    i32,
    Option<i64>,
    Option<CategoryRole>,
    Option<String>,
);

/// Assigns deterministic display suffixes (`"Name (2)"`, …) to case-insensitively
/// duplicate live siblings while preserving each row's clean `edit_name`.
fn disambiguate_category_rows(mut rows: Vec<RawCategoryRow>) -> Vec<CategoryRow> {
    // Use UUID order so peers assign the same suffixes even when their
    // local IDs and sort orders differ. Reserve real names first so a
    // literal name such as "Savings (2)" remains distinguishable.
    rows.sort_by(|a, b| a.8.cmp(&b.8).then(a.0.cmp(&b.0)));
    let mut reserved: HashSet<_> = rows
        .iter()
        .map(|r| (r.1, r.2.trim().to_lowercase()))
        .collect();
    let mut seen = HashSet::new();
    rows.into_iter()
        .map(
            |(id, parent, edit_name, symbol, color, order, budget, role, _)| {
                let folded = edit_name.trim().to_lowercase();
                let name = if seen.insert((parent, folded.clone())) {
                    edit_name.clone()
                } else {
                    (2..)
                        .find_map(|n| {
                            reserved
                                .insert((parent, format!("{folded} ({n})")))
                                .then(|| format!("{} ({n})", edit_name.trim()))
                        })
                        .unwrap_or_else(|| edit_name.clone())
                };
                (
                    id, parent, name, symbol, color, order, budget, role, edit_name,
                )
            },
        )
        .collect()
}

impl Vault {
    pub(crate) fn category_rows(conn: &Connection) -> CoreResult<Vec<CategoryRow>> {
        let mut stmt = conn.prepare(
            "SELECT id, parent_id, name, sf_symbol, color_hex, sort_order, budget_cents, builtin_role, uuid
               FROM categories WHERE deleted_ms IS NULL",
        )?;
        let explicit = Self::explicit_roles(conn)?;
        let rows = stmt
            .query_map([], |r| {
                let id = r.get::<_, i64>(0)?;
                let role = explicit.get(&id).and_then(|e| e.0);
                Ok((
                    id,
                    r.get::<_, Option<i64>>(1)?,
                    role_name(
                        &r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(7)?.as_deref(),
                    ),
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i32>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                    role,
                    r.get::<_, Option<String>>(8)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(disambiguate_category_rows(rows))
    }

    /// The explicit role of every live category (#931) with the stamp that decides it:
    /// its own, or a newer one from a category with an existing merge redirect
    /// ([`crate::sync_merge::role_winners`]). `None` = inherit.
    pub(crate) fn explicit_roles(
        conn: &Connection,
    ) -> CoreResult<HashMap<i64, (Option<CategoryRole>, i64)>> {
        let mut stmt = conn.prepare(
            "SELECT id, uuid, deleted_ms IS NULL, merged_into, role, role_ms FROM categories",
        )?;
        type Row = (i64, String, bool, Option<String>, Option<String>, i64);
        let rows: Vec<Row> = stmt
            .query_map([], |r| {
                let id: i64 = r.get(0)?;
                // rows that never synced have no uuid yet; nothing can be merged into them
                let uuid = r
                    .get::<_, Option<String>>(1)?
                    .unwrap_or_else(|| format!("#{id}"));
                Ok((id, uuid, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })?
            .collect::<Result<_, _>>()?;
        let entries: Vec<crate::sync_merge::RoleEntry> = rows
            .iter()
            .map(
                |(_, uuid, live, merged_into, role, role_ms)| crate::sync_merge::RoleEntry {
                    uuid,
                    live: *live,
                    merged_into: merged_into.as_deref(),
                    role: role.as_deref(),
                    role_ms: *role_ms,
                },
            )
            .collect();
        let won = crate::sync_merge::role_winners(&entries);
        Ok(rows
            .iter()
            .filter_map(|(id, uuid, ..)| {
                let (role, ms) = won.get(uuid.as_str())?;
                Some((*id, (role.and_then(CategoryRole::from_str), *ms)))
            })
            .collect())
    }

    /// Effective financial role of every live category (#931): walks up `parent_id`
    /// until the first explicit role ([`Self::explicit_roles`]) is found, defaulting to
    /// `CategoryRole::Consumption`. The flag says whether that role is a choice made in
    /// GiroCrab (`role_ms > 0`), not a default seeded by schema step 48 or an import.
    pub(crate) fn category_roles(
        conn: &Connection,
    ) -> CoreResult<HashMap<i64, (CategoryRole, bool)>> {
        let explicit = Self::explicit_roles(conn)?;
        let mut stmt =
            conn.prepare("SELECT id, parent_id FROM categories WHERE deleted_ms IS NULL")?;
        let rows: HashMap<i64, (Option<i64>, Option<(CategoryRole, i64)>)> = stmt
            .query_map([], |r| {
                let id: i64 = r.get(0)?;
                let role = explicit.get(&id).and_then(|&(role, ms)| Some((role?, ms)));
                Ok((id, (r.get(1)?, role)))
            })?
            .collect::<Result<_, _>>()?;
        let mut out = HashMap::with_capacity(rows.len());
        for &id in rows.keys() {
            let mut resolved = (CategoryRole::Consumption, false);
            let mut cur = Some(id);
            // Match the display tree's depth bound (`0..=32` = 33 nodes from root to depth 32);
            // malformed cycles cannot hang a load. One more than the walk before #931
            // (`0..32`); schema step 48 (`category_roles`) seeds the roles that keep the old classification.
            for _ in 0..=32 {
                let Some((parent, role)) = cur.and_then(|c| rows.get(&c)) else {
                    break;
                };
                if let Some((explicit, ms)) = role {
                    resolved = (*explicit, *ms > 0);
                    break;
                }
                cur = *parent;
            }
            out.insert(id, resolved);
        }
        Ok(out)
    }

    pub(crate) fn category_paths(
        conn: &Connection,
    ) -> CoreResult<HashMap<i64, (String, String, String, String)>> {
        Ok(Self::category_paths_from_rows(&Self::category_rows(conn)?))
    }

    pub(crate) fn category_paths_from_rows(
        rows: &[CategoryRow],
    ) -> HashMap<i64, (String, String, String, String)> {
        // id -> (name, path, color, symbol)
        let by_id: HashMap<i64, &CategoryRow> = rows.iter().map(|r| (r.0, r)).collect();
        let mut out = HashMap::new();
        for r in rows {
            let mut parts = vec![r.2.clone()];
            let mut cur = r.1;
            let mut guard = 0;
            while let Some(pid) = cur {
                guard += 1;
                if guard > 32 {
                    break;
                }
                if let Some(p) = by_id.get(&pid) {
                    parts.push(p.2.clone());
                    cur = p.1;
                } else {
                    break;
                }
            }
            parts.reverse();
            out.insert(
                r.0,
                (r.2.clone(), parts.join(" › "), r.4.clone(), r.3.clone()),
            );
        }
        out
    }
}

/// Refuses putting category `id` below itself (or below one of its sub-categories).
fn ensure_not_below(db: &Connection, id: i64, parent_id: Option<i64>) -> CoreResult<()> {
    let Some(mut p) = parent_id else {
        return Ok(());
    };
    let mut guard = 0;
    loop {
        if p == id {
            return Err(CoreError::invalid(tr(
                "Eine Kategorie kann nicht in sich selbst verschoben werden.",
            )));
        }
        guard += 1;
        match db
            .query_row("SELECT parent_id FROM categories WHERE id = ?1", [p], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .optional()?
        {
            Some(Some(next)) if guard < 32 => p = next,
            _ => return Ok(()),
        }
    }
}

#[uniffi::export]
impl Vault {
    /// All categories in tree order (depth-first, siblings by sort order) with
    /// totals for the optional period.
    pub fn list_categories(
        &self,
        date_from: Option<String>,
        date_to: Option<String>,
    ) -> Result<Vec<Category>, CoreError> {
        self.list_categories_filtered(date_from, date_to, Vec::new(), None, BookingDirection::All)
    }

    /// Like `list_categories`, but the totals also follow the booking list's filters
    /// (GitHub #621): empty `account_ids` = all accounts, `checked` = `Some(true)` only
    /// checked, `Some(false)` only new bookings, `None` = both; `direction` keeps only
    /// inflows / outflows by the booking's amount, like the list.
    pub fn list_categories_filtered(
        &self,
        date_from: Option<String>,
        date_to: Option<String>,
        account_ids: Vec<i64>,
        checked: Option<bool>,
        direction: BookingDirection,
    ) -> Result<Vec<Category>, CoreError> {
        self.categories_with_filters(
            date_from,
            date_to,
            account_ids,
            checked,
            direction,
            None,
            None,
            Vec::new(),
            false,
        )
    }

    /// `list_categories_filtered` plus the list's amount range (GitHub #357): only bookings whose
    /// absolute amount lies between `amount_min_cents` and `amount_max_cents` (`None` = open),
    /// and its tag filter (#1469): with `untagged_only` only bookings without a tag, otherwise
    /// only bookings carrying every tag of `tag_ids` (AND, empty = any), like `BookingFilter`.
    #[allow(clippy::too_many_arguments)]
    pub fn list_categories_filtered_amount(
        &self,
        date_from: Option<String>,
        date_to: Option<String>,
        account_ids: Vec<i64>,
        checked: Option<bool>,
        direction: BookingDirection,
        amount_min_cents: Option<i64>,
        amount_max_cents: Option<i64>,
        tag_ids: Vec<i64>,
        untagged_only: bool,
    ) -> Result<Vec<Category>, CoreError> {
        self.categories_with_filters(
            date_from,
            date_to,
            account_ids,
            checked,
            direction,
            amount_min_cents,
            amount_max_cents,
            tag_ids,
            untagged_only,
        )
    }

    /// Signed sum of the entries without a category, with the same filters as
    /// `list_categories_filtered_amount` (accounts, date range, checked, direction, amount range
    /// and the independent tag filter `tag_ids` / `untagged_only`). An unsplit booking without a
    /// category and every split part without one count; refunds and own-account transfers follow
    /// the same effective rows as the category amounts.
    ///
    /// `list_categories_filtered_amount` groups these amounts under `category_id = NULL` but only
    /// constructs rows for stored categories, so it never exposes this total (GitHub #4102 review).
    #[allow(clippy::too_many_arguments)]
    pub fn uncategorized_filtered_amount(
        &self,
        date_from: Option<String>,
        date_to: Option<String>,
        account_ids: Vec<i64>,
        checked: Option<bool>,
        direction: BookingDirection,
        amount_min_cents: Option<i64>,
        amount_max_cents: Option<i64>,
        tag_ids: Vec<i64>,
        untagged_only: bool,
    ) -> Result<i64, CoreError> {
        let db = self.db()?;
        let filters = Self::category_condition(
            &account_ids,
            direction,
            amount_min_cents,
            amount_max_cents,
            &tag_ids,
            untagged_only,
        );
        let currency = crate::planning::sums_condition(account_ids.len());
        let condition = format!("{filters}{currency} AND (?3 IS NULL OR (t.checked != 0) = ?3)");
        let sql = format!(
            "SELECT COALESCE(SUM(amount_cents), 0) FROM {}
             WHERE category_id IS NULL
               AND (?1 IS NULL OR booking_date >= ?1) AND (?2 IS NULL OR booking_date <= ?2)",
            self.effective_sql(&db, "", &condition, &account_ids)?
        );
        let checked = checked.map(i64::from);
        let sum = db.query_row(&sql, params![date_from, date_to, checked], |r| r.get(0))?;
        Ok(sum)
    }

    /// Monthly sums of one category including its subcategories (GitHub #502), for the
    /// chart above a category's bookings. Splits count with their split amounts; empty
    /// `account_ids` = all accounts. Months without bookings inside the range count as 0.
    pub fn category_history(
        &self,
        category_id: i64,
        account_ids: Vec<i64>,
        date_from: Option<String>,
        date_to: Option<String>,
    ) -> Result<Vec<CategoryPeriodSum>, CoreError> {
        self.category_history_by_unit(category_id, account_ids, date_from, date_to, 7)
    }

    /// Like `category_history`, with the bar width chosen by `key_length` (GitHub #557):
    /// 4 = years (`yyyy`), 7 = months (`yyyy-MM`), 10 = days (`yyyy-MM-dd`); other values mean months.
    pub fn category_history_by_unit(
        &self,
        category_id: i64,
        account_ids: Vec<i64>,
        date_from: Option<String>,
        date_to: Option<String>,
        key_length: u32,
    ) -> Result<Vec<CategoryPeriodSum>, CoreError> {
        let key_length = if matches!(key_length, 4 | 10) {
            key_length
        } else {
            7
        };
        let db = self.db()?;
        let rows = Self::category_rows(&db)?;
        let ids = Self::category_subtree(&rows, category_id);
        let in_list = |v: &[i64]| v.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let account_clause = if account_ids.is_empty() {
            String::new()
        } else {
            format!(" AND account_id IN ({})", in_list(&account_ids))
        };
        let sql = format!(
            "SELECT substr(booking_date, 1, {key_length}) AS m, SUM(amount_cents) FROM {}
             WHERE category_id IN ({}){account_clause}
               AND (?1 IS NULL OR booking_date >= ?1) AND (?2 IS NULL OR booking_date <= ?2)
             GROUP BY m ORDER BY m",
            self.effective_sql(
                &db,
                ", t.account_id AS account_id",
                crate::planning::sums_condition(account_ids.len()),
                &account_ids,
            )?,
            in_list(&ids)
        );
        let mut stmt = db.prepare(&sql)?;
        let out = stmt
            .query_map(params![date_from, date_to], |r| {
                Ok(CategoryPeriodSum {
                    period: r.get(0)?,
                    cents: r.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(fill_empty_periods(
            out,
            key_length,
            date_from.as_deref(),
            date_to.as_deref(),
            &crate::dates::today_iso(),
        ))
    }
}

/// Adds 0-sums for years/months without bookings between the range bounds, so the chart shows
/// unused periods (#2320). Without a start bound it starts at the first period found; without an end
/// bound it runs to the current period (`today`, `yyyy-MM-dd`) or a later booking (#2434). Days stay
/// sparse; an empty result stays empty, and a range over `MAX_PERIODS` periods stays unfilled.
fn fill_empty_periods(
    rows: Vec<CategoryPeriodSum>,
    key_length: u32,
    date_from: Option<&str>,
    date_to: Option<&str>,
    today: &str,
) -> Vec<CategoryPeriodSum> {
    const MAX_PERIODS: i64 = 5000;
    if key_length == 10 || rows.is_empty() {
        return rows;
    }
    let key = |d: &str| d.get(..key_length as usize).map(str::to_owned);
    let start = date_from
        .and_then(key)
        .unwrap_or_else(|| rows[0].period.clone());
    let last_row = rows[rows.len() - 1].period.clone();
    let end = match date_to {
        Some(d) => key(d).unwrap_or(last_row),
        None => key(today).map_or(last_row.clone(), |t| t.max(last_row)),
    };
    let parse = |p: &str| -> Option<(i32, u32)> {
        let year = p.get(..4)?.parse().ok()?;
        let month = if p.len() == 7 {
            p.get(5..7)?.parse().ok()?
        } else {
            1
        };
        (1..=12).contains(&month).then_some((year, month))
    };
    let (Some((mut y, mut m)), Some(last)) = (parse(&start), parse(&end)) else {
        return rows;
    };
    let count = if key_length == 4 {
        i64::from(last.0 - y) + 1
    } else {
        i64::from(last.0 - y) * 12 + i64::from(last.1) - i64::from(m) + 1
    };
    if count > MAX_PERIODS {
        return rows;
    }
    let mut next = rows.into_iter().peekable();
    let mut out = Vec::new();
    while (y, m) <= last {
        let label = if key_length == 4 {
            format!("{y:04}")
        } else {
            format!("{y:04}-{m:02}")
        };
        match next.next_if(|r| r.period == label) {
            Some(row) => out.push(row),
            None => out.push(CategoryPeriodSum {
                period: label,
                cents: 0,
            }),
        }
        if key_length == 4 || m == 12 {
            y += 1;
            m = 1;
        } else {
            m += 1;
        }
    }
    out.extend(next);
    out
}

#[uniffi::export]
impl Vault {
    /// What a category (with subcategories) holds in currencies other than EUR, one sum per currency
    /// (alphabetical), for the "Zusätzlich" line next to its total (#1049). Empty for a single
    /// account: its total is already in its own currency. Splits count with their split amounts.
    pub fn category_other_currencies(
        &self,
        category_id: i64,
        account_ids: Vec<i64>,
        date_from: Option<String>,
        date_to: Option<String>,
    ) -> Result<Vec<CurrencyAmount>, CoreError> {
        if account_ids.len() == 1 {
            return Ok(Vec::new());
        }
        let db = self.db()?;
        // No booking in another currency (the usual vault): nothing to add, no category tree read.
        if !crate::planning::has_other_currencies(&db)? {
            return Ok(Vec::new());
        }
        let rows = Self::category_rows(&db)?;
        let ids = Self::category_subtree(&rows, category_id);
        let in_list = |v: &[i64]| v.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let account_clause = if account_ids.is_empty() {
            String::new()
        } else {
            format!(" AND account_id IN ({})", in_list(&account_ids))
        };
        let sql = format!(
            "SELECT upper(currency), SUM(amount_cents) FROM {}
             WHERE category_id IN ({}){account_clause}
               AND (?1 IS NULL OR booking_date >= ?1) AND (?2 IS NULL OR booking_date <= ?2)
             GROUP BY upper(currency) ORDER BY upper(currency)",
            self.effective_sql(
                &db,
                ", t.account_id AS account_id, t.currency AS currency",
                " AND upper(t.currency) NOT IN ('', 'EUR')",
                &account_ids,
            )?,
            in_list(&ids)
        );
        let mut stmt = db.prepare(&sql)?;
        let out = stmt
            .query_map(params![date_from, date_to], |r| {
                Ok(CurrencyAmount {
                    currency: r.get(0)?,
                    cents: r.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(out)
    }

    /// "Zusätzlich" next to the sidebar totals (#1049): per category (with its subcategories) and
    /// currency other than EUR, what `list_categories_filtered_amount` leaves out. Takes the same
    /// filters; empty for a single account, and without a query when no booking has another currency.
    #[allow(clippy::too_many_arguments)]
    pub fn category_other_currency_totals(
        &self,
        date_from: Option<String>,
        date_to: Option<String>,
        account_ids: Vec<i64>,
        checked: Option<bool>,
        direction: BookingDirection,
        amount_min_cents: Option<i64>,
        amount_max_cents: Option<i64>,
        tag_ids: Vec<i64>,
        untagged_only: bool,
    ) -> Result<Vec<CategoryCurrencyAmount>, CoreError> {
        if account_ids.len() == 1 {
            return Ok(Vec::new());
        }
        let db = self.db()?;
        if !crate::planning::has_other_currencies(&db)? {
            return Ok(Vec::new());
        }
        let rows = Self::category_rows(&db)?;
        let filters = Self::category_condition(
            &account_ids,
            direction,
            amount_min_cents,
            amount_max_cents,
            &tag_ids,
            untagged_only,
        );
        let condition = format!(
            "{filters} AND upper(t.currency) NOT IN ('', 'EUR') AND (?3 IS NULL OR (t.checked != 0) = ?3)"
        );
        let mut stmt = db.prepare(&format!(
            "SELECT category_id, upper(currency), SUM(amount_cents) FROM {}
             WHERE category_id IS NOT NULL
               AND (?1 IS NULL OR booking_date >= ?1) AND (?2 IS NULL OR booking_date <= ?2)
             GROUP BY category_id, upper(currency)",
            self.effective_sql(&db, ", t.currency AS currency", &condition, &account_ids)?
        ))?;
        let checked = checked.map(i64::from);
        let own = stmt
            .query_map(params![date_from, date_to, checked], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        // roll every sum up to its ancestors, like the totals of the tree
        let parent: HashMap<i64, Option<i64>> = rows.iter().map(|r| (r.0, r.1)).collect();
        let mut sums: std::collections::BTreeMap<(i64, String), i64> = Default::default();
        for (cat, currency, cents) in own {
            let mut at = Some(cat);
            let mut depth = 0;
            while let Some(id) = at {
                *sums.entry((id, currency.clone())).or_insert(0) += cents;
                at = parent.get(&id).copied().flatten();
                depth += 1;
                if depth > 32 {
                    break;
                }
            }
        }
        Ok(sums
            .into_iter()
            .filter(|(_, cents)| *cents != 0)
            .map(|((category_id, currency), cents)| CategoryCurrencyAmount {
                category_id,
                currency,
                cents,
            })
            .collect())
    }

    pub fn create_category(
        &self,
        name: String,
        parent_id: Option<i64>,
        sf_symbol: String,
        color_hex: String,
    ) -> Result<i64, CoreError> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CoreError::invalid(tr("Der Kategoriename ist leer.")));
        }
        let db = self.db()?;
        let order: i32 = db.query_row(
            "SELECT IFNULL(MAX(sort_order), 0) + 1 FROM categories WHERE parent_id IS ?1",
            [parent_id],
            |r| r.get(0),
        )?;
        db.execute(
            "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order,
                    name_ms, parent_ms, symbol_ms, color_ms, order_ms, uuid)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?6, ?6, ?6, ?7)",
            params![
                parent_id,
                name,
                if sf_symbol.is_empty() {
                    "tag".to_string()
                } else {
                    sf_symbol
                },
                color_hex,
                order,
                crate::dates::now_ms(),
                uuid::Uuid::new_v4().to_string(),
            ],
        )?;
        Ok(db.last_insert_rowid())
    }

    pub fn update_category(
        &self,
        id: i64,
        name: String,
        parent_id: Option<i64>,
        sf_symbol: String,
        color_hex: String,
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        ensure_not_below(&db, id, parent_id)?;
        // The UI shows built-in names translated; saving that unchanged
        // display name keeps the stored German default (and its logic).
        let stored: Option<(String, Option<i64>, String, String, Option<String>)> = db
            .query_row(
                "SELECT name, parent_id, sf_symbol, color_hex, builtin_role FROM categories WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let name = match &stored {
            Some((stored, _, _, _, role))
                if *stored != name && role_name(stored, role.as_deref()) == name =>
            {
                stored.clone()
            }
            _ => name,
        };
        // only fields that really change get a stamp (newest edit wins per field)
        let (old_name, old_parent, old_symbol, old_color, _) = stored.unwrap_or_default();
        db.execute(
            "UPDATE categories SET name = ?1, parent_id = ?2, sf_symbol = ?3, color_hex = ?4,
                    name_ms = CASE WHEN ?6 THEN next_version_stamp(name_ms) ELSE name_ms END,
                    parent_ms = CASE WHEN ?7 THEN next_version_stamp(parent_ms) ELSE parent_ms END,
                    symbol_ms = CASE WHEN ?8 THEN next_version_stamp(symbol_ms) ELSE symbol_ms END,
                    color_ms = CASE WHEN ?9 THEN next_version_stamp(color_ms) ELSE color_ms END
             WHERE id = ?5",
            params![
                name,
                parent_id,
                sf_symbol,
                color_hex,
                id,
                name != old_name,
                parent_id != old_parent,
                sf_symbol != old_symbol,
                color_hex != old_color
            ],
        )?;
        Ok(())
    }

    /// Puts `ids` as the children of `parent_id` (`None` = top level), in this order
    /// (sidebar drag and drop, GitHub #977). A category of another parent is moved
    /// here; one below itself is refused. Only changed fields get a sync stamp.
    /// Ids that no longer exist are skipped.
    pub fn reorder_categories(
        &self,
        parent_id: Option<i64>,
        ids: Vec<i64>,
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        if let Some(p) = parent_id {
            let live: Option<i64> = tx
                .query_row(
                    "SELECT id FROM categories WHERE id = ?1 AND deleted_ms IS NULL",
                    [p],
                    |r| r.get(0),
                )
                .optional()?;
            if live.is_none() {
                return Err(CoreError::invalid(tr(
                    "Die Zielkategorie existiert nicht mehr.",
                )));
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut order = 0;
        for id in ids {
            if !seen.insert(id) {
                continue;
            }
            let stored: Option<(Option<i64>, i32)> = tx
                .query_row(
                    "SELECT parent_id, sort_order FROM categories WHERE id = ?1 AND deleted_ms IS NULL",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((old_parent, old_order)) = stored else {
                continue;
            };
            if old_parent != parent_id {
                ensure_not_below(&tx, id, parent_id)?;
            }
            tx.execute(
                "UPDATE categories SET parent_id = ?2, sort_order = ?3,
                        parent_ms = CASE WHEN ?4 THEN next_version_stamp(parent_ms) ELSE parent_ms END,
                        order_ms = CASE WHEN ?5 THEN next_version_stamp(order_ms) ELSE order_ms END
                 WHERE id = ?1",
                params![
                    id,
                    parent_id,
                    order,
                    old_parent != parent_id,
                    old_order != order
                ],
            )?;
            order += 1;
        }
        tx.commit()?;
        Ok(())
    }

    /// Sets (or clears with `None`, to inherit from parent) the financial role
    /// of a category (#931). Stamps `role_ms` for iCloud sync, above the stamp of any
    /// role that counts for it so far.
    pub fn set_category_role(
        &self,
        category_id: i64,
        role: Option<CategoryRole>,
    ) -> Result<(), CoreError> {
        let mut db = self.db()?;
        // One write transaction: no merge on another connection can raise a duplicate's
        // stamp between reading it and writing the role.
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // Above the stamp that decides the role now, also one of a duplicate combined
        // into this category (`explicit_roles`), so the change wins locally and on sync.
        let decided_ms = Self::explicit_roles(&tx)?
            .get(&category_id)
            .map_or(0, |e| e.1);
        let n = tx.execute(
            "UPDATE categories SET role = ?1, role_ms = next_version_stamp(MAX(?3, role_ms)) WHERE id = ?2 AND deleted_ms IS NULL",
            params![
                role.map(CategoryRole::as_str),
                category_id,
                decided_ms
            ],
        )?;
        if n == 0 {
            return Err(CoreError::NotFound {
                what: trf("Kategorie {0}", &[&category_id]),
            });
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes a category and its sub-categories (soft: the rows stay with a
    /// deletion stamp, so a sync does not bring them back); their rules go
    /// too and their transactions and splits become uncategorised. The
    /// uncategorising is derived, so it carries no `category_ms` stamp.
    pub fn delete_category(&self, id: i64) -> Result<(), CoreError> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        crate::sync_merge::soft_delete_categories(&tx, id)?;
        tx.commit()?;
        Ok(())
    }
}

mod income_seed;
#[cfg(test)]
mod income_seed_tests;
mod investment_seed;
#[cfg(test)]
mod investment_seed_tests;
#[cfg(test)]
mod name_tests;
#[cfg(test)]
mod reorder_tests;
#[cfg(test)]
mod role_tests;
#[cfg(test)]
mod tests;

impl Vault {
    /// Conditions on `t` shared by the category totals and their "other currencies": accounts,
    /// direction, amount range (#357) and tags (#1469). Ids and amounts are integers, so inlining them cannot inject anything.
    fn category_condition(
        account_ids: &[i64],
        direction: BookingDirection,
        amount_min_cents: Option<i64>,
        amount_max_cents: Option<i64>,
        tag_ids: &[i64],
        untagged_only: bool,
    ) -> String {
        let accounts = if account_ids.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = account_ids.iter().map(i64::to_string).collect();
            format!(" AND t.account_id IN ({})", list.join(","))
        };
        // `+`: no `tx_amount_date` range scan here (a row lookup per match, 10x slower
        // than the plain pass that sums every booking anyway).
        let side = match direction {
            BookingDirection::All => "",
            BookingDirection::Income => " AND +t.amount_cents > 0",
            BookingDirection::Expense => " AND +t.amount_cents < 0",
        };
        // absolute amount of the booking, like the list's amount range (#357)
        let mut amount = String::new();
        if let Some(min) = amount_min_cents {
            amount.push_str(&format!(" AND ABS(t.amount_cents) >= {min}"));
        }
        if let Some(max) = amount_max_cents {
            amount.push_str(&format!(" AND ABS(t.amount_cents) <= {max}"));
        }
        // tags like the list (`BookingFilter`): none at all, or every listed tag (AND), on
        // the entry, so a split booking counts only the parts that carry them (#2773)
        let mut tags = String::new();
        if untagged_only {
            tags.push_str(&format!(" AND {}", entry_sql::untagged()));
        } else {
            let mut ids = tag_ids.to_vec();
            ids.sort_unstable();
            ids.dedup();
            for tag in ids {
                tags.push_str(&format!(" AND {}", entry_sql::tagged(&tag.to_string())));
            }
        }
        format!("{accounts}{side}{amount}{tags}")
    }

    /// `category_id` and all its descendants (capped like the history queries).
    fn category_subtree(rows: &[CategoryRow], category_id: i64) -> Vec<i64> {
        let mut ids = vec![category_id];
        let mut i = 0;
        while i < ids.len() && ids.len() < 4096 {
            let cur = ids[i];
            for r in rows.iter().filter(|r| r.1 == Some(cur)) {
                if !ids.contains(&r.0) {
                    ids.push(r.0);
                }
            }
            i += 1;
        }
        ids
    }

    #[allow(clippy::too_many_arguments)]
    fn categories_with_filters(
        &self,
        date_from: Option<String>,
        date_to: Option<String>,
        account_ids: Vec<i64>,
        checked: Option<bool>,
        direction: BookingDirection,
        amount_min_cents: Option<i64>,
        amount_max_cents: Option<i64>,
        tag_ids: Vec<i64>,
        untagged_only: bool,
    ) -> Result<Vec<Category>, CoreError> {
        let db = self.db()?;
        let rows = Self::category_rows(&db)?;
        let mut totals: HashMap<Option<i64>, (i64, u32)> = HashMap::new();
        {
            let filters = Self::category_condition(
                &account_ids,
                direction,
                amount_min_cents,
                amount_max_cents,
                &tag_ids,
                untagged_only,
            );
            let currency = crate::planning::sums_condition(account_ids.len());
            let condition =
                format!("{filters}{currency} AND (?3 IS NULL OR (t.checked != 0) = ?3)");
            let mut stmt = db.prepare(&format!(
                "SELECT category_id, SUM(amount_cents), COUNT(*) FROM {}
                 WHERE (?1 IS NULL OR booking_date >= ?1) AND (?2 IS NULL OR booking_date <= ?2)
                 GROUP BY category_id",
                self.effective_sql(&db, "", &condition, &account_ids)?
            ))?;
            let checked = checked.map(i64::from);
            let it = stmt.query_map(params![date_from, date_to, checked], |r| {
                Ok((
                    r.get::<_, Option<i64>>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)? as u32,
                ))
            })?;
            for row in it {
                let (c, s, n) = row?;
                totals.insert(c, (s, n));
            }
        }
        let mut children: HashMap<Option<i64>, Vec<&CategoryRow>> = HashMap::new();
        for r in &rows {
            children.entry(r.1).or_default().push(r);
        }
        for list in children.values_mut() {
            list.sort_by(|a, b| {
                a.5.cmp(&b.5)
                    .then_with(|| a.2.to_lowercase().cmp(&b.2.to_lowercase()))
            });
        }
        fn subtotal(
            id: i64,
            children: &HashMap<Option<i64>, Vec<&CategoryRow>>,
            totals: &HashMap<Option<i64>, (i64, u32)>,
            depth: u32,
        ) -> (i64, u32) {
            let own = totals.get(&Some(id)).copied().unwrap_or((0, 0));
            if depth > 32 {
                return own;
            }
            let mut sum = own;
            if let Some(kids) = children.get(&Some(id)) {
                for k in kids {
                    let (s, n) = subtotal(k.0, children, totals, depth + 1);
                    sum.0 += s;
                    sum.1 += n;
                }
            }
            sum
        }
        let mut out = Vec::with_capacity(rows.len());
        fn walk(
            parent: Option<i64>,
            depth: u32,
            prefix: &str,
            inherited_role: CategoryRole,
            children: &HashMap<Option<i64>, Vec<&CategoryRow>>,
            totals: &HashMap<Option<i64>, (i64, u32)>,
            out: &mut Vec<Category>,
        ) {
            if depth > 32 {
                return;
            }
            if let Some(kids) = children.get(&parent) {
                for k in kids {
                    let path = if prefix.is_empty() {
                        k.2.clone()
                    } else {
                        format!("{prefix} › {}", k.2)
                    };
                    let own = totals.get(&Some(k.0)).copied().unwrap_or((0, 0));
                    let (total, count) = subtotal(k.0, children, totals, 0);
                    let effective_role = k.7.unwrap_or(inherited_role);
                    out.push(Category {
                        id: k.0,
                        parent_id: k.1,
                        name: k.2.clone(),
                        edit_name: k.8.clone(),
                        sf_symbol: k.3.clone(),
                        color_hex: k.4.clone(),
                        sort_order: k.5,
                        depth,
                        path: path.clone(),
                        own_total_cents: own.0,
                        total_cents: total,
                        transaction_count: count,
                        budget_cents: k.6,
                        role: k.7,
                        effective_role,
                        inherited_role,
                    });
                    walk(
                        Some(k.0),
                        depth + 1,
                        &path,
                        effective_role,
                        children,
                        totals,
                        out,
                    );
                }
            }
        }
        walk(
            None,
            0,
            "",
            CategoryRole::Consumption,
            &children,
            &totals,
            &mut out,
        );
        Ok(out)
    }
}
