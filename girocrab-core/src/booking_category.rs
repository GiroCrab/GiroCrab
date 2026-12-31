//! The category of a booking: the only place that writes `category_id`, `category_source`,
//! `rule_id` and `category_ms` of a stored booking (`scripts/lint-category-writes.sh`).
//!
//! The four columns say one thing: which category the booking has, who gave it that category and
//! when. A caller names an [`Assignment`] and a [`Stamp`], so a category set by hand can't keep
//! a rule, and whether a change is an edit for the sync is visible where it is made.

use rusqlite::{Connection, OptionalExtension, Params, params};

use crate::dates::next_version_stamp;
use crate::error::{CoreError, CoreResult};
use crate::i18n::trf;

/// Who gave a booking which category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Assignment {
    None,
    Manual(i64),
    /// `rule` is `None` when the rule is gone.
    Rule {
        category: i64,
        rule: Option<i64>,
    },
}

impl Assignment {
    /// What the user chose; `None` = uncategorised.
    pub(crate) fn by_hand(category: Option<i64>) -> Self {
        category.map_or(Self::None, Self::Manual)
    }

    fn from_columns(category: Option<i64>, source: &str, rule: Option<i64>) -> Self {
        match (category, source) {
            (Some(category), "manual") => Self::Manual(category),
            (Some(category), "rule") => Self::Rule { category, rule },
            _ => Self::None,
        }
    }

    /// `category_id`, `category_source` and `rule_id`, for the INSERT of a new booking.
    pub(crate) fn columns(self) -> (Option<i64>, &'static str, Option<i64>) {
        match self {
            Self::None => (None, "none", None),
            Self::Manual(category) => (Some(category), "manual", None),
            Self::Rule { category, rule } => (Some(category), "rule", rule),
        }
    }

    pub(crate) fn is_manual(self) -> bool {
        matches!(self, Self::Manual(_))
    }
}

/// What a write does to `category_ms`, the stamp the sync compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stamp {
    /// An edit: later than what it replaces, also on the other devices. Taking the category of
    /// an Advanzia hold away with it is the user's decision for the final booking too.
    Edit,
    /// Derived from something that syncs by itself, e.g. a deleted category (ADR 0005).
    Keep,
    /// One more if it replaces a rule's result: outranks the copy of it on the other devices,
    /// but no category set there by hand (#2957).
    RuleRun,
    /// Taken over from another copy, or a mark of the Advanzia matching (`-1`, `0`).
    Exactly(i64),
}

/// The category stored with a booking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) assignment: Assignment,
    pub(crate) ms: i64,
}

impl Stored {
    pub(crate) fn read(conn: &Connection, booking: i64) -> CoreResult<Self> {
        conn.prepare_cached(
            "SELECT category_id, category_source, rule_id, category_ms FROM transactions WHERE id = ?1",
        )?
        .query_row([booking], |r| {
            let source: String = r.get(1)?;
            Ok(Self {
                assignment: Assignment::from_columns(r.get(0)?, &source, r.get(2)?),
                ms: r.get(3)?,
            })
        })
        .optional()?
        .ok_or_else(|| CoreError::NotFound {
            what: trf("Buchung {0}", &[&booking]),
        })
    }

    /// The stamp of a change that follows this one but is no edit of its own.
    pub(crate) fn next_stamp(&self) -> Stamp {
        Stamp::Exactly(next_version_stamp(self.ms))
    }

    /// Whether the user took the category away. Rules only count the stamp up by one; a time in
    /// it is the user's (or a rule applied by hand).
    pub(crate) fn cleared_by_hand(&self) -> bool {
        self.assignment == Assignment::None && self.ms > 1_000_000_000
    }
}

