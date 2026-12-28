//! Investment roles for categories whose bookings already count as investments (#3667, ADR 0003).

use std::collections::HashMap;

use rusqlite::Connection;

use super::super::Vault;
use super::super::bookings::{
    LIVE_BOOKINGS_SQL, is_imported_security_purchase_category, is_security_sale_category,
};
use crate::error::CoreResult;
use crate::merchants::reads_as_investment;
use crate::models::CategoryRole;
use crate::planning::entry_sql;

impl Vault {
    /// Gives `investment` to categories whose bookings count as investments only because of
    /// their text, merchant or category name, so they still do once the role decides alone.
    ///
    /// - A category without a role that is consumption by default, when it has bookings and
    ///   every one of them (split parts too) counts as an investment.
    /// - A securities category known by name, also without bookings or with an automatic
    ///   income role: its sales would otherwise read as refunds or income.
    ///
    /// A sub-category with bookings that would now inherit `investment` without qualifying
    /// itself gets the role it had. Only roles nobody chose are written, with stamp 0.
    pub(crate) fn seed_investment_roles(conn: &Connection) -> CoreResult<()> {
        let invested = Self::all_invested(conn, 0)?;
        Self::write_investment_roles(conn, 0, &invested, &[])
    }

    /// The automatic roles of the categories an import created (ids above `created_after`):
    /// income (#931), then investment. Income goes first so that a sub-category of a securities
    /// category keeps the income role it would have; which categories hold only investments is
    /// decided before that, or sales would count as income.
    pub(crate) fn seed_imported_roles(conn: &Connection, created_after: i64) -> CoreResult<()> {
        if Self::last_category_id(conn)? <= created_after {
            return Ok(());
        }
        let invested = Self::all_invested(conn, created_after)?;
        let income = Self::seed_income_roles(conn, Some(created_after))?;
        Self::write_investment_roles(conn, created_after, &invested, &income)
    }

    /// `invested`: [`Self::all_invested`]; `income`: categories that got their income role
    /// just now, which gives way to investment.
    fn write_investment_roles(
        conn: &Connection,
        after: i64,
        invested: &HashMap<i64, bool>,
        income: &[i64],
    ) -> CoreResult<()> {
        let explicit = Self::explicit_roles(conn)?;
        let effective = Self::category_roles(conn)?;
        let paths = Self::category_paths(conn)?;

        let mut children: HashMap<Option<i64>, Vec<i64>> = HashMap::new();
        let mut stmt =
            conn.prepare("SELECT id, parent_id FROM categories WHERE deleted_ms IS NULL")?;
        for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?)))? {
            let (id, parent) = row?;
            let parent = parent.filter(|p| effective.contains_key(p));
            children.entry(parent).or_default().push(id);
        }

        // From the roots down, each with the role it inherits by now and how many levels up
        // that role is set: `category_roles` looks no further than 32. Every category has one
        // parent, so each is seen once at most and a malformed cycle is never reached.
        let mut open = vec![(None, CategoryRole::Consumption, 0)];
        while let Some((parent, inherited, up)) = open.pop() {
            let inherited = if up > 32 {
                CategoryRole::Consumption
            } else {
                inherited
            };
            for &id in children.get(&parent).into_iter().flatten() {
                let (own, stamp) = explicit.get(&id).copied().unwrap_or((None, 0));
                let (before, chosen) = effective[&id];
                let current = own.unwrap_or(inherited);
                let known = paths.get(&id).is_some_and(|(_, path, ..)| {
                    is_imported_security_purchase_category(path) || is_security_sale_category(path)
                });
                let by_direction = matches!(
                    before,
                    CategoryRole::Consumption | CategoryRole::Income | CategoryRole::Salary
                );
                let wanted = match invested.get(&id) {
                    _ if known && !chosen && by_direction => CategoryRole::Investment,
                    Some(true) if own.is_none() || income.contains(&id) => CategoryRole::Investment,
                    Some(_) => before,
                    None => current,
                };
                let mut now = current;
                let mut set_here = own.is_some();
                if wanted != current && stamp == 0 && id > after {
                    conn.execute(
                        "UPDATE categories SET role = ?2 WHERE id = ?1 AND role_ms = 0",
                        rusqlite::params![id, wanted.as_str()],
                    )?;
                    now = wanted;
                    set_here = true;
                }
                open.push((Some(id), now, if set_here { 1 } else { up + 1 }));
            }
        }
        Ok(())
    }

    /// Category (id above `after`) → whether all its bookings count as investments although
    /// its role is the default; absent without bookings.
    fn all_invested(conn: &Connection, after: i64) -> CoreResult<HashMap<i64, bool>> {
        let effective = Self::category_roles(conn)?;
        let loans = crate::loans::link_map(conn)?;
        let text = "t.counterparty, t.purpose, t.booking_text";
        let mut stmt = conn.prepare(&format!(
            "SELECT t.category_id, t.amount_cents, t.id, '', {text}
               FROM transactions t JOIN accounts a ON a.id = t.account_id
              WHERE {LIVE_BOOKINGS_SQL} AND t.category_id > ?1 AND NOT {}
             UNION ALL
             SELECT s.category_id, s.amount_cents, t.id, s.uuid, {text}
               FROM transaction_splits s JOIN transactions t ON t.id = s.transaction_id
               JOIN accounts a ON a.id = t.account_id
              WHERE {LIVE_BOOKINGS_SQL} AND s.category_id > ?1",
            entry_sql::is_split("t")
        ))?;
        let mut out: HashMap<i64, bool> = HashMap::new();
        let mut rows = stmt.query([after])?;
        while let Some(r) = rows.next()? {
            let category: i64 = r.get(0)?;
            let all = out.entry(category).or_insert_with(|| {
                effective.get(&category) == Some(&(CategoryRole::Consumption, false))
            });
            if !*all {
                continue;
            }
            let field = |i| r.get_ref(i)?.as_str().map_err(rusqlite::Error::from);
            let part = field(3)?;
            // a payment linked to a loan counts toward the loan
            let on_loan = loans
                .get(&r.get(2)?)
                .is_some_and(|links| links.iter().any(|(uuid, _)| uuid == part));
            *all = !on_loan && reads_as_investment(r.get(1)?, field(4)?, field(5)?, field(6)?);
        }
        Ok(out)
    }
}
