//! A completed Advanzia metadata transfer belongs to two stored booking identities.
//! A copied category or note has stamp -1 so rollback can identify it.
//! Explicit edits and clears have positive timestamps and take precedence.
use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{CoreError, CoreResult};
use crate::vault::Vault;

pub(crate) const CAN_CATEGORIZE: &str = "NOT EXISTS (
    SELECT 1 FROM advanzia_hold_matches m WHERE m.hold_id=t.id
     AND t.category_id IS NULL AND m.category_uuid IS NOT NULL AND m.category_ms=t.category_ms
)";

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS advanzia_hold_matches (
    hold_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    posting_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    category_uuid TEXT,
    category_ms INTEGER,
    note TEXT,
    note_ms INTEGER,
    PRIMARY KEY (hold_id, posting_id)
);
CREATE INDEX IF NOT EXISTS advanzia_hold_matches_posting ON advanzia_hold_matches(posting_id);
";

pub(crate) fn add_transfer_provenance(conn: &Connection) -> CoreResult<()> {
    if !crate::schema::has_column(conn, "main", "advanzia_hold_matches", "initial_category_ms")? {
        conn.execute_batch(
            "ALTER TABLE advanzia_hold_matches ADD COLUMN initial_category_ms INTEGER;
             UPDATE advanzia_hold_matches SET initial_category_ms=category_ms;
             UPDATE transactions SET note_ms=-1 WHERE note_ms=0 AND note<>''
              AND EXISTS (SELECT 1 FROM advanzia_hold_matches m
                 WHERE m.posting_id=transactions.id AND m.note=transactions.note);",
        )?;
    }
    Ok(())
}

pub(crate) fn add_category_provenance(conn: &Connection) -> CoreResult<()> {
    if crate::schema::has_column(conn, "main", "transactions", "advanzia_category_clear_ms")? {
        return Ok(());
    }
    conn.execute_batch(
        "ALTER TABLE transactions ADD COLUMN advanzia_category_clear_ms INTEGER NOT NULL DEFAULT 0;
         CREATE INDEX IF NOT EXISTS tx_advanzia_category_clear ON transactions(advanzia_category_clear_ms)
          WHERE advanzia_category_clear_ms>0;",
    )?;
    let pairs = conn
        .prepare("SELECT posting_id,category_uuid FROM advanzia_hold_matches WHERE category_uuid IS NOT NULL")?
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (posting, uuid) in pairs {
        if let Some(category) = live_category_id(conn, Some(&uuid))? {
            conn.execute(
                "UPDATE transactions SET category_ms=-1
                 WHERE id=?1 AND category_id=?2 AND category_source='manual' AND category_ms=0",
                params![posting, category],
            )?;
        }
    }
    Ok(())
}

const HOLD: &str =
    "(h.external_id LIKE 'pending-hold-portal-advanzia-%' OR h.external_id LIKE 'advanzia-hold-%')";
const MATCH: &str = "p.account_id = h.account_id AND p.booking_date = h.booking_date
    AND p.amount_cents = h.amount_cents AND p.currency = h.currency
    AND p.purpose = h.purpose COLLATE NOCASE AND trim(h.purpose) <> ''";
const UNLINKED: &str = "NOT EXISTS (SELECT 1 FROM advanzia_hold_matches m
    WHERE m.hold_id = h.id OR m.posting_id = p.id)";
const HAS_EDITS: &str =
    "((h.category_source = 'manual' AND h.category_id IS NOT NULL) OR h.note <> '')";
const WITHDRAWN: &str = "h.advanzia_hold_ms < 0 AND h.deleted_ms = -h.advanzia_hold_ms";
const ONLY_HOLD: &str = "NOT EXISTS (
    SELECT 1 FROM transactions other WHERE other.account_id=h.account_id
      AND other.booking_date=h.booking_date AND other.amount_cents=h.amount_cents
      AND other.currency=h.currency AND other.purpose=h.purpose COLLATE NOCASE
      AND other.id<>h.id
      AND (other.deleted_ms IS NULL OR (other.advanzia_hold_ms<0 AND other.deleted_ms=-other.advanzia_hold_ms))
      AND (other.external_id LIKE 'pending-hold-portal-advanzia-%' OR other.external_id LIKE 'advanzia-hold-%'))";

#[derive(Debug, PartialEq, Eq)]
struct Pair {
    hold: i64,
    posting: i64,
    category: Option<String>,
    category_ms: Option<i64>,
    note: Option<String>,
    note_ms: Option<i64>,
    initial_category_ms: Option<i64>,
}

