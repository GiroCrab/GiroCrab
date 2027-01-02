//! Merges the stored documents of another device into this vault (#2124), after accounts
//! and bookings.
//!
//! Two rows are the same document if they have the same `uuid`, the same `source_url`
//! (the bank's own document), or, for files without one, the same bytes on the same
//! booking (or on none on one side). Such copies then share the smaller `uuid`.
//!
//! A deletion stays. It takes the row with its `uuid` and any copy of the same
//! `source_url` stored before it; a later fetch of that bank document is a new one.
//!
//! Booking and account: the newest assignment of the user wins (`updated_ms`). Where
//! neither device's user assigned anything, a missing booking or account is filled in;
//! where both devices set one, the copy with the smaller `uuid` decides, so the devices
//! end the same. The read status follows `seen_ms` in the same way.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use crate::error::CoreResult;
use crate::sync_merge::stamped::Stamped;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    id: i64,
    uuid: String,
    hash: String,
    source: String,
    created_at: i64,
    booking: Option<i64>,
    account: Option<i64>,
    doc_date: String,
    seen: Stamped<Option<i64>>,
    updated_ms: i64,
    /// The user took it off its booking: matching must not link it again.
    unlinked: bool,
    /// Its booking or account did not come over: that says nothing about ours.
    lost_booking: bool,
    lost_account: bool,
}

/// The rows of `schema` without their files; `booking_documents_sync` answers it (a test
/// checks the plan).
fn load_sql(schema: &str) -> String {
    format!(
        "SELECT d.id, d.uuid, d.content_sha256, d.source_url, d.created_at, d.booking_id,
                d.account_id, d.doc_date, d.seen_at, d.updated_ms, d.seen_ms,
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
                hash: r.get(2)?,
                source: r.get(3)?,
                created_at: r.get(4)?,
                booking: r.get(5)?,
                account: r.get(6)?,
                doc_date: r.get(7)?,
                seen: Stamped::new(r.get(8)?, r.get(10)?),
                updated_ms: r.get(9)?,
                unlinked: r.get(11)?,
                lost_booking: false,
                lost_account: false,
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

/// Which local row each row of `other` is: by `uuid`, else by source, else by content.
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
    let mut by_hash: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, r) in local.iter().enumerate() {
        if r.source.is_empty() && !taken.contains(&i) {
            by_hash.entry(r.hash.as_str()).or_default().push(i);
        }
    }
    for (o, row) in other.iter().enumerate() {
        if found[o].is_none()
            && let Some(&i) = by_source.get(row.source.as_str())
        {
            found[o] = Some(i);
            taken.insert(i);
        }
    }
    // the same booking first, then a copy that has none on one side
    for exact in [true, false] {
        for (o, row) in other.iter().enumerate() {
            if found[o].is_some() || !row.source.is_empty() {
                continue;
            }
            let fits = |i: &&usize| {
                let booking = local[**i].booking;
                !taken.contains(*i)
                    && if exact {
                        booking == row.booking
                    } else {
                        booking.is_none() || row.booking.is_none()
                    }
            };
            if let Some(&i) = by_hash
                .get(row.hash.as_str())
                .and_then(|c| c.iter().find(fits))
            {
                found[o] = Some(i);
                taken.insert(i);
            }
        }
    }
    found
}

