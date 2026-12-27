//! What a split looked like when it was read (#4049). An edit replaces all parts at once, so it
//! passes the state it is based on and is refused when the stored split differs by now.

use std::collections::HashMap;

use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::parts;
use crate::error::CoreResult;

/// The states of the split bookings among `ids`; a booking without parts has no entry.
///
/// Covers the parts with their categories, tags, loan and refund links. Notes are only in it
/// through `splits_ms`: the local API hands the state out even while notes are not shared, and a
/// hash of a short note can be guessed.
pub(crate) fn load(conn: &Connection, ids: &[i64]) -> CoreResult<HashMap<i64, String>> {
    let parts = parts::load(conn, "main", parts::Of::Ids(ids))?;
    let split: Vec<i64> = parts.keys().copied().collect();
    let mut tags = crate::tags::part_tags_for_bookings(conn, &split)?;
    let mut stamp = conn.prepare_cached("SELECT splits_ms FROM transactions WHERE id = ?1")?;
    let mut links = conn.prepare_cached(
        "SELECT part_uuid, 'loan', loan_account_id, source FROM loan_links
          WHERE transaction_id = ?1 AND part_uuid != ''
         UNION ALL
         SELECT refund_part, 'refund', original_id, original_part FROM refund_links
          WHERE refund_id = ?1 AND refund_part != '' AND deleted_ms IS NULL
         UNION ALL
         SELECT original_part, 'original', refund_id, refund_part FROM refund_links
          WHERE original_id = ?1 AND original_part != '' AND deleted_ms IS NULL
         ORDER BY 1, 2, 3, 4",
    )?;
    let mut out = HashMap::with_capacity(split.len());
    for (id, parts) in parts {
        let splits_ms: i64 = stamp.query_row([id], |r| r.get(0))?;
        let parts: Vec<Value> = parts
            .into_iter()
            .map(|p| {
                let mut tag_ids: Vec<i64> = tags
                    .remove(&(id, p.uuid.clone()))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|t| t.id)
                    .collect();
                // the order of the tag list is not part of the split
                tag_ids.sort_unstable();
                json!([p.uuid, p.category_id, p.amount_cents, tag_ids])
            })
            .collect();
        let links = links
            .query_map([id], |r| {
                Ok(json!([
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?
                ]))
            })?
            .collect::<Result<Vec<Value>, _>>()?;
        let content = json!([splits_ms, parts, links]).to_string();
        out.insert(id, hex::encode(&Sha256::digest(content.as_bytes())[..16]));
    }
    Ok(out)
}

/// The state of one booking's split, empty when it has no parts.
pub(crate) fn of(conn: &Connection, id: i64) -> CoreResult<String> {
    Ok(load(conn, &[id])?.remove(&id).unwrap_or_default())
}