const READ: &str =
    "SELECT hold_id, posting_id, category_uuid, category_ms, note, note_ms, initial_category_ms";

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Pair> {
    Ok(Pair {
        hold: row.get(0)?,
        posting: row.get(1)?,
        category: row.get(2)?,
        category_ms: row.get(3)?,
        note: row.get(4)?,
        note_ms: row.get(5)?,
        initial_category_ms: row.get(6)?,
    })
}

fn write(conn: &Connection, pair: &Pair) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO advanzia_hold_matches VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(hold_id, posting_id) DO UPDATE SET category_uuid=excluded.category_uuid,
            category_ms=excluded.category_ms, note=excluded.note, note_ms=excluded.note_ms,
            initial_category_ms=excluded.initial_category_ms
         WHERE category_uuid IS NOT excluded.category_uuid OR category_ms IS NOT excluded.category_ms
            OR note IS NOT excluded.note OR note_ms IS NOT excluded.note_ms
            OR initial_category_ms IS NOT excluded.initial_category_ms",
        params![
            pair.hold,
            pair.posting,
            pair.category,
            pair.category_ms,
            pair.note,
            pair.note_ms,
            pair.initial_category_ms
        ],
    )?;
    Ok(())
}

pub(in crate::connectors) fn take_over_open(
    conn: &Connection,
    open_holds: &[(i64, String)],
    inserted: &std::collections::HashSet<i64>,
) -> CoreResult<()> {
    // All imported postings (even an older or deleted posting) contribute to
    // ambiguity. A previously withdrawn matching hold also prevents an auto match.
    let mut candidates = conn.prepare_cached(&format!(
        "SELECT p.id, p.deleted_ms IS NULL FROM transactions h
           JOIN transactions p ON {MATCH} WHERE h.id=?1 AND {HAS_EDITS}
            AND p.external_id LIKE 'advanzia-post-%'
            AND {ONLY_HOLD}
           LIMIT 2"
    ))?;
    for (hold, _) in open_holds {
        let bookings = candidates
            .query_map([hold], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        if let [(posting, true)] = bookings.as_slice()
            && inserted.contains(posting)
        {
            transfer(conn, *hold, *posting)?;
        }
    }
    Ok(())
}

pub(super) fn transfer(conn: &Connection, hold: i64, posting: i64) -> CoreResult<bool> {
    let pair = conn.query_row(&format!(
        "SELECT h.id,p.id,c.uuid,h.category_ms,h.note,h.note_ms,
                p.category_source<>'manual' AND p.category_ms=0
                  AND NOT EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id=p.id),
                p.note='' AND p.note_ms=0
         FROM transactions h JOIN transactions p ON {MATCH}
         LEFT JOIN categories c ON c.id=h.category_id AND h.category_source='manual' AND c.deleted_ms IS NULL
         WHERE h.id=?1 AND p.id=?2 AND {HOLD} AND p.external_id LIKE 'advanzia-post-%'
            AND p.deleted_ms IS NULL AND (h.deleted_ms IS NULL OR {WITHDRAWN}) AND {UNLINKED}"
    ), params![hold, posting], |r| {
        let category = r.get::<_, bool>(6)?.then(|| r.get::<_, Option<String>>(2)).transpose()?.flatten();
        let note: String = r.get(4)?;
        let note = (r.get::<_, bool>(7)? && !note.is_empty()).then_some(note);
        let category_ms = if category.is_some() { Some(r.get(3)?) } else { None };
        Ok(Pair {
            hold, posting, category_ms, initial_category_ms: category_ms,
            note_ms: if note.is_some() { Some(r.get(5)?) } else { None },
            category, note,
        })
    }).optional()?;
    let Some(pair) = pair else {
        return Ok(false);
    };
    write(conn, &pair)?;
    reconcile(conn, pair, false)?;
    Ok(true)
}

fn live_category_id(conn: &Connection, uuid: Option<&str>) -> CoreResult<Option<i64>> {
    let Some(uuid) = uuid else { return Ok(None) };
    // A redirect may span multiple merges. UNION also bounds a malformed cycle.
    Ok(conn
        .query_row(
            "WITH RECURSIVE redirects(uuid) AS (
           SELECT ?1 UNION SELECT c.merged_into FROM categories c JOIN redirects r ON r.uuid=c.uuid
            WHERE c.deleted_ms IS NOT NULL AND c.merged_into IS NOT NULL
         )
         SELECT c.id FROM categories c JOIN redirects r ON r.uuid=c.uuid
          WHERE c.deleted_ms IS NULL",
            [uuid],
            |r| r.get(0),
        )
        .optional()?)
}

fn restore_category(conn: &Connection, hold: i64, category: i64, stamp: i64) -> CoreResult<()> {
    conn.execute(
        "UPDATE transactions SET category_id=?2, category_source='manual', rule_id=NULL
         WHERE id=?1 AND category_id IS NULL AND category_ms=?3",
        params![hold, category, stamp],
    )?;
    Ok(())
}

