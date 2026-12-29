//! Merges the stored documents of another device into this vault (#2124), after accounts
//! and bookings.
//!
//! Two rows are the same document if they have the same `uuid`, the same `source_url`
//! (the bank's own document), or, for files without one, the same bytes on the same
//! booking (or on none on one side). DAB imports also deduplicate byte-identical PDFs
//! across compatible source keys (legacy local IDs or manual/automatic capture). Such copies
//! then share the smaller `uuid`, except when a manual DAB capture is paired
//! with an independently known bank ID: that row keeps its bank-document UUID.
//!
//! A deletion stays. It takes the row with its `uuid` and any copy of the same
//! `source_url` (or byte-identical compatible DAB source) stored before it; a later fetch of
//! that bank document is a new one. Within the same second DAB deletion wins,
//! as creation timestamps cannot establish finer ordering.
//!
//! Booking and account: the newest assignment of the user wins (`updated_ms`). Where
//! neither device's user assigned anything, a missing booking or account is filled in;
//! where both devices set one, the copy with the smaller `uuid` decides, so the devices
//! end the same. The read status follows `seen_ms` in the same way.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use crate::error::CoreResult;

#[derive(Clone)]
struct Row {
    id: i64,
    uuid: String,
    hash: String,
    source: String,
    created_at: i64,
    booking: Option<i64>,
    account: Option<i64>,
    doc_date: String,
    seen_at: Option<i64>,
    updated_ms: i64,
    seen_ms: i64,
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
                seen_at: r.get(8)?,
                updated_ms: r.get(9)?,
                seen_ms: r.get(10)?,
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
    dab_hashes: HashMap<String, Vec<(String, i64)>>,
}

impl Tombstones {
    /// The union of both vaults', written to `main`.
    fn merge(conn: &Connection) -> CoreResult<Self> {
        // A shared DAB document can acquire a bank source on only one device.
        // When both devices delete it, keep the UUID tombstone and each source
        // with its own time. The variant keys are deterministic UUIDs in a
        // separate namespace; they never refer to a stored document. Keeping
        // them in the existing tombstone table also carries them to third peers.
        let variants = conn.prepare(
            "SELECT m.uuid, m.content_sha256, m.source_url, m.deleted_ms, o.source_url, o.deleted_ms
               FROM main.document_tombstones m JOIN other.document_tombstones o ON o.uuid=m.uuid
              WHERE m.content_sha256=o.content_sha256 AND m.content_sha256<>''
                AND m.source_url<>o.source_url
                AND (m.source_url='' OR m.source_url LIKE 'dab:%')
                AND (o.source_url='' OR o.source_url LIKE 'dab:%')",
        )?.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
            r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?, r.get::<_, i64>(5)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        for (original, hash, a, a_ms, b, b_ms) in &variants {
            for (source, at) in [(a, a_ms), (b, b_ms)] {
                if source.is_empty() {
                    continue;
                }
                let key = format!("girocrab-dab-tombstone-source-v1\0{original}\0{hash}\0{source}");
                let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, key.as_bytes()).to_string();
                conn.execute(
                    "INSERT INTO main.document_tombstones(uuid,content_sha256,source_url,deleted_ms)
                     VALUES (?1,?2,?3,?4) ON CONFLICT(uuid) DO UPDATE SET deleted_ms=MAX(deleted_ms,excluded.deleted_ms)",
                    params![id, hash, source, at],
                )?;
            }
        }
        conn.execute(
            "INSERT INTO main.document_tombstones(uuid, content_sha256, source_url, deleted_ms)
             SELECT uuid, content_sha256, source_url, deleted_ms FROM other.document_tombstones
              WHERE true
             ON CONFLICT(uuid) DO UPDATE SET deleted_ms = excluded.deleted_ms
              WHERE excluded.deleted_ms > deleted_ms",
            [],
        )?;
        // The shared original UUID still wins outright, but must not attach
        // the newer deletion time to the older, possibly broader source.
        for (original, ..) in variants {
            conn.execute(
                "UPDATE main.document_tombstones SET source_url='' WHERE uuid=?1",
                [original],
            )?;
        }
        let mut stones = Self {
            uuids: HashSet::new(),
            sources: HashMap::new(),
            dab_hashes: HashMap::new(),
        };
        let mut read = conn.prepare(
            "SELECT uuid, source_url, deleted_ms, content_sha256 FROM main.document_tombstones",
        )?;
        let mut rows = read.query([])?;
        while let Some(r) = rows.next()? {
            stones.uuids.insert(r.get(0)?);
            let source: String = r.get(1)?;
            if !source.is_empty() {
                let at = r.get::<_, i64>(2)? / 1000;
                if source.starts_with("dab:") {
                    let hash: String = r.get(3)?;
                    if !hash.is_empty() {
                        stones
                            .dab_hashes
                            .entry(hash)
                            .or_default()
                            .push((source.clone(), at));
                    }
                }
                let latest = stones.sources.entry(source).or_insert(at);
                *latest = (*latest).max(at);
            }
        }
        Ok(stones)
    }

    fn covers(&self, row: &Row) -> bool {
        self.uuids.contains(&row.uuid)
            || self.sources.get(&row.source).is_some_and(|&at| {
                row.created_at < at || (row.source.starts_with("dab:") && row.created_at == at)
            })
            || (row.source.starts_with("dab:")
                && self.dab_hashes.get(&row.hash).is_some_and(|entries| {
                    entries.iter().any(|(source, at)| {
                        row.created_at <= *at && compatible_dab_sources(&row.source, source)
                    })
                }))
    }
}

