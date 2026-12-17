//! Merges the stored documents of another device into this vault (#2124). So far only
//! deletions: a deletion takes the row with its `uuid` and any copy of the same
//! `source_url` stored before it; a later fetch of that bank document is a new one.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use crate::error::CoreResult;

struct Row {
    id: i64,
    uuid: String,
    source: String,
    created_at: i64,
}

/// The rows of `main` without their files; `booking_documents_sync` answers it.
fn load_sql(schema: &str) -> String {
    format!(
        "SELECT d.id, d.uuid, d.source_url, d.created_at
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

/// Merges `other.document_tombstones` into `main` and deletes what they cover here.
pub(crate) fn merge_attached(conn: &Connection) -> CoreResult<()> {
    let stones = Tombstones::merge(conn)?;
    let dead: Vec<i64> = load(conn, "main")?
        .iter()
        .filter(|r| stones.covers(r))
        .map(|r| r.id)
        .collect();
    super::remove_stored(conn, &dead)
}