fn clear_copied_category(conn: &Connection, posting: i64) -> CoreResult<()> {
    conn.execute(
        "UPDATE transactions SET category_id=NULL, category_source='none', rule_id=NULL, category_ms=0
         WHERE id=?1 AND category_ms=-1",
        [posting],
    )?;
    Ok(())
}

fn reconcile(conn: &Connection, mut pair: Pair, collision: bool) -> CoreResult<()> {
    if collision {
        // Keep links to prevent replay, but revert inherited values on disputed postings.
        if let (Some(category), Some(stamp)) = (
            live_category_id(conn, pair.category.as_deref())?,
            pair.category_ms,
        ) {
            restore_category(conn, pair.hold, category, stamp)?;
        }
        clear_copied_category(conn, pair.posting)?;
        conn.execute(
            "UPDATE transactions SET note='', note_ms=0 WHERE id=?1 AND note_ms=-1",
            [pair.posting],
        )?;
        return Ok(());
    }

    let may_write: bool = conn.query_row(
        "SELECT (p.category_ms=-1 OR (p.category_ms=0 AND p.category_source<>'manual'))
             AND p.deleted_ms IS NULL
             AND NOT EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id=p.id)
         FROM transactions p WHERE p.id=?1",
        [pair.posting],
        |r| r.get(0),
    )?;
    if may_write {
        // A note-only link can still carry a category supplied by an offline peer.
        // Rules can advance category_ms. Compare only the user's original clear
        // timestamp with the pair so a later manual assignment still wins.
        let source: Option<(Option<String>, i64)> = conn.query_row(
            "SELECT c.uuid, CASE WHEN h.category_source='manual' THEN h.category_ms
                                 ELSE h.advanzia_category_clear_ms END
             FROM transactions h
             LEFT JOIN categories c ON h.category_source='manual' AND c.id=h.category_id AND c.deleted_ms IS NULL
             WHERE h.id=?1 AND (c.uuid IS NOT NULL
                   OR (h.category_source IN ('none','rule') AND h.advanzia_category_clear_ms>0))
                AND (h.deleted_ms IS NULL OR (h.advanzia_hold_ms<0 AND h.deleted_ms=-h.advanzia_hold_ms))",
            [pair.hold], |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?;
        if let Some((uuid, stamp)) = source
            && (Some(stamp), uuid.is_some(), std::cmp::Reverse(&uuid))
                > (
                    pair.category_ms,
                    pair.category.is_some(),
                    std::cmp::Reverse(&pair.category),
                )
        {
            pair.category = uuid;
            pair.category_ms = Some(stamp);
            write(conn, &pair)?;
        }
    }

    if may_write && pair.category.is_none() && pair.category_ms.is_some() {
        clear_copied_category(conn, pair.posting)?;
    }
    if let (Some(category), Some(stamp)) = (
        live_category_id(conn, pair.category.as_deref())?,
        pair.category_ms,
    ) {
        if may_write {
            conn.execute(
                "UPDATE transactions SET category_id=?2, category_source='manual', rule_id=NULL, category_ms=-1
                 WHERE id=?1 AND (category_id IS NOT ?2 OR category_source<>'manual' OR category_ms<>-1)",
                params![pair.posting, category],
            )?;
        }
        if may_write || Some(stamp) == pair.initial_category_ms {
            // Clear only the consumed revision, including a rule applied before
            // the link arrived. The original transfer remains consumed after a target edit.
            conn.execute(
                "UPDATE transactions SET category_id=NULL, category_source='none', rule_id=NULL
                 WHERE id=?1 AND category_ms=?2 AND category_id IS NOT NULL
                   AND (category_source='rule' OR (category_source='manual' AND category_id=?3))",
                params![pair.hold, stamp, category],
            )?;
        } else {
            // A peer may already have consumed this later revision. Keep (or
            // restore) it on the hold if a direct target edit prevents the copy.
            restore_category(conn, pair.hold, category, stamp)?;
        }
    }
    if let Some(note) = &pair.note {
        conn.execute(
            "UPDATE transactions SET note=?2, note_ms=-1 WHERE id=?1 AND deleted_ms IS NULL
               AND (note_ms=-1 OR (note_ms=0 AND note='')) AND (note IS NOT ?2 OR note_ms=0)",
            params![pair.posting, note],
        )?;
    }
    Ok(())
}