/// An identical file may be captured manually or by the Postmanager and
/// pre-release local numeric IDs are not portable. Never infer identity between
/// two known different portable logins or distinct bank document IDs.
fn compatible_dab_sources(left: &str, right: &str) -> bool {
    fn parts(source: &str) -> Option<(&str, Option<&str>)> {
        if !source.starts_with("dab:") {
            return None;
        }
        source
            .split_once(":post:")
            .map(|(login, id)| (login, Some(id)))
            .or_else(|| source.split_once(":file:").map(|(login, _)| (login, None)))
    }
    let (Some((a, a_id)), Some((b, b_id))) = (parts(left), parts(right)) else {
        return false;
    };
    (a == b || !a.starts_with("dab:v2:") || !b.starts_with("dab:v2:"))
        && (a_id.is_none() || b_id.is_none() || a_id == b_id)
}

/// A local recapture must not report a successful new save with a timestamp
/// that an already-known tombstone would immediately cover on merge. The
/// vault stores creation seconds; reject this narrow window, rather than
/// silently losing the newly created PDF or inventing a future timestamp.
pub(crate) fn dab_recapture_conflict(
    conn: &Connection,
    source: &str,
    hash: &str,
    created_second: i64,
) -> CoreResult<bool> {
    let mut read = conn.prepare(
        "SELECT source_url,content_sha256 FROM document_tombstones
          WHERE deleted_ms >= ?1 AND (source_url=?2 OR content_sha256=?3)",
    )?;
    let mut rows = read.query(params![created_second.saturating_mul(1000), source, hash])?;
    while let Some(row) = rows.next()? {
        let deleted_source: String = row.get(0)?;
        let deleted_hash: String = row.get(1)?;
        if deleted_source == source
            || (deleted_hash == hash && compatible_dab_sources(source, &deleted_source))
        {
            return Ok(true);
        }
    }
    Ok(false)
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
    // DAB's importer rejects byte-identical PDFs regardless of capture method.
    // Legacy numeric connection IDs and manual captures may have other sources.
    let mut dab_by_hash: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, row) in local.iter().enumerate() {
        if row.source.starts_with("dab:") && !row.hash.is_empty() && !taken.contains(&i) {
            dab_by_hash.entry(row.hash.as_str()).or_default().push(i);
        }
    }
    for (o, row) in other.iter().enumerate() {
        if found[o].is_none()
            && row.source.starts_with("dab:")
            && let Some(&i) = dab_by_hash.get(row.hash.as_str()).and_then(|c| {
                c.iter().find(|i| {
                    !taken.contains(*i) && compatible_dab_sources(&local[**i].source, &row.source)
                })
            })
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

/// A manual DAB capture can acquire its bank ID after a later Postmanager
/// fetch. Only propagate it to the same portable login and file on merge.
/// Never replace an already-known bank ID or relabel another login's PDF.
fn promoted_dab_source(mine: &Row, theirs: &Row) -> bool {
    if mine.hash.is_empty() || mine.hash != theirs.hash || theirs.lost_account {
        return false;
    }
    let Some((prefix, hash)) = mine.source.split_once(":file:") else {
        return false;
    };
    prefix.starts_with("dab:v2:")
        && hash == mine.hash
        && theirs
            .source
            .strip_prefix(prefix)
            .is_some_and(|s| s.starts_with(":post:"))
}

/// What `mine` becomes next to `theirs` (ids of `theirs` already local).
fn combine(mine: &Row, theirs: &Row, same_uuid_account_prefers_theirs: bool) -> Row {
    let mut out = mine.clone();
    let promotes = promoted_dab_source(mine, theirs);
    if promotes {
        out.source = theirs.source.clone();
        // The bank capture has its own identity and creation time. A deletion
        // between the manual capture and this fetch must not erase the later PDF.
        out.created_at = theirs.created_at;
    }
    // When pairing independent manual and Postmanager copies, keep the
    // bank document's UUID. Otherwise the smaller manual UUID can be adopted
    // by different bank IDs on separate devices and erroneously pair them
    // by UUID in a later merge.
    if promotes {
        out.uuid = theirs.uuid.clone();
    } else if !promoted_dab_source(theirs, mine) && mine.uuid > theirs.uuid {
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
            (Some(_), Some(t))
                if (theirs_decides
                    || (mine.uuid == theirs.uuid && same_uuid_account_prefers_theirs))
                    && !theirs.lost_account =>
            {
                Some(t)
            }
            (m, t) => m.or(t),
        };
    }
    if theirs.seen_ms > mine.seen_ms {
        out.seen_at = theirs.seen_at;
        out.seen_ms = theirs.seen_ms;
    } else if theirs.seen_ms == mine.seen_ms {
        out.seen_at = mine.seen_at.or(theirs.seen_at);
    }
    if out.doc_date.is_empty() {
        out.doc_date = theirs.doc_date.clone();
    }
    out
}