/// What `mine` becomes next to `theirs` (ids of `theirs` already local).
fn combine(mine: &Row, theirs: &Row) -> Row {
    let mut out = mine.clone();
    if mine.uuid > theirs.uuid {
        out.uuid = theirs.uuid.clone();
    }
    if theirs.updated_ms > mine.updated_ms {
        if !theirs.lost_booking {
            out.booking = theirs.booking;
            out.unlinked = theirs.unlinked;
        }
        if !theirs.lost_account {
            out.account = theirs.account;
        }
        out.updated_ms = theirs.updated_ms;
    } else if theirs.updated_ms == mine.updated_ms {
        // Where both hold a value, the row with the smaller `uuid` decides: both devices
        // know both uuids, so both end the same.
        let theirs_decides = theirs.uuid < mine.uuid;
        if out.booking.is_none() && !out.unlinked {
            out.booking = theirs.booking;
            out.unlinked = theirs.unlinked;
        } else if theirs_decides && theirs.booking.is_some() && !theirs.lost_booking {
            out.booking = theirs.booking;
        }
        out.account = match (out.account, theirs.account) {
            (Some(_), Some(t)) if theirs_decides && !theirs.lost_account => Some(t),
            (m, t) => m.or(t),
        };
    }
    out.seen.merge(&theirs.seen);
    if theirs.doc_date > out.doc_date {
        out.doc_date.clone_from(&theirs.doc_date);
    }
    out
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
/// -> local id. Returns how many documents were added or changed here.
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
        row.lost_booking = row.booking.is_some() && booking.is_none();
        row.booking = booking;
        let mut account = row.account.and_then(|a| acc_map.get(&a).copied());
        if let Some(a) = account
            && let Some(bank) =
                crate::sync_merge::twins::folded_account(conn, a, &mut folded_accounts)?
        {
            account = Some(bank);
        }
        row.lost_account = row.account.is_some() && account.is_none();
        row.account = account;
    }

    let mut changed = 0u32;
    for (theirs, mine) in other.iter().zip(pair(&local, &other)) {
        let Some(mine) = mine.map(|i| &local[i]) else {
            // the file goes from one database to the other without passing through here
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
        let new = combine(mine, theirs);
        let visible = (
            new.booking,
            new.account,
            new.seen.value.is_some(),
            &new.doc_date,
        ) != (
            mine.booking,
            mine.account,
            mine.seen.value.is_some(),
            &mine.doc_date,
        );
        if visible
            || new.uuid != mine.uuid
            || new.updated_ms != mine.updated_ms
            || new.seen != mine.seen
        {
            // writing a row rewrites its stored file blob: only where something differs
            conn.execute(
                "UPDATE booking_documents SET uuid = ?2, booking_id = ?3, account_id = ?4,
                        doc_date = ?5, seen_at = ?6, updated_ms = ?7, seen_ms = ?8
                  WHERE id = ?1",
                params![
                    mine.id,
                    new.uuid,
                    new.booking,
                    new.account,
                    new.doc_date,
                    new.seen.value,
                    new.updated_ms,
                    new.seen.ms
                ],
            )?;
        }
        if new.unlinked != mine.unlinked {
            set_unlinked(conn, mine.id, new.unlinked)?;
        }
        changed += u32::from(visible);
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_merge::stamped::assert_semilattice;

    fn sample_doc(
        uuid: &str,
        booking: Option<i64>,
        account: Option<i64>,
        updated_ms: i64,
        doc_date: &str,
        seen_at: Option<i64>,
        seen_ms: i64,
    ) -> Row {
        Row {
            id: 0,
            uuid: uuid.into(),
            hash: "sha256-same".into(),
            source: "bank:doc:1".into(),
            created_at: 1000,
            booking,
            account,
            doc_date: doc_date.into(),
            seen: Stamped::new(seen_at, seen_ms),
            updated_ms,
            unlinked: false,
            lost_booking: false,
            lost_account: false,
        }
    }

    #[test]
    fn document_combine_is_a_semilattice() {
        let a = sample_doc("u1", Some(10), Some(1), 100, "2026-01-01", Some(500), 100);
        let b = sample_doc("u2", Some(20), None, 100, "2026-01-05", Some(600), 100);
        let c = sample_doc("u3", None, Some(2), 200, "", None, 50);
        assert_semilattice(&a, &b, &c, combine);
        // At equal seen_ms, larger seen_at wins symmetrically; later non-empty doc_date wins
        let ab = combine(&a, &b);
        assert_eq!(ab.seen.value, Some(600));
        assert_eq!(ab.doc_date, "2026-01-05");
        assert_eq!(ab.uuid, "u1");
    }

    #[test]
    fn unchanged_document_merge_does_not_rewrite_row() {
        let dir = crate::test_support::TempDir::new("girocrab-document-noop");
        let key = vec![6u8; 32];
        let a =
            crate::vault::Vault::open(dir.join("a.db").to_string_lossy().to_string(), key.clone())
                .unwrap();
        let b =
            crate::vault::Vault::open(dir.join("b.db").to_string_lossy().to_string(), key.clone())
                .unwrap();
        for v in [&a, &b] {
            v.db()
                .unwrap()
                .execute(
                    "INSERT INTO booking_documents(title, doc_type, mime_type, file_name, pdf_bytes,
                            source_url, doc_date, created_at, seen_at, uuid, content_sha256,
                            updated_ms, seen_ms)
                     VALUES ('Auszug', 'statement', 'application/pdf', 'a.pdf', X'25504446',
                             'bank:1', '2026-01-10', 1000, 1200, 'doc-uuid-1', 'hash-1', 100, 100)",
                    [],
                )
                .unwrap();
        }
        let st = a.merge_other_vault(b.file_path(), key).unwrap();
        assert_eq!(st.documents_updated, 0);
        assert_eq!(
            st.changes, 0,
            "merging an identical stored document must not UPDATE booking_documents"
        );
    }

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