/// Writes the category of one booking.
pub(crate) fn write_category(
    conn: &Connection,
    booking: i64,
    assignment: Assignment,
    stamp: Stamp,
) -> CoreResult<()> {
    let (category, source, rule) = assignment.columns();
    if stamp == Stamp::Edit {
        let ms = next_version_stamp(Stored::read(conn, booking)?.ms);
        // one stamp for both: the Advanzia matching compares them
        conn.prepare_cached(
            "UPDATE transactions SET category_id = ?2, category_source = ?3, rule_id = ?4, category_ms = ?5,
                advanzia_category_clear_ms = CASE WHEN ?2 IS NULL AND
                    (external_id LIKE 'pending-hold-portal-advanzia-%' OR external_id LIKE 'advanzia-hold-%')
                    THEN ?5 ELSE advanzia_category_clear_ms END
              WHERE id = ?1",
        )?
        .execute(params![booking, category, source, rule, ms])?;
        return Ok(());
    }
    let ms = match stamp {
        Stamp::Exactly(ms) => Some(ms),
        _ => None,
    };
    conn.prepare_cached(match stamp {
        Stamp::RuleRun => {
            "UPDATE transactions SET category_id = ?2, category_source = ?3, rule_id = ?4,
                    category_ms = COALESCE(?5, category_ms + (category_source = 'rule'))
              WHERE id = ?1"
        }
        _ => {
            "UPDATE transactions SET category_id = ?2, category_source = ?3, rule_id = ?4,
                    category_ms = COALESCE(?5, category_ms)
              WHERE id = ?1"
        }
    })?
    .execute(params![booking, category, source, rule, ms])?;
    Ok(())
}

/// Takes the category of the bookings `condition` selects (`t`: the booking) and returns them.
/// Always derived: whatever takes them away syncs by itself, so the stamps stay.
pub(crate) fn clear_categories(
    conn: &Connection,
    condition: &str,
    params: impl Params,
) -> CoreResult<Vec<i64>> {
    Ok(conn
        .prepare(&format!(
            "UPDATE transactions AS t SET category_id = NULL, rule_id = NULL, category_source = 'none'
              WHERE {condition} RETURNING id"
        ))?
        .query_map(params, |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

/// The bookings of a category that was merged into another follow it; derived, no stamps.
pub(crate) fn redirect_category(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    conn.execute(
        "UPDATE transactions SET category_id = ?2 WHERE category_id = ?1",
        [from, to],
    )?;
    Ok(())
}

/// The bookings of a rule that was merged into another follow it; derived, no stamps.
pub(crate) fn redirect_rule(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    conn.execute(
        "UPDATE transactions SET rule_id = ?2 WHERE rule_id = ?1",
        [from, to],
    )?;
    Ok(())
}

/// `to` takes over the category set by hand on `from`, another copy of the same booking, unless
/// the user already decided on `to`: gave it a category or took it away.
pub(crate) fn take_manual_category(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    let (source, target) = (Stored::read(conn, from)?, Stored::read(conn, to)?);
    if source.assignment.is_manual() && !target.assignment.is_manual() && !target.cleared_by_hand()
    {
        write_category(conn, to, source.assignment, Stamp::Exactly(source.ms))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_write_sets_all_columns_and_the_stamp_the_caller_names() {
        let (_dir, v) = crate::test_support::open("booking-category");
        let category = v
            .create_category("Test".into(), None, "tag".into(), "#000000".into())
            .unwrap();
        let db = v.db().unwrap();
        db.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (900, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name, kind) VALUES (900, 900, 'a', 'A', 'checking');
             INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents)
             VALUES (900, 900, 'advanzia-hold-1', '2026-11-03', -100);",
        )
        .unwrap();
        let by_rule = Assignment::Rule {
            category,
            rule: None,
        };
        let write = |assignment, stamp| {
            write_category(&db, 900, assignment, stamp).unwrap();
            let stored = Stored::read(&db, 900).unwrap();
            assert_eq!(stored.assignment, assignment);
            stored.ms
        };
        let cleared = || -> i64 {
            db.query_row(
                "SELECT advanzia_category_clear_ms FROM transactions WHERE id = 900",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };

        // a rule's first result is no replacement, its next one is
        assert_eq!(write(by_rule, Stamp::Exactly(5)), 5);
        assert_eq!(write(by_rule, Stamp::Keep), 5);
        assert_eq!(write(by_rule, Stamp::RuleRun), 6);
        assert_eq!(write(Assignment::None, Stamp::RuleRun), 7);
        assert_eq!(write(by_rule, Stamp::RuleRun), 7);
        assert_eq!(cleared(), 0);

        // an edit is later than what it replaces, also with a clock that is behind
        let ahead = crate::dates::now_ms() + 1_000_000;
        write(by_rule, Stamp::Exactly(ahead));
        assert_eq!(write(Assignment::Manual(category), Stamp::Edit), ahead + 1);
        let ms = write(Assignment::None, Stamp::Edit);
        assert_eq!((ms, cleared()), (ahead + 2, ahead + 2));
    }
}