/// Account IDs are local. When promotion made two untouched rows share
/// one UUID, compare portable keys instead of keeping the receiver's account.
fn dab_account_tiebreak(conn: &Connection, mine: &Row, theirs: &Row) -> CoreResult<bool> {
    Ok(match (mine.account, theirs.account) {
        (Some(a), Some(b))
            if a != b
                && mine.uuid == theirs.uuid
                && mine.updated_ms == theirs.updated_ms
                && mine.source.starts_with("dab:")
                && theirs.source.starts_with("dab:")
                && !theirs.lost_account =>
        {
            crate::sync_merge::account_key(conn, b)? < crate::sync_merge::account_key(conn, a)?
        }
        _ => false,
    })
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
        let prefer_theirs = dab_account_tiebreak(conn, mine, theirs)?;
        let mut new = combine(mine, theirs, prefer_theirs);
        // A pre-existing row already knows the bank ID; do not violate the
        // unique source index or overwrite that row's association.
        if new.source != mine.source && super::source_known(conn, &new.source)? {
            new.source = mine.source.clone();
            // No promotion took place; preserve its original identity and time.
            new.uuid = mine.uuid.clone();
            new.created_at = mine.created_at;
        }
        let source_changed = new.source != mine.source;
        let visible = (
            new.booking,
            new.account,
            new.seen_at.is_some(),
            &new.doc_date,
        ) != (
            mine.booking,
            mine.account,
            mine.seen_at.is_some(),
            &mine.doc_date,
        );
        if visible
            || source_changed
            || new.uuid != mine.uuid
            || new.created_at != mine.created_at
            || (new.updated_ms, new.seen_ms) != (mine.updated_ms, mine.seen_ms)
        {
            // writing a row rewrites its file: only where something differs
            conn.execute(
                "UPDATE booking_documents SET uuid = ?2, booking_id = ?3, account_id = ?4,
                        doc_date = ?5, seen_at = ?6, updated_ms = ?7, seen_ms = ?8, source_url = ?9, created_at = ?10
                  WHERE id = ?1",
                params![
                    mine.id,
                    new.uuid,
                    new.booking,
                    new.account,
                    new.doc_date,
                    new.seen_at,
                    new.updated_ms,
                    new.seen_ms,
                    new.source,
                    new.created_at
                ],
            )?;
        }
        if new.unlinked != mine.unlinked {
            set_unlinked(conn, mine.id, new.unlinked)?;
        }
        changed += u32::from(visible || source_changed);
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dab_row(uuid: &str, source: &str, created_at: i64) -> Row {
        Row {
            id: 1,
            uuid: uuid.into(),
            hash: "hash".into(),
            source: source.into(),
            created_at,
            booking: None,
            account: None,
            doc_date: String::new(),
            seen_at: None,
            updated_ms: 0,
            seen_ms: 0,
            unlinked: false,
            lost_booking: false,
            lost_account: false,
        }
    }

    #[test]
    fn dab_independent_manual_pairing_preserves_both_bank_identities() {
        let manual = dab_row("a", "dab:v2:login:file:hash", 1);
        let p42 = dab_row("b", "dab:v2:login:post:123456:42", 1);
        let p43 = dab_row("c", "dab:v2:login:post:123456:43", 1);
        for reverse in [false, true] {
            let merge = |post: &Row| {
                let (mine, theirs) = if reverse {
                    (post, &manual)
                } else {
                    (&manual, post)
                };
                assert_eq!(
                    pair(std::slice::from_ref(mine), std::slice::from_ref(theirs)),
                    vec![Some(0)]
                );
                combine(mine, theirs, false)
            };
            let a = merge(&p42);
            let b = merge(&p43);
            assert_eq!(a.source, p42.source);
            assert_eq!(b.source, p43.source);
            assert_eq!(a.uuid, p42.uuid);
            assert_eq!(b.uuid, p43.uuid);
            assert_eq!(
                pair(std::slice::from_ref(&a), std::slice::from_ref(&b)),
                vec![None]
            );
            assert_eq!(
                pair(std::slice::from_ref(&b), std::slice::from_ref(&a)),
                vec![None]
            );
        }
    }

    #[test]
    fn dab_promoted_bank_capture_survives_earlier_tombstone_in_either_order() {
        let bytes = b"%PDF-1.4\nTest\n%%EOF";
        let hash = crate::documents::sync::content_sha256(bytes);
        let manual_source = format!("dab:v2:login:file:{hash}");
        let bank_source = "dab:v2:login:post:123456:42";
        for deleted_source in [&manual_source[..], bank_source] {
            for bank_receiver in [false, true] {
                for delete_first in [false, true] {
                    let dir = crate::test_support::TempDir::new("dab-promotion-time");
                    let make = |name: &str, source: &str, created: i64| {
                        let v = crate::vault::Vault::open(
                            dir.join(name).to_string_lossy().into(),
                            vec![7; 32],
                        )
                        .unwrap();
                        let db = v.db().unwrap();
                        let id = crate::documents::insert_doc(
                            &db,
                            None,
                            None,
                            "Test",
                            "other",
                            "application/pdf",
                            "test.pdf",
                            bytes,
                            source,
                            "2026-02-03",
                        )
                        .unwrap()
                        .unwrap();
                        db.execute(
                            "UPDATE booking_documents SET created_at=?1 WHERE id=?2",
                            params![created, id],
                        )
                        .unwrap();
                        drop(db);
                        v
                    };
                    let manual = make("manual.db", &manual_source, 1);
                    let bank = make("bank.db", bank_source, 3);
                    let deleted = make("deleted.db", deleted_source, 1);
                    let bank_uuid: String = bank
                        .db()
                        .unwrap()
                        .query_row("SELECT uuid FROM booking_documents", [], |r| r.get(0))
                        .unwrap();
                    let id = deleted
                        .db()
                        .unwrap()
                        .query_row("SELECT id FROM booking_documents", [], |r| r.get(0))
                        .unwrap();
                    deleted.delete_document(id).unwrap();
                    deleted
                        .db()
                        .unwrap()
                        .execute("UPDATE document_tombstones SET deleted_ms=2000", [])
                        .unwrap();
                    let (receiver, peer) = if bank_receiver {
                        (&bank, &manual)
                    } else {
                        (&manual, &bank)
                    };
                    let merge = |source: &crate::vault::Vault| {
                        source.checkpoint().unwrap();
                        receiver
                            .merge_other_vault(source.file_path(), vec![7; 32])
                            .unwrap();
                    };
                    if delete_first {
                        merge(&deleted);
                        merge(peer);
                    } else {
                        merge(peer);
                        merge(&deleted);
                    }
                    let rows = load(&receiver.db().unwrap(), "main").unwrap();
                    assert_eq!(
                        rows.len(),
                        1,
                        "{deleted_source} {bank_receiver} {delete_first}"
                    );
                    assert_eq!(rows[0].uuid, bank_uuid);
                    assert_eq!(rows[0].source, bank_source);
                    assert_eq!(rows[0].created_at, 3);
                }
            }
        }
    }

    #[test]
    fn dab_equal_bank_uuid_reconciles_accounts_after_promotion() {
        let mut manual = dab_row("a", "dab:v2:login:file:hash", 1);
        let mut bank = dab_row("b", "dab:v2:login:post:123456:42", 1);
        manual.account = Some(2);
        bank.account = Some(1);
        let promoted = combine(&manual, &bank, false);
        assert_eq!(promoted.uuid, bank.uuid);
        assert_eq!(promoted.account, Some(2));
        // The portable identity, not a local numeric ordering, decides.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE accounts(id INTEGER PRIMARY KEY, connection_id INTEGER, external_ref TEXT); INSERT INTO accounts VALUES (1,NULL,'a'),(2,NULL,'z');").unwrap();
        let a = combine(
            &promoted,
            &bank,
            dab_account_tiebreak(&conn, &promoted, &bank).unwrap(),
        );
        let b = combine(
            &bank,
            &promoted,
            dab_account_tiebreak(&conn, &bank, &promoted).unwrap(),
        );
        assert_eq!(a.account, Some(1));
        assert_eq!(a.account, b.account);
    }

    #[test]
    fn dab_recapture_rejects_known_equal_second_tombstone() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE document_tombstones(uuid TEXT PRIMARY KEY, content_sha256 TEXT NOT NULL, source_url TEXT NOT NULL, deleted_ms INTEGER NOT NULL); INSERT INTO document_tombstones VALUES ('gone','hash','dab:v2:login:post:123456:42',1001);").unwrap();
        let source = "dab:v2:login:post:123456:42";
        assert!(dab_recapture_conflict(&conn, source, "hash", 1).unwrap());
        assert!(dab_recapture_conflict(&conn, "dab:v2:login:file:hash", "hash", 1).unwrap());
        assert!(!dab_recapture_conflict(&conn, "dab:v2:login:post:123456:43", "hash", 1).unwrap());
        assert!(!dab_recapture_conflict(&conn, source, "hash", 2).unwrap());
    }

    #[test]
    fn dab_tombstone_variants_keep_separate_times_in_both_directions() {
        for reverse in [false, true] {
            let conn = Connection::open_in_memory().unwrap();
            conn.execute_batch("ATTACH ':memory:' AS other;
                CREATE TABLE main.document_tombstones(uuid TEXT PRIMARY KEY, content_sha256 TEXT NOT NULL, source_url TEXT NOT NULL, deleted_ms INTEGER NOT NULL);
                CREATE TABLE other.document_tombstones(uuid TEXT PRIMARY KEY, content_sha256 TEXT NOT NULL, source_url TEXT NOT NULL, deleted_ms INTEGER NOT NULL);").unwrap();
            for (schema, source, at) in [
                (
                    if reverse { "other" } else { "main" },
                    "dab:v2:login:file:hash",
                    1000,
                ),
                (
                    if reverse { "main" } else { "other" },
                    "dab:v2:login:post:123456:42",
                    3000,
                ),
            ] {
                conn.execute(
                    &format!(
                        "INSERT INTO {schema}.document_tombstones VALUES ('shared','hash',?1,?2)"
                    ),
                    params![source, at],
                )
                .unwrap();
            }
            for _ in 0..2 {
                let stones = Tombstones::merge(&conn).unwrap();
                assert!(stones.covers(&dab_row("shared", "dab:v2:login:post:123456:42", 50)));
                assert!(stones.covers(&dab_row("old-42", "dab:v2:login:post:123456:42", 3)));
                assert!(stones.covers(&dab_row("old-43", "dab:v2:login:post:123456:43", 1)));
                assert!(!stones.covers(&dab_row("new-43", "dab:v2:login:post:123456:43", 2)));
                assert!(!stones.covers(&dab_row("new-42", "dab:v2:login:post:123456:42", 4)));
                let count: i64 = conn
                    .query_row("SELECT count(*) FROM main.document_tombstones", [], |r| {
                        r.get(0)
                    })
                    .unwrap();
                assert_eq!(count, 3);
            }
        }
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
