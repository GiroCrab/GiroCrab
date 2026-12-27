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
    /// `created_after`: only categories with a higher id (an import's new ones).
    pub(crate) fn seed_investment_roles(
        conn: &Connection,
        created_after: Option<i64>,
    ) -> CoreResult<()> {
        let after = created_after.unwrap_or(0);
        if Self::last_category_id(conn)? <= after {
            return Ok(());
        }
        let explicit = Self::explicit_roles(conn)?;
        let effective = Self::category_roles(conn)?;
        let paths = Self::category_paths(conn)?;
        let invested = Self::all_invested(conn, after, &effective)?;

        let mut children: HashMap<Option<i64>, Vec<i64>> = HashMap::new();
        let mut stmt =
            conn.prepare("SELECT id, parent_id FROM categories WHERE deleted_ms IS NULL")?;
        for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?)))? {
            let (id, parent) = row?;
            let parent = parent.filter(|p| effective.contains_key(p));
            children.entry(parent).or_default().push(id);
        }

        // From the roots down, each with the role it inherits by now. The depth bound is the
        // one of `category_roles`.
        let mut open = vec![(None, CategoryRole::Consumption, 0)];
        while let Some((parent, inherited, depth)) = open.pop() {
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
                    Some(true) if own.is_none() => CategoryRole::Investment,
                    Some(_) => before,
                    None => current,
                };
                let mut now = current;
                if wanted != current && stamp == 0 && id > after {
                    conn.execute(
                        "UPDATE categories SET role = ?2 WHERE id = ?1 AND role_ms = 0",
                        rusqlite::params![id, wanted.as_str()],
                    )?;
                    now = wanted;
                }
                if depth < 32 {
                    open.push((Some(id), now, depth + 1));
                }
            }
        }
        Ok(())
    }

    /// Category (id above `after`) → whether all its bookings count as investments although
    /// its role is the default; absent without bookings.
    fn all_invested(
        conn: &Connection,
        after: i64,
        effective: &HashMap<i64, (CategoryRole, bool)>,
    ) -> CoreResult<HashMap<i64, bool>> {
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
