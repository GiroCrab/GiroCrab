//! Merges the stored documents of another device into this vault (#2124), after accounts
//! and bookings.
//!
//! Two rows are the same document if they have the same `uuid` or the same `source_url`
//! (the bank's own document). Such copies then share the smaller `uuid`.
//!
//! A deletion stays. It takes the row with its `uuid` and any copy of the same
//! `source_url` stored before it; a later fetch of that bank document is a new one.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use crate::error::CoreResult;

struct Row {
    id: i64,
    uuid: String,
    source: String,
    created_at: i64,
    booking: Option<i64>,
    account: Option<i64>,
    /// The user took it off its booking: matching must not link it again.
    unlinked: bool,
}

/// The rows of `schema` without their files; `booking_documents_sync` answers it (a test
/// checks the plan).
fn load_sql(schema: &str) -> String {
    format!(
        "SELECT d.id, d.uuid, d.source_url, d.created_at, d.booking_id, d.account_id,
                EXISTS (SELECT 1 FROM {schema}.settings WHERE key = 'doc.unlinked.' || d.id)
           FROM {schema}.booking_documents d INDEXED BY booking_documents_sync
          WHERE d.uuid IS NOT NULL ORDER BY d.uuid"
    )
}

fn load(conn: &Connection, schema: &str) -> CoreResult<Vec<Row>> {
    let rows = conn
        .prepare(&load_sql(schema))?
        .query_map([], |r| {
            Ok(Row {
                id: r.get(0)?,
                uuid: r.get(1)?,
                source: r.get(2)?,
                created_at: r.get(3)?,
                booking: r.get(4)?,
                account: r.get(5)?,
                unlinked: r.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

struct Tombstones {
    uuids: HashSet<String>,
    /// `source_url` -> time of its latest deletion, in seconds
    sources: HashMap<String, i64>,
}

impl Tombstones {
    /// The union of both vaults', written to `main`.
    fn merge(conn: &Connection) -> CoreResult<Self> {
        conn.execute(
            "INSERT INTO main.document_tombstones(uuid, content_sha256, source_url, deleted_ms)
             SELECT uuid, content_sha256, source_url, deleted_ms FROM other.document_tombstones
              WHERE true
             ON CONFLICT(uuid) DO UPDATE SET deleted_ms = excluded.deleted_ms
              WHERE excluded.deleted_ms > deleted_ms",
            [],
        )?;
        let mut stones = Self {
            uuids: HashSet::new(),
            sources: HashMap::new(),
        };
        let mut read =
            conn.prepare("SELECT uuid, source_url, deleted_ms FROM main.document_tombstones")?;
        let mut rows = read.query([])?;
        while let Some(r) = rows.next()? {
            stones.uuids.insert(r.get(0)?);
            let source: String = r.get(1)?;
            if !source.is_empty() {
                let at = r.get::<_, i64>(2)? / 1000;
                let latest = stones.sources.entry(source).or_insert(at);
                *latest = (*latest).max(at);
            }
        }
        Ok(stones)
    }

    fn covers(&self, row: &Row) -> bool {
        self.uuids.contains(&row.uuid)
            || self
                .sources
                .get(&row.source)
                .is_some_and(|&at| row.created_at < at)
    }
}

/// Which local row each row of `other` is: by `uuid`, else by source.
fn pair(local: &[Row], other: &[Row]) -> Vec<Option<usize>> {
    let mut found = vec![None; other.len()];
    let mut taken = HashSet::new();
    let by_uuid: HashMap<&str, usize> = local
        .iter()
        .enumerate()
        .map(|(i, r)| (r.uuid.as_str(), i))
        .collect();
    for (o, row) in other.iter().enumerate() {
        if let Some(&i) = by_uuid.get(row.uuid.as_str()) {
            found[o] = Some(i);
            taken.insert(i);
        }
    }
    // a row whose `uuid` the other vault knows is spoken for
    let by_source: HashMap<&str, usize> = local
        .iter()
        .enumerate()
        .filter(|(i, r)| !r.source.is_empty() && !taken.contains(i))
        .map(|(i, r)| (r.source.as_str(), i))
        .collect();
    for (o, row) in other.iter().enumerate() {
        if found[o].is_none()
            && let Some(&i) = by_source.get(row.source.as_str())
        {
            found[o] = Some(i);
        }
    }
    found
}

fn set_unlinked(conn: &Connection, id: i64, unlinked: bool) -> CoreResult<()> {
    let key = format!("doc.unlinked.{id}");
    if unlinked {
        conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, '1')",
            [key],
        )?;
    } else {
        conn.execute("DELETE FROM settings WHERE key = ?1", [key])?;
    }
    Ok(())
}

/// Merges `other.booking_documents` into `main`; `acc_map` / `booking_map`: id in `other`
/// -> local id. Returns how many documents were added here.
pub(crate) fn merge_attached(
    conn: &Connection,
    acc_map: &HashMap<i64, i64>,
    booking_map: &HashMap<i64, i64>,
) -> CoreResult<u32> {
    let stones = Tombstones::merge(conn)?;
    let (dead, local): (Vec<Row>, Vec<Row>) = load(conn, "main")?
        .into_iter()
        .partition(|r| stones.covers(r));
    super::remove_stored(conn, &dead.iter().map(|r| r.id).collect::<Vec<_>>())?;

    let mut other: Vec<Row> = load(conn, "other")?
        .into_iter()
        .filter(|r| !stones.covers(r))
        .collect();
    // ids as they are here; a booking or account folded into another follows it
    let (mut folded_bookings, mut folded_accounts) = (HashMap::new(), HashMap::new());
    for row in &mut other {
        let mut booking = row.booking.and_then(|b| booking_map.get(&b).copied());
        if let Some(b) = booking
            && let Some(copy) =
                crate::sync_merge::twins::folded_booking(conn, b, &mut folded_bookings)?
        {
            booking = Some(copy);
        }
        row.booking = booking;
        let mut account = row.account.and_then(|a| acc_map.get(&a).copied());
        if let Some(a) = account
            && let Some(bank) =
                crate::sync_merge::twins::folded_account(conn, a, &mut folded_accounts)?
        {
            account = Some(bank);
        }
        row.account = account;
    }

    let mut changed = 0u32;
    for (theirs, mine) in other.iter().zip(pair(&local, &other)) {
        let Some(mine) = mine.map(|i| &local[i]) else {
            // ignored: a row without identity holds the source already
            let added = conn.execute(
                "INSERT OR IGNORE INTO main.booking_documents(booking_id, account_id, title, doc_type,
                        mime_type, file_name, pdf_bytes, source_url, doc_date, created_at,
                        seen_at, uuid, content_sha256, updated_ms, seen_ms)
                 SELECT ?2, ?3, title, doc_type, mime_type, file_name, pdf_bytes, source_url,
                        doc_date, created_at, seen_at, uuid, content_sha256, updated_ms, seen_ms
                   FROM other.booking_documents WHERE uuid = ?1",
                params![theirs.uuid, theirs.booking, theirs.account],
            )?;
            if added > 0 {
                set_unlinked(conn, conn.last_insert_rowid(), theirs.unlinked)?;
                changed += 1;
            }
            continue;
        };
        // both copies share the smaller identity from now on
        if theirs.uuid < mine.uuid {
            conn.execute(
                "UPDATE booking_documents SET uuid = ?2 WHERE id = ?1",
                params![mine.id, theirs.uuid],
            )?;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparing_documents_does_not_read_their_files() {
        let dir = crate::test_support::TempDir::new("girocrab-document-plan");
        let path = dir.join("v.db").to_string_lossy().to_string();
        let v = crate::vault::Vault::open(path, vec![6u8; 32]).unwrap();
        let db = v.db().unwrap();
        let plan: Vec<String> = db
            .prepare(&format!("EXPLAIN QUERY PLAN {}", load_sql("main")))
            .unwrap()
            .query_map([], |r| r.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|l| l.contains("COVERING INDEX booking_documents_sync")),
            "{plan:?}"
        );
    }
}
