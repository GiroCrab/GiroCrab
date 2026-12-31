//! Income roles for categories that take in more money than they pay out (#931, ADR 0003).

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::super::Vault;
use crate::error::CoreResult;
use crate::models::CategoryRole;

impl Vault {
    /// The highest category id so far, deleted ones included: an import passes it to
    /// [`Self::seed_imported_roles`] so only the categories it creates get a role.
    pub(crate) fn last_category_id(conn: &Connection) -> CoreResult<i64> {
        Ok(
            conn.query_row("SELECT COALESCE(MAX(id), 0) FROM categories", [], |r| {
                r.get(0)
            })?,
        )
    }

    /// Gives `income` (stamp 0) to the topmost categories that took in more than they paid
    /// out in every currency they have bookings in, and returns their ids.
    ///
    /// A category qualifies when nobody chose its role (none of its own, stamp 0), it
    /// counts as consumption by default (not inherited from a role the user chose), and it
    /// and every sub-category inheriting from it that has bookings took in more than they
    /// paid out, per currency. A sub-category with a role of its own, and everything that
    /// inherits from it, is not counted and never written. Only the topmost qualifying
    /// category gets the role; its sub-categories inherit it. Split parts count toward
    /// their own category; refunds are not netted. `created_after`: only categories with a
    /// higher id (an import's new ones).
    pub(crate) fn seed_income_roles(
        conn: &Connection,
        created_after: Option<i64>,
    ) -> CoreResult<Vec<i64>> {
        let explicit = Self::explicit_roles(conn)?;
        let effective = Self::category_roles(conn)?;
        let own_role = |id: i64| explicit.get(&id).is_some_and(|(role, _)| role.is_some());
        let mut stmt =
            conn.prepare("SELECT id, parent_id FROM categories WHERE deleted_ms IS NULL")?;
        let parents: HashMap<i64, Option<i64>> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let parent = |id: i64| parents.get(&id).copied().flatten();
        let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
        for (&id, &p) in &parents {
            if let Some(p) = p.filter(|p| parents.contains_key(p)) {
                children.entry(p).or_default().push(id);
            }
        }

        let depth = |id: i64| {
            let mut cur = parent(id);
            let mut d = 0;
            while let Some(p) = cur.filter(|_| d <= 32) {
                d += 1;
                cur = parent(p);
            }
            d
        };

        let mut candidates: Vec<(usize, i64)> = parents
            .keys()
            .copied()
            .filter(|&id| created_after.is_none_or(|after| id > after))
            .filter(|id| explicit.get(id) == Some(&(None, 0)))
            .filter(|id| effective.get(id) == Some(&(CategoryRole::Consumption, false)))
            .map(|id| (depth(id), id))
            .collect();
        candidates.sort_unstable();
        if candidates.is_empty() {
            // nothing to seed (an import without new categories): skip the scan over every booking
            return Ok(Vec::new());
        }

        // id → whether it took in more than it paid out in every currency (absent: no bookings).
        // A booking without a currency is in its account's; spelling does not matter.
        let mut earns: HashMap<i64, bool> = HashMap::new();
        let currency = ", upper(COALESCE(NULLIF(t.currency, ''),
            (SELECT a.currency FROM accounts a WHERE a.id = t.account_id), '')) AS currency";
        let sql = format!(
            "SELECT category_id, SUM(amount_cents) > 0 FROM {} AS e
              WHERE category_id IS NOT NULL GROUP BY category_id, currency",
            crate::planning::stored_effective_sql(currency, "")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)))?;
        for row in rows {
            let (id, positive) = row?;
            *earns.entry(id).or_insert(true) &= positive;
        }

        // Every inheriting category of the subtree that has bookings earns; the depth bound
        // matches `category_roles`, so a malformed cycle cannot hang the walk.
        let qualifies = |root: i64| {
            let mut stack = vec![(root, 0)];
            while let Some((id, depth)) = stack.pop() {
                if earns.get(&id) == Some(&false) || depth > 32 {
                    return false;
                }
                for &c in children.get(&id).into_iter().flatten() {
                    if !own_role(c) {
                        stack.push((c, depth + 1));
                    }
                }
            }
            earns.get(&root) == Some(&true)
        };
        let mut seeded: HashSet<i64> = HashSet::new();
        for (_, id) in candidates {
            // below a category seeded just now: it already inherits income
            let mut cur = parent(id);
            let mut inherits_seeded = false;
            for _ in 0..=32 {
                let Some(p) = cur else { break };
                if seeded.contains(&p) {
                    inherits_seeded = true;
                }
                if inherits_seeded || own_role(p) {
                    break;
                }
                cur = parent(p);
            }
            if inherits_seeded || !qualifies(id) {
                continue;
            }
            conn.execute(
                "UPDATE categories SET role = 'income'
                  WHERE id = ?1 AND role IS NULL AND role_ms = 0 AND deleted_ms IS NULL",
                [id],
            )?;
            seeded.insert(id);
        }
        let mut out: Vec<i64> = seeded.into_iter().collect();
        out.sort_unstable();
        Ok(out)
    }
}