pub(crate) fn merge_attached(conn: &Connection, booking_map: &HashMap<i64, i64>) -> CoreResult<()> {
    let mut clears = conn.prepare(
        "SELECT id,advanzia_category_clear_ms FROM other.transactions WHERE advanzia_category_clear_ms>0",
    )?;
    let mut update = conn.prepare(
        "UPDATE transactions SET advanzia_category_clear_ms=?2
         WHERE id=?1 AND advanzia_category_clear_ms<?2",
    )?;
    for clear in clears.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (other_id, stamp) = clear?;
        if let Some(id) = booking_map.get(&other_id) {
            update.execute(params![id, stamp])?;
        }
    }
    let incoming = conn
        .prepare(&format!("{READ} FROM other.advanzia_hold_matches"))?
        .query_map([], read)?
        .collect::<Result<Vec<_>, _>>()?;
    for mut pair in incoming {
        let (Some(&hold), Some(&posting)) =
            (booking_map.get(&pair.hold), booking_map.get(&pair.posting))
        else {
            continue;
        };
        pair.hold = hold;
        pair.posting = posting;
        let local = conn
            .query_row(
                &format!(
                    "{READ} FROM main.advanzia_hold_matches WHERE hold_id=?1 AND posting_id=?2"
                ),
                params![hold, posting],
                read,
            )
            .optional()?;
        if let Some(local) = local {
            // A note-only link provides no evidence about the first category transfer.
            pair.initial_category_ms = local
                .initial_category_ms
                .into_iter()
                .chain(pair.initial_category_ms)
                .min();
            if (
                local.category_ms,
                local.category.is_some(),
                std::cmp::Reverse(&local.category),
            ) > (
                pair.category_ms,
                pair.category.is_some(),
                std::cmp::Reverse(&pair.category),
            ) {
                pair.category = local.category;
                pair.category_ms = local.category_ms;
            }
            if (local.note_ms, &local.note) > (pair.note_ms, &pair.note) {
                pair.note = local.note;
                pair.note_ms = local.note_ms;
            }
        }
        write(conn, &pair)?;
    }
    let links = conn
        .prepare(&format!(
            "{READ} FROM main.advanzia_hold_matches ORDER BY hold_id,posting_id"
        ))?
        .query_map([], read)?
        .collect::<Result<Vec<_>, _>>()?;
    for pair in links {
        let collision: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM advanzia_hold_matches
             WHERE (hold_id=?1 AND posting_id<>?2) OR (posting_id=?2 AND hold_id<>?1))",
            params![pair.hold, pair.posting],
            |r| r.get(0),
        )?;
        reconcile(conn, pair, collision)?;
    }
    Ok(())
}

fn delayed_candidates(conn: &Connection, posting: i64) -> CoreResult<Vec<i64>> {
    let mut s = conn.prepare_cached(&format!(
        "SELECT h.id FROM transactions p JOIN transactions h ON {MATCH}
          WHERE p.id=?1 AND p.deleted_ms IS NULL AND p.external_id LIKE 'advanzia-post-%'
            AND {HOLD} AND {WITHDRAWN} AND {HAS_EDITS} AND {UNLINKED}
            AND ((h.note<>'' AND p.note='' AND p.note_ms=0)
                 OR (h.category_source='manual' AND h.category_id IS NOT NULL
                     AND p.category_source<>'manual' AND p.category_ms=0
                     AND NOT EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id=p.id)))
            AND {ONLY_HOLD}
            AND NOT EXISTS (SELECT 1 FROM transactions other WHERE other.account_id=p.account_id
                AND other.booking_date=p.booking_date AND other.amount_cents=p.amount_cents
                AND other.currency=p.currency AND other.purpose=p.purpose COLLATE NOCASE
                AND other.id<>p.id AND other.external_id LIKE 'advanzia-post-%')
          ORDER BY h.id LIMIT 2"
    ))?;
    Ok(s.query_map([posting], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

#[uniffi::export]
impl Vault {
    /// An already withdrawn hold is a suggestion only; its absence is not a booking confirmation.
    pub fn advanzia_delayed_hold_match(&self, posting_id: i64) -> CoreResult<Option<i64>> {
        let db = self.db()?;
        let hits = delayed_candidates(&db, posting_id)?;
        Ok(if let [hold] = hits.as_slice() {
            Some(*hold)
        } else {
            None
        })
    }

    /// The caller explicitly confirms that the hidden hold and booking are the same payment.
    pub fn confirm_advanzia_delayed_hold(&self, posting_id: i64, hold_id: i64) -> CoreResult<()> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        if delayed_candidates(&tx, posting_id)?.as_slice() != [hold_id]
            || !transfer(&tx, hold_id, posting_id)?
        {
            return Err(CoreError::invalid(crate::i18n::tr(
                "Die Vormerkung kann dieser Buchung nicht mehr zugeordnet werden.",
            )));
        }
        tx.commit()?;
        Ok(())
    }
}
