//! A completed Advanzia metadata transfer belongs to two stored booking identities.
//! A copied destination edit has stamp zero; an explicit user edit or clear wins.
use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{CoreError, CoreResult};
use crate::vault::Vault;

pub(crate) const CAN_CATEGORIZE: &str = "NOT EXISTS (
    SELECT 1 FROM advanzia_hold_matches m WHERE m.hold_id=t.id
     AND t.category_id IS NULL AND m.category_ms=t.category_ms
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
}

const READ: &str = "SELECT hold_id, posting_id, category_uuid, category_ms, note, note_ms";

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Pair> {
    Ok(Pair {
        hold: row.get(0)?,
        posting: row.get(1)?,
        category: row.get(2)?,
        category_ms: row.get(3)?,
        note: row.get(4)?,
        note_ms: row.get(5)?,
    })
}

fn write(conn: &Connection, pair: &Pair) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO advanzia_hold_matches VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(hold_id, posting_id) DO UPDATE SET category_uuid=excluded.category_uuid,
            category_ms=excluded.category_ms, note=excluded.note, note_ms=excluded.note_ms
         WHERE category_uuid IS NOT excluded.category_uuid OR category_ms IS NOT excluded.category_ms
            OR note IS NOT excluded.note OR note_ms IS NOT excluded.note_ms",
        params![
            pair.hold,
            pair.posting,
            pair.category,
            pair.category_ms,
            pair.note,
            pair.note_ms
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
        Ok(Pair {
            hold, posting,
            category_ms: if category.is_some() { Some(r.get(3)?) } else { None },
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

fn reconcile(conn: &Connection, mut pair: Pair, collision: bool) -> CoreResult<()> {
    if collision {
        // Two replicas linked different endpoints. Keep any explicit edits, undo
        // only values still owned by an automatic transfer, and keep the links
        // so another fetch cannot repeat either transfer.
        if let (Some(uuid), Some(stamp)) = (&pair.category, pair.category_ms) {
            conn.execute(
                "UPDATE transactions SET category_id=(SELECT id FROM categories WHERE uuid=?2 AND deleted_ms IS NULL),
                    category_source=CASE WHEN EXISTS (SELECT 1 FROM categories WHERE uuid=?2 AND deleted_ms IS NULL)
                                         THEN 'manual' ELSE 'none' END
                 WHERE id=?1 AND category_id IS NULL AND category_ms=?3
                   AND EXISTS (SELECT 1 FROM categories WHERE uuid=?2 AND deleted_ms IS NULL)",
                params![pair.hold, uuid, stamp],
            )?;
            conn.execute(
                "UPDATE transactions SET category_id=NULL, category_source='none'
                 WHERE id=?1 AND category_ms=0 AND category_source='manual'
                   AND category_id=(SELECT id FROM categories WHERE uuid=?2)",
                params![pair.posting, uuid],
            )?;
        }
        if let Some(note) = &pair.note {
            conn.execute(
                "UPDATE transactions SET note='' WHERE id=?1 AND note_ms=0 AND note=?2",
                params![pair.posting, note],
            )?;
        }
        return Ok(());
    }

    if let Some(source_stamp) = pair.category_ms {
        let source: Option<(String, i64)> = conn.query_row(
            "SELECT c.uuid,h.category_ms FROM transactions h JOIN categories c ON c.id=h.category_id
             WHERE h.id=?1 AND h.category_source='manual' AND c.deleted_ms IS NULL
                AND (h.deleted_ms IS NULL OR (h.advanzia_hold_ms<0 AND h.deleted_ms=-h.advanzia_hold_ms))",
            [pair.hold], |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?;
        let may_write: bool = conn.query_row(
            "SELECT p.category_ms=0 AND p.deleted_ms IS NULL
                 AND NOT EXISTS (SELECT 1 FROM transaction_splits WHERE transaction_id=p.id)
             FROM transactions p WHERE p.id=?1",
            [pair.posting],
            |r| r.get(0),
        )?;
        if may_write {
            if let Some((uuid, stamp)) = source
                && (stamp > source_stamp
                    || (stamp == source_stamp && Some(&uuid) < pair.category.as_ref()))
            {
                pair.category = Some(uuid);
                pair.category_ms = Some(stamp);
                write(conn, &pair)?;
            }
            conn.execute(
                "UPDATE transactions SET category_id=c.id, category_source='manual', rule_id=NULL
                 FROM categories c WHERE transactions.id=?1 AND c.uuid=?2 AND c.deleted_ms IS NULL
                   AND (transactions.category_id IS NOT c.id OR transactions.category_source<>'manual')",
                params![pair.posting, pair.category],
            )?;
        }
        // A transfer is not a newer user edit. Clear the consumed revision,
        // including a rule result produced before the peer's link was merged.
        // Leave any newer manual source edit alone when the destination was edited.
        conn.execute(
            "UPDATE transactions SET category_id=NULL, category_source='none', rule_id=NULL
             WHERE id=?1 AND category_ms=?2 AND category_id IS NOT NULL
               AND (category_source='rule' OR (category_source='manual'
                   AND category_id=(SELECT id FROM categories WHERE uuid=?3)))",
            params![pair.hold, pair.category_ms, pair.category],
        )?;
    }
    if let Some(note) = &pair.note {
        conn.execute(
            "UPDATE transactions SET note=?2 WHERE id=?1 AND deleted_ms IS NULL AND note_ms=0 AND note IS NOT ?2",
            params![pair.posting, note],
        )?;
    }
    Ok(())
}

pub(crate) fn merge_attached(conn: &Connection, booking_map: &HashMap<i64, i64>) -> CoreResult<()> {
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
            if (local.category_ms, std::cmp::Reverse(&local.category))
                > (pair.category_ms, std::cmp::Reverse(&pair.category))
            {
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
