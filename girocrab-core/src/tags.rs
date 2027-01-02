//! Tags on bookings (GitHub #228): free labels across all categories and
//! accounts ("Urlaub 2026", "Sohn", "Steuer").
//!
//! A booking keeps exactly one category (or one per split), so the category
//! sums still add up to 100 %; tags are a second dimension beside it, any
//! number per booking. A split booking carries its tags on its parts, like its
//! categories (#2773): `transaction_tags.part_uuid` names the part, `''` the
//! whole booking of one that is not split. A booking shows the tags of all its
//! parts; filters and sums count only the parts that carry a tag. Changing the
//! tags of a split booking as a whole is refused: they belong to its parts
//! ([`Vault::set_part_tags`]); a change for a selection leaves split bookings
//! out and reports them ([`TagChange`]).
//!
//! Sync: a tag is identified by its `uuid`, derived from its first name (two
//! devices that create "Urlaub" independently create the same tag); a rename
//! keeps the uuid. The newest edit (`updated_ms`) wins for name, colour and
//! order, a deletion stays. The tag set of a booking is one synced field
//! (`transactions.tags_ms`, like `splits_ms`): the newest edit wins as a whole. On a
//! split booking that holds per part (`transaction_splits.tags_ms`, NULL = the
//! booking's stamp), so edits of different parts on two devices both stay
//! ([`merge::merge_part_tags`]). The tags of a part that is removed, and those of the whole
//! booking while it is split, stay in `hidden_part_tags` with their stamp (#3974): a split
//! from another device can show the entry again, whatever the order of the merges.
//! A deleted tag drops off every booking without a stamp (like a deleted
//! category); a tag merged into another (`merged_into`) moves its bookings to
//! the survivor, on every device.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::dates::now_ms;
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::schema::has_column;
use crate::vault::Vault;

pub(crate) mod merge;
mod totals;
pub use totals::{TagAccountCount, TagTotal};
#[cfg(test)]
mod part_tests;
#[cfg(test)]
mod tests;

const TAGS: &str = "
CREATE TABLE IF NOT EXISTS tags (
    id          INTEGER PRIMARY KEY,
    uuid        TEXT    NOT NULL UNIQUE,            -- sync key
    name        TEXT    NOT NULL,
    color_hex   TEXT    NOT NULL DEFAULT '',        -- '' = default colour
    sort_order  INTEGER NOT NULL DEFAULT 0,
    updated_ms  INTEGER NOT NULL DEFAULT 0,         -- newest edit wins in a vault merge
    deleted_ms  INTEGER,                            -- tombstone, kept for sync
    merged_into TEXT                                -- tombstone of a merged tag -> survivor uuid
);
CREATE TABLE IF NOT EXISTS transaction_tags (
    transaction_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    tag_id         INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (transaction_id, tag_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS transaction_tags_tag ON transaction_tags(tag_id, transaction_id);
";

/// Step 83 (#3974): the tags of the entries a booking does not show at the moment. They live
/// as long as the booking: a device that was away for long may still show the entry.
pub(crate) const HIDDEN_PART_TAGS: &str = "
CREATE TABLE IF NOT EXISTS hidden_part_tags (
    transaction_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    part_uuid      TEXT    NOT NULL,                -- '' = the whole booking, while it is split
    tags_ms        INTEGER NOT NULL,                -- edit stamp of these tags
    tag_uuids      TEXT    NOT NULL,                -- JSON array, sorted; [] = no tags
    PRIMARY KEY (transaction_id, part_uuid)
) WITHOUT ROWID;
";

/// Longest tag name (characters).
const MAX_NAME: usize = 64;

/// Step 23 (#228): tables `tags`, `transaction_tags` and the edit stamp
/// `transactions.tags_ms`. Idempotent like the steps before it.
pub(crate) fn tags_tables(conn: &Connection) -> CoreResult<()> {
    conn.execute_batch(TAGS)?;
    if !has_column(conn, "main", "transactions", "tags_ms")? {
        conn.execute_batch(
            "ALTER TABLE transactions ADD COLUMN tags_ms INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Step 68 (#2773): tags per split part. `transaction_tags.part_uuid` (`''` = the
/// whole booking), primary key `(transaction_id, part_uuid, tag_id)`. The tags of
/// a split booking move to every one of its parts, so no sum changes. Idempotent.
pub(crate) fn part_tags(conn: &Connection) -> CoreResult<()> {
    if has_column(conn, "main", "transaction_tags", "part_uuid")? {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TABLE transaction_tags_v68 (
             transaction_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
             part_uuid      TEXT    NOT NULL DEFAULT '',
             tag_id         INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
             PRIMARY KEY (transaction_id, part_uuid, tag_id)
         ) WITHOUT ROWID;
         INSERT INTO transaction_tags_v68(transaction_id, part_uuid, tag_id)
             SELECT transaction_id, '', tag_id FROM transaction_tags;
         DROP TABLE transaction_tags;
         ALTER TABLE transaction_tags_v68 RENAME TO transaction_tags;
         CREATE INDEX transaction_tags_tag ON transaction_tags(tag_id, transaction_id);",
    )?;
    normalize_part_tags(conn, None)?;
    Ok(())
}

/// Step 82 (#2773): the edit stamp of one part's tags. Idempotent.
pub(crate) fn part_stamps(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "transaction_splits", "tags_ms")? {
        conn.execute_batch("ALTER TABLE transaction_splits ADD COLUMN tags_ms INTEGER;")?;
    }
    Ok(())
}

/// Fits the tag links of booking `booking` (`None`: every booking) to its parts: a booking
/// without parts takes the tags of its former parts, and on a split booking the tags of the
/// whole booking or of a part it no longer has go to every part. A merge can take the tags
/// of one device and the parts of another (#2773): the tags stay. A split edit drops the
/// tags of the parts it removes itself. Derived from the stored parts and tags, so it stamps
/// nothing: after a merge both devices reach the same links. Returns whether a link changed.
pub(crate) fn normalize_part_tags(conn: &Connection, booking: Option<i64>) -> CoreResult<bool> {
    // ids are integers: inlining them cannot inject anything
    let of = |alias: &str| match booking {
        Some(id) => format!("{alias}.transaction_id = {id}"),
        None => "1".to_string(),
    };
    let (x, own) = (of("x"), of("transaction_tags"));
    let changed = conn.execute(
        &format!(
            "INSERT OR IGNORE INTO transaction_tags(transaction_id, part_uuid, tag_id)
             SELECT x.transaction_id, '', x.tag_id FROM transaction_tags x
              WHERE {x} AND x.part_uuid != ''
                AND NOT EXISTS (SELECT 1 FROM transaction_splits sp WHERE sp.transaction_id = x.transaction_id)"
        ),
        [],
    )? + conn.execute(
        &format!(
            "INSERT OR IGNORE INTO transaction_tags(transaction_id, part_uuid, tag_id)
             SELECT x.transaction_id, sp.uuid, x.tag_id
               FROM transaction_tags x JOIN transaction_splits sp ON sp.transaction_id = x.transaction_id
              WHERE {x} AND NOT EXISTS (SELECT 1 FROM transaction_splits own
                                         WHERE own.transaction_id = x.transaction_id AND own.uuid = x.part_uuid)"
        ),
        [],
    )? + conn.execute(
        &format!(
            "DELETE FROM transaction_tags WHERE {own}
                AND (part_uuid != '' OR EXISTS (SELECT 1 FROM transaction_splits sp
                                                 WHERE sp.transaction_id = transaction_tags.transaction_id))
                AND NOT EXISTS (SELECT 1 FROM transaction_splits sp
                                 WHERE sp.transaction_id = transaction_tags.transaction_id
                                   AND sp.uuid = transaction_tags.part_uuid)"
        ),
        [],
    )?;
    Ok(changed > 0)
}

/// The tags every entry of booking `id` carries (a split booking: the tags all its parts
/// share), for the parts a split edit adds.
pub(crate) fn common_tags(conn: &Connection, id: i64) -> CoreResult<Vec<i64>> {
    let mut st = conn.prepare_cached(
        "SELECT x.tag_id FROM transaction_tags x JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL
          WHERE x.transaction_id = ?1
          GROUP BY x.tag_id
         HAVING count(*) = MAX(1, (SELECT count(*) FROM transaction_splits sp WHERE sp.transaction_id = ?1))",
    )?;
    let ids = st
        .query_map([id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

/// Gives the entry `part_uuid` of booking `id` the tags `tag_ids`; returns how many it lacked.
pub(crate) fn tag_part(
    conn: &Connection,
    id: i64,
    part_uuid: &str,
    tag_ids: &[i64],
) -> CoreResult<usize> {
    let mut ins = conn.prepare_cached(
        "INSERT OR IGNORE INTO transaction_tags(transaction_id, part_uuid, tag_id) VALUES (?1, ?2, ?3)",
    )?;
    let mut added = 0;
    for tag in tag_ids {
        added += ins.execute(params![id, part_uuid, tag])?;
    }
    Ok(added)
}

/// The tags of part `old` of booking `id` follow it to its new identity `new` (an import
/// that derives stable part uuids).
pub(crate) fn rename_part(conn: &Connection, id: i64, old: &str, new: &str) -> CoreResult<()> {
    if old == new {
        return Ok(());
    }
    conn.execute(
        "UPDATE OR IGNORE transaction_tags SET part_uuid = ?3 WHERE transaction_id = ?1 AND part_uuid = ?2",
        params![id, old, new],
    )?;
    conn.execute(
        "DELETE FROM transaction_tags WHERE transaction_id = ?1 AND part_uuid = ?2",
        params![id, old],
    )?;
    Ok(())
}

/// Keeps the tags and stamps of `entries` of booking `id` (parts, or `""` for the whole booking)
/// in `hidden_part_tags`, for an edit that is about to remove them (#3974).
pub(crate) fn hide_entries(conn: &Connection, id: i64, entries: &[String]) -> CoreResult<()> {
    let mut keep = conn.prepare_cached(
        "INSERT INTO hidden_part_tags(transaction_id, part_uuid, tags_ms, tag_uuids)
         SELECT t.id, ?2,
                COALESCE((SELECT sp.tags_ms FROM transaction_splits sp
                           WHERE sp.transaction_id = t.id AND sp.uuid = ?2), t.tags_ms),
                (SELECT json_group_array(uuid) FROM
                    (SELECT g.uuid FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
                      WHERE x.transaction_id = t.id AND x.part_uuid = ?2 AND g.deleted_ms IS NULL
                      ORDER BY g.uuid))
           FROM transactions t WHERE t.id = ?1
             AND NOT (?2 = '' AND t.tags_ms = 0 AND EXISTS (
                    SELECT 1 FROM hidden_part_tags WHERE transaction_id = ?1))
         ON CONFLICT(transaction_id, part_uuid) DO UPDATE
            SET tags_ms = excluded.tags_ms, tag_uuids = excluded.tag_uuids
          WHERE excluded.tags_ms >= hidden_part_tags.tags_ms",
    )?;
    for entry in entries {
        keep.execute(params![id, entry])?;
    }
    Ok(())
}

/// Stamps the tag sets of the parts `parts` of booking `id` as edited now, later than the hidden
/// tags of the part and of the whole booking (#3974); its other parts keep the stamp they had.
pub(crate) fn stamp_parts(conn: &Connection, id: i64, parts: &[String]) -> CoreResult<()> {
    conn.execute(
        "UPDATE transaction_splits
            SET tags_ms = (SELECT tags_ms FROM transactions WHERE id = ?1)
          WHERE transaction_id = ?1 AND tags_ms IS NULL",
        [id],
    )?;
    for part in parts {
        conn.execute(
            "UPDATE transaction_splits SET tags_ms = next_version_stamp(MAX(tags_ms,
                    COALESCE((SELECT MAX(h.tags_ms) FROM hidden_part_tags h
                               WHERE h.transaction_id = ?1 AND h.part_uuid IN (?2, '')), 0)))
              WHERE transaction_id = ?1 AND uuid = ?2",
            params![id, part],
        )?;
    }
    conn.execute(
        "UPDATE transactions SET tags_ms = next_version_stamp(MAX(tags_ms,
                COALESCE((SELECT MAX(sp.tags_ms) FROM transaction_splits sp
                           WHERE sp.transaction_id = ?1), 0)))
          WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

/// After an edit of the tags of every part: the parts of booking `id` have its stamp again.
pub(crate) fn parts_follow_booking(conn: &Connection, id: i64) -> CoreResult<()> {
    conn.prepare_cached(
        "UPDATE transaction_splits SET tags_ms = NULL WHERE transaction_id = ?1 AND tags_ms IS NOT NULL",
    )?
    .execute([id])?;
    Ok(())
}

/// Stamps the tag set of booking `id`, all its parts included, as edited now.
pub(crate) fn stamp_tags(conn: &Connection, id: i64) -> CoreResult<()> {
    stamp_bookings(conn, &[id])
}

/// The bookings among `ids` that are split: their tags belong to their parts.
fn split_bookings(conn: &Connection, ids: &[i64]) -> CoreResult<HashSet<i64>> {
    let mut out = HashSet::new();
    for chunk in ids.chunks(500) {
        let ph = vec!["?"; chunk.len()].join(",");
        let found: Vec<i64> = conn
            .prepare(&format!(
                "SELECT DISTINCT transaction_id FROM transaction_splits WHERE transaction_id IN ({ph})"
            ))?
            .query_map(params_from_iter(chunk), |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        out.extend(found);
    }
    Ok(out)
}

/// The live bookings among `ids`: those that are not split, and the split ones, whose tags
/// belong to their parts.
fn split_apart(conn: &Connection, ids: &[i64]) -> CoreResult<(Vec<i64>, Vec<i64>)> {
    let live = live_bookings(conn, ids)?;
    let split = split_bookings(conn, &live)?;
    Ok(live.into_iter().partition(|id| !split.contains(id)))
}

/// Adds tag `tag_id` to the bookings `ids`; returns those that did not carry it yet.
fn add_links(conn: &Connection, ids: &[i64], tag_id: i64) -> CoreResult<Vec<i64>> {
    let mut changed = Vec::new();
    for &id in ids {
        let n = conn.execute(
            "INSERT OR IGNORE INTO transaction_tags(transaction_id, tag_id) VALUES (?1, ?2)",
            params![id, tag_id],
        )?;
        if n > 0 {
            changed.push(id);
        }
    }
    stamp_bookings(conn, &changed)?;
    Ok(changed)
}

fn split_refused() -> CoreError {
    CoreError::invalid(tr(
        "Die Buchung ist aufgeteilt; ihre Teile haben eigene Tags. Ändern Sie die Tags an den Teilen.",
    ))
}

/// What a tag change for a selection of bookings did (#2773).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TagChange {
    /// The tag; `None` when `add_tag_named_to_bookings` found no booking for a new tag and
    /// did not create it.
    pub tag_id: Option<i64>,
    /// The bookings whose tags changed: undo reverts exactly these.
    pub changed: Vec<i64>,
    /// The split bookings left out: their tags belong to their parts (`set_part_tags`).
    pub skipped_split: Vec<i64>,
}

/// A tag with the number of live bookings that carry it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Tag {
    pub id: i64,
    pub name: String,
    /// `#RRGGBB`, "" = default colour.
    pub color_hex: String,
    pub sort_order: i32,
    /// Live bookings with this tag (all accounts, all dates).
    pub booking_count: u32,
}

/// A tag as a booking shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookingTag {
    pub id: i64,
    pub name: String,
    pub color_hex: String,
}

/// Trimmed name, inner runs of whitespace collapsed; checked for length.
pub(crate) fn clean_name(name: &str) -> CoreResult<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(CoreError::invalid(tr("Der Name des Tags fehlt.")));
    }
    if name.chars().count() > MAX_NAME {
        return Err(CoreError::invalid(tr(
            "Der Name des Tags ist länger als 64 Zeichen.",
        )));
    }
    Ok(name)
}

fn clean_color(color: &str) -> CoreResult<String> {
    let c = color.trim();
    let ok = c.is_empty()
        || (c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|h| h.is_ascii_hexdigit()));
    if !ok {
        return Err(CoreError::invalid(tr("Die Farbe ist ungültig (#RRGGBB).")));
    }
    Ok(c.to_uppercase())
}

/// Case-insensitive key of a tag name.
pub(crate) fn fold(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn not_found(id: i64) -> CoreError {
    CoreError::NotFound {
        what: format!("tag {id}"),
    }
}

/// The live tag with this name (case-insensitive), if any.
fn live_by_name(conn: &Connection, name: &str) -> CoreResult<Option<i64>> {
    let key = fold(name);
    let rows: Vec<(i64, String)> = conn
        .prepare("SELECT id, name FROM tags WHERE deleted_ms IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows.into_iter().find(|(_, n)| fold(n) == key).map(|r| r.0))
}

/// The live tag named `name`, created if there is none; a new one gets `color` (cleaned).
fn known_or_new(conn: &Connection, name: &str, color: &str) -> CoreResult<i64> {
    let existed = live_by_name(conn, &clean_name(name)?)?;
    let id = Vault::ensure_tag(conn, name)?;
    if existed.is_none() && !color.is_empty() {
        conn.execute(
            "UPDATE tags SET color_hex = ?2 WHERE id = ?1",
            params![id, color],
        )?;
    }
    Ok(id)
}

fn ensure_live(conn: &Connection, id: i64) -> CoreResult<()> {
    let live: Option<i64> = conn
        .query_row(
            "SELECT id FROM tags WHERE id = ?1 AND deleted_ms IS NULL",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    live.map(|_| ()).ok_or_else(|| not_found(id))
}

/// Marks a tag as deleted; the caller drops its links (`normalize_links`).
fn delete_tag_in(conn: &Connection, id: i64) -> CoreResult<()> {
    conn.execute(
        "UPDATE tags SET deleted_ms = ?2, updated_ms = next_version_stamp(updated_ms) WHERE id = ?1",
        params![id, now_ms()],
    )?;
    Ok(())
}

fn tag_row(conn: &Connection, id: i64) -> CoreResult<Tag> {
    conn.query_row(
        "SELECT g.id, g.name, g.color_hex, g.sort_order,
                (SELECT count(DISTINCT x.transaction_id) FROM transaction_tags x
                   JOIN transactions t ON t.id = x.transaction_id
                  WHERE x.tag_id = g.id AND t.deleted_ms IS NULL)
           FROM tags g WHERE g.id = ?1 AND g.deleted_ms IS NULL",
        [id],
        |r| {
            Ok(Tag {
                id: r.get(0)?,
                name: r.get(1)?,
                color_hex: r.get(2)?,
                sort_order: r.get(3)?,
                booking_count: r.get::<_, i64>(4)? as u32,
            })
        },
    )
    .optional()?
    .ok_or_else(|| not_found(id))
}

/// The entries booking `id` shows, and those it only remembers, with their stamps and tags.
fn known_entries(conn: &Connection, id: i64) -> CoreResult<[merge::EntryTags; 2]> {
    let mut known = [merge::EntryTags::new(), merge::EntryTags::new()];
    let mut stmt = conn.prepare_cached(
        "SELECT 0, e.part, e.ms, (SELECT json_group_array(g.uuid)
                   FROM transaction_tags x JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL
                  WHERE x.transaction_id = ?1 AND x.part_uuid = e.part)
           FROM (SELECT COALESCE(sp.uuid, '') AS part, COALESCE(sp.tags_ms, t.tags_ms) AS ms
                   FROM transactions t LEFT JOIN transaction_splits sp ON sp.transaction_id = t.id
                  WHERE t.id = ?1) e
         UNION ALL
         SELECT 1, part_uuid, tags_ms, tag_uuids FROM hidden_part_tags WHERE transaction_id = ?1",
    )?;
    let mut rows = stmt.query([id])?;
    let mut ids = None; // few bookings remember tags
    while let Some(r) = rows.next()? {
        let (remembered, tags): (bool, String) = (r.get(0)?, r.get(3)?);
        let tags = if remembered {
            if ids.is_none() {
                ids = Some(merge::TagIds::load(conn)?);
            }
            ids.as_ref().and_then(|ids| ids.resolve(&tags))
        } else {
            Some(serde_json::from_str(&tags)?)
        };
        if let Some(tags) = tags {
            known[usize::from(remembered)].insert(r.get(1)?, (r.get(2)?, tags));
        }
    }
    Ok(known)
}

/// Joins the tags of the duplicate `from` into booking `to`, before `from` goes (#2559). With
/// `takes_parts` its parts are about to move to `to`, which has none: each keeps its own tags and
/// gets those of `to` (#3974). Otherwise every entry of `to` gets all tags of `from` (#2773).
///
/// An entry that differs from what either booking knew about it, or about the whole booking, is
/// stamped later than that, remembered tags included: an old copy would win the next merge. The
/// other entries keep their stamp, and with it edits of them on other devices. The stamp follows
/// the stored ones, not the clock: devices that join the same state get the same one, and an edit
/// made since stays newer.
pub(crate) fn join_duplicate(
    conn: &Connection,
    from: i64,
    to: i64,
    takes_parts: bool,
) -> CoreResult<()> {
    let booking_ms: i64 = conn.query_row(
        "SELECT MAX(tags_ms) FROM transactions WHERE id IN (?1, ?2)",
        [from, to],
        |r| r.get(0),
    )?;
    let sides = [known_entries(conn, to)?, known_entries(conn, from)?];
    let mut joined = merge::EntryTags::new();
    for entry in sides[usize::from(takes_parts)][0].keys() {
        // what each side says about the entry: its own state, or that of all it shows
        let said = sides.each_ref().map(|[shown, _]| match shown.get(entry) {
            Some(state) => vec![state],
            None => shown.values().collect(),
        });
        let ms = said.iter().flatten().map(|s| s.0).max().unwrap_or(0);
        let tags: BTreeSet<String> = said.iter().flatten().flat_map(|s| s.1.clone()).collect();
        let remembered = (sides.iter()).flat_map(|[_, h]| [h.get(entry), h.get("")]);
        let known = said.iter().flatten().copied().chain(remembered.flatten());
        let loses = known.clone().any(|s| s.0 >= ms && s.1 != tags);
        let later = known.map(|s| s.0).fold(ms, i64::max).saturating_add(1);
        joined.insert(entry.clone(), (if loses { later } else { ms }, tags));
    }
    if takes_parts {
        // as if split here (#3974)
        hide_entries(conn, to, &[String::new()])?;
    } else {
        // The duplicate's parts disappear. Remember their last edits, including removals,
        // before merge_duplicate_account transfers the hidden entries (#4335).
        let [shown, hidden] = &sides[1];
        let discarded: Vec<_> = shown
            .iter()
            .filter(|(part, state)| !part.is_empty() && hidden.get(*part) < Some(*state))
            .map(|(part, _)| part.clone())
            .collect();
        if !discarded.is_empty() {
            hide_entries(conn, from, &discarded)?;
        }
    }
    conn.execute(
        "DELETE FROM transaction_tags WHERE transaction_id = ?1",
        [to],
    )?;
    // a booking without parts has only the one stamp, which must be that of its tags
    let tags_ms = match joined.get("") {
        Some(whole) => whole.0,
        None => joined.values().map(|s| s.0).fold(booking_ms, i64::max),
    };
    conn.execute(
        "UPDATE transactions SET tags_ms = ?2 WHERE id = ?1",
        [to, tags_ms],
    )?;
    for (entry, (ms, tags)) in joined {
        conn.execute(
            "UPDATE transaction_splits SET tags_ms = NULLIF(?2, ?3) WHERE uuid = ?1",
            params![entry, ms, tags_ms],
        )?;
        for tag in tags {
            conn.execute(
                "INSERT INTO transaction_tags(transaction_id, part_uuid, tag_id)
                 SELECT ?1, ?2, id FROM tags WHERE uuid = ?3",
                params![to, entry, tag],
            )?;
        }
    }
    Ok(())
}

/// Gives booking `to` the live tags of `from` it lacks (a duplicate that goes, #2559),
/// whoever set them, and stamps `to` when its set changed, so sync carries it. Every
/// entry of `to` gets them: on a split booking each part, so no tag is lost (#2773).
pub(crate) fn hand_over_tags(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    if copy_tags(conn, from, to)? > 0 {
        stamp_bookings(conn, &[to])?;
    }
    Ok(())
}

/// Gives every entry of booking `to` (each part of a split booking, #2773) the live tags of
/// `from` it lacks, without a stamp; returns how many links it added.
pub(crate) fn copy_tags(conn: &Connection, from: i64, to: i64) -> CoreResult<usize> {
    Ok(conn.execute(
        "INSERT OR IGNORE INTO transaction_tags(transaction_id, part_uuid, tag_id)
         SELECT DISTINCT ?2, e.part_uuid, x.tag_id
           FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
                JOIN (SELECT uuid AS part_uuid FROM transaction_splits WHERE transaction_id = ?2
                      UNION ALL SELECT '' WHERE NOT EXISTS
                          (SELECT 1 FROM transaction_splits WHERE transaction_id = ?2)) e
          WHERE x.transaction_id = ?1 AND g.deleted_ms IS NULL",
        params![from, to],
    )?)
}

/// Gives `booking` the live tags of the `hold` it replaces, beside its own (every part of a split
/// one), whoever set them: rules stamp like the user, so nobody can tell. So the tag of a rule that
/// matches only the hold stays on the booking too. Runs after the rules, which leave stamped tags
/// alone. A booking whose tags were all cleared stays without. One tag taken off the hold or the
/// booking alone can come back, from a rule or from the hold.
///
/// The tags keep the time of the hold's edit, so a later edit on another device wins, but a stamp
/// the booking has is passed. Known limit: the real time of a rule on a device that does not know
/// the tags yet wins too: they are lost, or one the user took off meanwhile is back.
pub(crate) fn hand_over_hold_tags(conn: &Connection, hold: i64, booking: i64) -> CoreResult<()> {
    let (own_ms, cleared): (i64, bool) = conn.query_row(
        "SELECT ms, ms > 0 AND NOT EXISTS (SELECT 1 FROM transaction_tags x
                      JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL WHERE x.transaction_id = ?1)
           FROM (SELECT MAX(tags_ms, COALESCE((SELECT MAX(h.tags_ms) FROM hidden_part_tags h
                           WHERE h.transaction_id = ?1 AND h.part_uuid NOT GLOB ?2), 0)) AS ms
                   FROM transactions WHERE id = ?1)",
        params![booking, merge::FOLDED_PATTERN],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if cleared {
        return Ok(());
    }
    let Some(hold_ms) = conn
        .query_row(
            "SELECT tags_ms FROM transactions WHERE id = ?1 AND EXISTS (
                  SELECT 1 FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
                   WHERE x.transaction_id = ?1 AND g.deleted_ms IS NULL)",
            [hold],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    else {
        return Ok(());
    };
    let parts: Vec<(String, bool)> = conn
        .prepare_cached(
            "SELECT sp.uuid, EXISTS (
                    SELECT 1 FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
                     WHERE x.transaction_id = ?1 AND g.deleted_ms IS NULL AND NOT EXISTS (
                           SELECT 1 FROM transaction_tags o WHERE o.transaction_id = ?2
                              AND o.part_uuid = sp.uuid AND o.tag_id = x.tag_id))
               FROM transaction_splits sp WHERE sp.transaction_id = ?2",
        )?
        .query_map([hold, booking], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let copied = copy_tags(conn, hold, booking)? > 0;
    // Even when every tag is already present, the hold's newer edit must survive sync.
    if parts.is_empty() {
        // An undone split can leave newer hidden part stamps but an unstamped visible set.
        // Only a changed set needs to advance past the hidden edits.
        conn.execute(
            "UPDATE transactions SET tags_ms = MAX(tags_ms, ?2, ?3) WHERE id = ?1
                AND (tags_ms < ?2 OR ?3 > 0)",
            [booking, hold_ms, if copied { own_ms + 1 } else { 0 }],
        )?;
        return Ok(());
    }
    // Per part, as in `join_duplicate`: an edit of one part must not make the others newer.
    conn.execute(
        "UPDATE transaction_splits
            SET tags_ms = (SELECT tags_ms FROM transactions WHERE id = ?1)
          WHERE transaction_id = ?1 AND tags_ms IS NULL",
        [booking],
    )?;
    for (part, added) in &parts {
        conn.execute(
            "UPDATE transaction_splits SET tags_ms = MAX(?2,
                    ?4 + MAX(tags_ms, COALESCE((SELECT MAX(h.tags_ms) FROM hidden_part_tags h
                               WHERE h.transaction_id = ?1 AND h.part_uuid IN (?3, '')), 0)))
              WHERE transaction_id = ?1 AND uuid = ?3
                AND (?4 OR ?2 > MAX(tags_ms, COALESCE((SELECT MAX(h.tags_ms) FROM hidden_part_tags h
                               WHERE h.transaction_id = ?1 AND h.part_uuid IN (?3, '')), 0)))",
            params![booking, hold_ms, part, added],
        )?;
    }
    conn.execute(
        "UPDATE transactions SET tags_ms = MAX(tags_ms, (SELECT MAX(sp.tags_ms)
                FROM transaction_splits sp WHERE sp.transaction_id = ?1)) WHERE id = ?1",
        [booking],
    )?;
    Ok(())
}

/// Stamps the tag sets of `ids` as edited now (#2773): later than the tags they replace,
/// those of hidden entries included (#3974).
fn stamp_bookings(conn: &Connection, ids: &[i64]) -> CoreResult<()> {
    for chunk in ids.chunks(500) {
        let ph = vec!["?"; chunk.len()].join(",");
        conn.execute(
            &format!(
                "UPDATE transactions SET tags_ms = next_version_stamp(MAX(tags_ms,
                        COALESCE((SELECT MAX(h.tags_ms) FROM hidden_part_tags h
                                   WHERE h.transaction_id = transactions.id), 0)))
                  WHERE id IN ({ph})"
            ),
            params_from_iter(chunk),
        )?;
        for &id in chunk {
            parts_follow_booking(conn, id)?;
        }
    }
    Ok(())
}

/// Live bookings among `ids` (a deleted booking is never tagged).
fn live_bookings(conn: &Connection, ids: &[i64]) -> CoreResult<Vec<i64>> {
    let mut out = Vec::new();
    for chunk in ids.chunks(500) {
        let ph = vec!["?"; chunk.len()].join(",");
        let found: Vec<i64> = conn
            .prepare(&format!(
                "SELECT id FROM transactions WHERE deleted_ms IS NULL AND id IN ({ph})"
            ))?
            .query_map(params_from_iter(chunk), |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        out.extend(found);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Tags of the bookings `ids`, sorted like the tag list.
pub(crate) fn tags_for_bookings(
    conn: &Connection,
    ids: &[i64],
) -> CoreResult<HashMap<i64, Vec<BookingTag>>> {
    // a tag on several parts of a split booking is listed once
    const SELECT: &str = "SELECT DISTINCT x.transaction_id, g.id, g.name, g.color_hex, g.sort_order
               FROM transaction_tags x JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL";
    const ORDER: &str = "ORDER BY g.sort_order, g.name COLLATE NOCASE, g.id";
    fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, BookingTag)> {
        Ok((
            r.get(0)?,
            BookingTag {
                id: r.get(1)?,
                name: r.get(2)?,
                color_hex: r.get(3)?,
            },
        ))
    }
    let mut out: HashMap<i64, Vec<BookingTag>> = HashMap::new();
    if ids.len() <= 500 {
        if ids.is_empty() {
            return Ok(out);
        }
        let ph = vec!["?"; ids.len()].join(",");
        let mut st = conn.prepare(&format!(
            "{SELECT} WHERE x.transaction_id IN ({ph}) {ORDER}"
        ))?;
        for r in st.query_map(params_from_iter(ids), row)? {
            let (t, tag) = r?;
            out.entry(t).or_default().push(tag);
        }
        return Ok(out);
    }
    // Large pages (dashboard, "all bookings"): one pass over the links,
    // which costs as much as there are tagged bookings, not as many chunked
    // IN lookups as there are rows.
    let wanted: HashSet<i64> = ids.iter().copied().collect();
    let mut st = conn.prepare(&format!("{SELECT} {ORDER}"))?;
    for r in st.query_map([], row)? {
        let (t, tag) = r?;
        if wanted.contains(&t) {
            out.entry(t).or_default().push(tag);
        }
    }
    Ok(out)
}

/// Tags of the parts of the split bookings `ids` (at most 500), by `(booking, part uuid)`,
/// sorted like the tag list (#2773).
pub(crate) fn part_tags_for_bookings(
    conn: &Connection,
    ids: &[i64],
) -> CoreResult<HashMap<(i64, String), Vec<BookingTag>>> {
    let mut out: HashMap<(i64, String), Vec<BookingTag>> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let ph = vec!["?"; ids.len()].join(",");
    let mut st = conn.prepare(&format!(
        "SELECT x.transaction_id, x.part_uuid, g.id, g.name, g.color_hex
           FROM transaction_tags x JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL
          WHERE x.transaction_id IN ({ph}) AND x.part_uuid != ''
          ORDER BY g.sort_order, g.name COLLATE NOCASE, g.id"
    ))?;
    let rows = st.query_map(params_from_iter(ids), |r| {
        Ok((
            (r.get(0)?, r.get(1)?),
            BookingTag {
                id: r.get(2)?,
                name: r.get(3)?,
                color_hex: r.get(4)?,
            },
        ))
    })?;
    for row in rows {
        let (key, tag) = row?;
        out.entry(key).or_default().push(tag);
    }
    Ok(out)
}

/// Moves the links of merged tags to their live survivor and drops links to
/// deleted tags. Derived state: stamps nothing.
pub(crate) fn normalize_links(conn: &Connection) -> CoreResult<()> {
    let rows: Vec<(i64, String, Option<i64>, Option<String>)> = conn
        .prepare("SELECT id, uuid, deleted_ms, merged_into FROM tags")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    let by_uuid: HashMap<&str, (i64, bool, Option<&str>)> = rows
        .iter()
        .map(|(id, u, d, m)| (u.as_str(), (*id, d.is_none(), m.as_deref())))
        .collect();
    for (id, _, deleted, merged) in &rows {
        if deleted.is_none() {
            continue;
        }
        // follow the merge chain to a live tag (bounded against cycles)
        let mut target = None;
        let mut cur = merged.as_deref();
        let mut seen = HashSet::new();
        while let Some(u) = cur {
            if !seen.insert(u) {
                break;
            }
            match by_uuid.get(u) {
                Some(&(tid, true, _)) => {
                    target = Some(tid);
                    break;
                }
                Some(&(_, false, next)) => cur = next,
                None => break,
            }
        }
        if let Some(tid) = target {
            conn.execute(
                "INSERT OR IGNORE INTO transaction_tags(transaction_id, part_uuid, tag_id)
                 SELECT transaction_id, part_uuid, ?2 FROM transaction_tags WHERE tag_id = ?1",
                params![id, tid],
            )?;
        }
        conn.execute("DELETE FROM transaction_tags WHERE tag_id = ?1", [id])?;
    }
    Ok(())
}

/// Every tag uuid (deleted and merged ones too) -> the id of its live tag:
/// itself, or the survivor its merge chain leads to. Deleted tags without a
/// survivor are missing. Rules keep their tags as uuids (#580), so a rename or
/// a merge on any device carries over.
pub(crate) fn live_tag_ids_by_uuid(conn: &Connection) -> CoreResult<HashMap<String, i64>> {
    let rows: Vec<(i64, String, bool, Option<String>)> = conn
        .prepare("SELECT id, uuid, deleted_ms IS NULL, merged_into FROM tags")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    let by_uuid: HashMap<&str, (i64, bool, Option<&str>)> = rows
        .iter()
        .map(|(id, u, live, m)| (u.as_str(), (*id, *live, m.as_deref())))
        .collect();
    let mut out = HashMap::new();
    for (_, uuid, _, _) in &rows {
        let mut cur = Some(uuid.as_str());
        let mut seen = HashSet::new();
        while let Some(u) = cur {
            if !seen.insert(u) {
                break;
            }
            match by_uuid.get(u) {
                Some(&(id, true, _)) => {
                    out.insert(uuid.clone(), id);
                    break;
                }
                Some(&(_, false, next)) => cur = next,
                None => break,
            }
        }
    }
    Ok(out)
}

/// The uuids of the live tags `ids` as a rule stores them (JSON array, sorted);
/// an id that is no live tag is refused.
pub(crate) fn rule_tag_uuids(conn: &Connection, ids: &[i64]) -> CoreResult<String> {
    let mut uuids = Vec::new();
    for id in ids {
        let uuid: Option<String> = conn
            .query_row(
                "SELECT uuid FROM tags WHERE id = ?1 AND deleted_ms IS NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        uuids.push(uuid.ok_or_else(|| not_found(*id))?);
    }
    uuids.sort();
    uuids.dedup();
    if uuids.is_empty() {
        return Ok(String::new());
    }
    Ok(serde_json::to_string(&uuids)?)
}

/// The live tag ids of a rule's stored `tag_uuids`, sorted; tags deleted since
/// drop out, merged ones become their survivor.
pub(crate) fn rule_tag_ids(stored: &str, live: &HashMap<String, i64>) -> Vec<i64> {
    let uuids: Vec<String> = serde_json::from_str(stored).unwrap_or_default();
    let mut ids: Vec<i64> = uuids.iter().filter_map(|u| live.get(u).copied()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Adds the tags of the matching rules to bookings (#580); never removes one.
/// `all`: every live booking of an active account ("Regeln anwenden", saving a
/// rule); otherwise only bookings whose tags nobody has touched yet
/// (`tags_ms = 0`), so a tag removed by hand stays removed on the next fetch.
/// `only` restricts the run to these bookings. Changed tag sets are stamped like
/// an edit, so they sync. Split bookings are left out: their tags belong to their
/// parts (#2773), like their categories. Returns the bookings that got a tag.
pub(crate) fn tag_by_rules(
    conn: &Connection,
    set: &crate::rules::RuleSet,
    all: bool,
    only: Option<&HashSet<i64>>,
) -> CoreResult<HashSet<i64>> {
    let mut changed = HashSet::new();
    if !set.sets_tags() {
        return Ok(changed);
    }
    let scope = if all {
        ""
    } else {
        // Only actual edits count. The folded union remembers a split stamp (#4343).
        " AND t.tags_ms = 0 AND NOT EXISTS (
            SELECT 1 FROM hidden_part_tags h WHERE h.transaction_id = t.id
              AND h.tags_ms > 0 AND h.part_uuid NOT GLOB ?)"
    };
    let ids_json = only.map(serde_json::to_string).transpose()?;
    let ids_sql = if ids_json.is_some() {
        " AND t.id IN (SELECT value FROM json_each(?))"
    } else {
        ""
    };
    let mut have: HashMap<i64, HashSet<i64>> = HashMap::new();
    for row in conn
        .prepare("SELECT transaction_id, tag_id FROM transaction_tags")?
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
    {
        let (b, t) = row?;
        have.entry(b).or_default().insert(t);
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM transactions t JOIN accounts a ON a.id = t.account_id
         WHERE a.archived_unix IS NULL AND a.deleted_ms IS NULL AND t.deleted_ms IS NULL{scope}{ids_sql}
           AND NOT {}",
        crate::rules::RuleRow::COLUMNS,
        crate::planning::entry_sql::is_split("t")
    ))?;
    let mut add = conn.prepare(
        "INSERT OR IGNORE INTO transaction_tags(transaction_id, tag_id) VALUES (?1, ?2)",
    )?;
    let args = (!all)
        .then_some(merge::FOLDED_PATTERN)
        .into_iter()
        .chain(ids_json.as_deref());
    let mut rows = stmt.query(params_from_iter(args))?;
    while let Some(row) = rows.next()? {
        let input = crate::rules::RuleRow::borrowed_input(row)?;
        let id: i64 = row.get(0)?;
        let current = have.get(&id);
        for tag in set.tags_for(&input) {
            if current.is_some_and(|c| c.contains(&tag)) {
                continue;
            }
            add.execute(params![id, tag])?;
            changed.insert(id);
        }
    }
    let ids: Vec<i64> = changed.iter().copied().collect();
    stamp_bookings(conn, &ids)?;
    Ok(changed)
}

/// Adds the tags named `add` (created when missing) to `booking_ids` and
/// removes the live tags named `remove` (unknown names are ignored), for the
/// local API's `set_tags`. The caller passes live bookings that are not split
/// (their tags belong to their parts, #2773) and owns the transaction. Returns the names of the tags it created and the bookings
/// whose tag set changed (stamped as edited now).
pub(crate) fn edit_tags_by_name(
    conn: &Connection,
    booking_ids: &[i64],
    add: &[String],
    remove: &[String],
) -> CoreResult<(Vec<String>, HashSet<i64>)> {
    let mut created = Vec::new();
    let mut add_ids = Vec::new();
    for name in add {
        let clean = clean_name(name)?;
        if live_by_name(conn, &clean)?.is_none() {
            created.push(clean.clone());
        }
        add_ids.push(Vault::ensure_tag(conn, &clean)?);
    }
    let mut remove_ids = Vec::new();
    for name in remove {
        if let Some(id) = live_by_name(conn, &clean_name(name)?)? {
            remove_ids.push(id);
        }
    }
    let mut changed = HashSet::new();
    let mut ins = conn.prepare(
        "INSERT OR IGNORE INTO transaction_tags(transaction_id, tag_id) VALUES (?1, ?2)",
    )?;
    let mut del =
        conn.prepare("DELETE FROM transaction_tags WHERE transaction_id = ?1 AND tag_id = ?2")?;
    for &id in booking_ids {
        for &tag in &add_ids {
            if ins.execute(params![id, tag])? > 0 {
                changed.insert(id);
            }
        }
        for &tag in &remove_ids {
            if del.execute(params![id, tag])? > 0 {
                changed.insert(id);
            }
        }
    }
    let ids: Vec<i64> = changed.iter().copied().collect();
    stamp_bookings(conn, &ids)?;
    Ok((created, changed))
}

/// Replaces the live tags of one entry of booking `id`: the whole booking (`part_uuid` "")
/// or one part. Stamps that entry's tag set when it changed.
fn replace_entry_tags(
    db: &Connection,
    id: i64,
    part_uuid: &str,
    tag_ids: Vec<i64>,
) -> CoreResult<()> {
    let tx = db.unchecked_transaction()?;
    replace_entry_tags_in(&tx, id, part_uuid, tag_ids)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn replace_entry_tags_in(
    db: &rusqlite::Transaction<'_>,
    id: i64,
    part_uuid: &str,
    mut wanted: Vec<i64>,
) -> CoreResult<()> {
    wanted.sort_unstable();
    wanted.dedup();
    for tag in &wanted {
        ensure_live(db, *tag)?;
    }
    let current: Vec<i64> = db
        .prepare(
            "SELECT x.tag_id FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
              WHERE x.transaction_id = ?1 AND x.part_uuid = ?2 AND g.deleted_ms IS NULL
              ORDER BY x.tag_id",
        )?
        .query_map(params![id, part_uuid], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    if current == wanted {
        return Ok(());
    }
    db.execute(
        "DELETE FROM transaction_tags WHERE transaction_id = ?1 AND part_uuid = ?2",
        params![id, part_uuid],
    )?;
    tag_part(db, id, part_uuid, &wanted)?;
    if part_uuid.is_empty() {
        stamp_tags(db, id)?;
    } else {
        stamp_parts(db, id, &[part_uuid.to_string()])?;
    }
    Ok(())
}

impl Vault {
    /// The id of the live tag named `name`, created if missing; for importers
    /// and the "new tag" field of the booking detail.
    pub(crate) fn ensure_tag(conn: &Connection, name: &str) -> CoreResult<i64> {
        let name = clean_name(name)?;
        if let Some(id) = live_by_name(conn, &name)? {
            return Ok(id);
        }
        // The name's uuid, unless a row holds it already: a renamed tag keeps
        // its first name's uuid, and a deleted one stays deleted on every
        // device. Then a fresh uuid; the merge combines same-named tags.
        let mut uuid = crate::sync_merge::tag_uuid_for_name(&name);
        let taken: bool = conn.query_row(
            "SELECT count(*) > 0 FROM tags WHERE uuid = ?1",
            [&uuid],
            |r| r.get(0),
        )?;
        if taken {
            uuid = uuid::Uuid::new_v4().to_string();
        }
        let order: i32 = conn.query_row(
            "SELECT IFNULL(MAX(sort_order) + 1, 0) FROM tags WHERE deleted_ms IS NULL",
            [],
            |r| r.get(0),
        )?;
        conn.execute(
            "INSERT INTO tags(uuid, name, sort_order, updated_ms) VALUES (?1, ?2, ?3, ?4)",
            params![uuid, name, order, now_ms()],
        )?;
        Ok(conn.last_insert_rowid())
    }
}

#[uniffi::export]
impl Vault {
    /// All live tags with their booking counts, in list order.
    pub fn list_tags(&self) -> Result<Vec<Tag>, CoreError> {
        let db = self.db()?;
        // All links per tag minus the links of deleted bookings, both from indexes:
        // looking up the booking row of every link took ~80 ms on 41k bookings with a
        // third tagged (the main thread calls this after every tag change), this ~2 ms.
        // CROSS JOIN keeps the bookings outside: few are deleted, so few links to probe.
        let mut st = db.prepare(
            "SELECT g.id, g.name, g.color_hex, g.sort_order, IFNULL(a.n, 0) - IFNULL(d.n, 0)
               FROM tags g
               LEFT JOIN (SELECT tag_id, count(DISTINCT transaction_id) AS n
                            FROM transaction_tags GROUP BY tag_id) a
                      ON a.tag_id = g.id
               LEFT JOIN (SELECT x.tag_id, count(DISTINCT x.transaction_id) AS n
                            FROM transactions t CROSS JOIN transaction_tags x
                                 ON x.transaction_id = t.id
                           WHERE t.deleted_ms IS NOT NULL
                           GROUP BY x.tag_id) d
                      ON d.tag_id = g.id
              WHERE g.deleted_ms IS NULL
              ORDER BY g.sort_order, g.name COLLATE NOCASE, g.id",
        )?;
        let tags = st
            .query_map([], |r| {
                Ok(Tag {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color_hex: r.get(2)?,
                    sort_order: r.get(3)?,
                    booking_count: r.get::<_, i64>(4)? as u32,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(tags)
    }

    /// Creates a tag; an existing live tag of the same name (any case) is
    /// returned instead, so typing a known name never makes a twin.
    pub fn create_tag(&self, name: String, color_hex: String) -> Result<Tag, CoreError> {
        let color = clean_color(&color_hex)?;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let id = known_or_new(&tx, &name, &color)?;
        let tag = tag_row(&tx, id)?;
        tx.commit()?;
        Ok(tag)
    }

    /// Renames a tag; a name another live tag already has is refused (merge
    /// the two instead, `merge_tag_into`).
    pub fn rename_tag(&self, id: i64, name: String) -> Result<Tag, CoreError> {
        let name = clean_name(&name)?;
        let db = self.db()?;
        ensure_live(&db, id)?;
        if live_by_name(&db, &name)?.is_some_and(|other| other != id) {
            return Err(CoreError::invalid(tr(
                "Es gibt schon einen Tag mit diesem Namen.",
            )));
        }
        db.execute(
            "UPDATE tags SET name = ?2, updated_ms = next_version_stamp(updated_ms) WHERE id = ?1",
            params![id, name],
        )?;
        tag_row(&db, id)
    }

    /// Sets the colour (`#RRGGBB`, "" = default).
    pub fn set_tag_color(&self, id: i64, color_hex: String) -> Result<(), CoreError> {
        let color = clean_color(&color_hex)?;
        let db = self.db()?;
        ensure_live(&db, id)?;
        db.execute(
            "UPDATE tags SET color_hex = ?2, updated_ms = next_version_stamp(updated_ms) WHERE id = ?1",
            params![id, color],
        )?;
        Ok(())
    }

    /// Puts the tags in this order (ids not listed keep their place after them).
    pub fn reorder_tags(&self, ids: Vec<i64>) -> Result<(), CoreError> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        for (i, id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE tags SET sort_order = ?2, updated_ms = next_version_stamp(updated_ms)
                  WHERE id = ?1 AND deleted_ms IS NULL AND sort_order != ?2",
                params![id, i as i32],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes a tag: it drops off every booking; the bookings stay.
    pub fn delete_tag(&self, id: i64) -> Result<(), CoreError> {
        let db = self.db()?;
        ensure_live(&db, id)?;
        let tx = db.unchecked_transaction()?;
        delete_tag_in(&tx, id)?;
        normalize_links(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes those of the tags `ids` that neither a live booking (or a part of one)
    /// carries nor a rule adds, paused rules included. The check and the deletion are one
    /// step, so a tag put to use since the list was shown stays (#4049). Returns the ids
    /// still in use; tags that are gone already are skipped.
    pub fn delete_unused_tags(&self, ids: Vec<i64>) -> Result<Vec<i64>, CoreError> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let in_rules: HashSet<i64> = Self::load_rules(&tx)?
            .into_iter()
            .flat_map(|r| r.tag_ids)
            .collect();
        let mut kept = Vec::new();
        for id in ids {
            match tag_row(&tx, id) {
                Ok(tag) if tag.booking_count > 0 || in_rules.contains(&id) => kept.push(id),
                Ok(_) => delete_tag_in(&tx, id)?,
                Err(CoreError::NotFound { .. }) => {}
                Err(e) => return Err(e),
            }
        }
        normalize_links(&tx)?;
        tx.commit()?;
        Ok(kept)
    }

    /// Merges tag `source` into `target`: every booking of `source` carries
    /// `target` afterwards, `source` is gone (on every device after sync).
    pub fn merge_tag_into(&self, source: i64, target: i64) -> Result<(), CoreError> {
        if source == target {
            return Err(CoreError::invalid(tr(
                "Ein Tag kann nicht mit sich selbst zusammengeführt werden.",
            )));
        }
        let db = self.db()?;
        ensure_live(&db, source)?;
        ensure_live(&db, target)?;
        let tx = db.unchecked_transaction()?;
        let now = now_ms();
        tx.execute(
            "UPDATE tags SET deleted_ms = ?3, updated_ms = next_version_stamp(updated_ms),
                    merged_into = (SELECT uuid FROM tags WHERE id = ?2)
              WHERE id = ?1",
            params![source, target, now],
        )?;
        normalize_links(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces the tags of one booking. A split booking is refused: its tags belong to its
    /// parts (`set_part_tags`, #2773).
    pub fn set_booking_tags(&self, booking_id: i64, tag_ids: Vec<i64>) -> Result<(), CoreError> {
        let db = self.db()?;
        if live_bookings(&db, &[booking_id])?.is_empty() {
            return Err(CoreError::NotFound {
                what: format!("booking {booking_id}"),
            });
        }
        if !split_bookings(&db, &[booking_id])?.is_empty() {
            return Err(split_refused());
        }
        replace_entry_tags(&db, booking_id, "", tag_ids)
    }

    /// Replaces the tags of part `part_uuid` of the split booking `booking_id` (#2773).
    pub fn set_part_tags(
        &self,
        booking_id: i64,
        part_uuid: String,
        tag_ids: Vec<i64>,
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        let part: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM transaction_splits sp JOIN transactions t ON t.id = sp.transaction_id
                            WHERE sp.transaction_id = ?1 AND sp.uuid = ?2 AND t.deleted_ms IS NULL)",
            params![booking_id, part_uuid],
            |r| r.get(0),
        )?;
        if !part || part_uuid.is_empty() {
            return Err(CoreError::NotFound {
                what: format!("part {part_uuid} of booking {booking_id}"),
            });
        }
        replace_entry_tags(&db, booking_id, &part_uuid, tag_ids)
    }

    /// Adds tag `tag_id` to the bookings `booking_ids` (multi-selection). Split bookings
    /// are left out and reported: their tags belong to their parts (#2773). The bookings
    /// that did not carry the tag yet are reported too, so the caller can undo exactly
    /// those with `remove_tag_from_bookings`.
    pub fn add_tag_to_bookings(
        &self,
        booking_ids: Vec<i64>,
        tag_id: i64,
    ) -> Result<TagChange, CoreError> {
        let db = self.db()?;
        ensure_live(&db, tag_id)?;
        let tx = db.unchecked_transaction()?;
        let (unsplit, skipped_split) = split_apart(&tx, &booking_ids)?;
        let changed = add_links(&tx, &unsplit, tag_id)?;
        tx.commit()?;
        Ok(TagChange {
            tag_id: Some(tag_id),
            changed,
            skipped_split,
        })
    }

    /// Adds the tag named `name` to the bookings `booking_ids`, as `add_tag_to_bookings`.
    /// A tag of that name (any case) is created with `color_hex` if there is none, but not
    /// when no booking could carry it (all split): typing a name never leaves an unused tag.
    pub fn add_tag_named_to_bookings(
        &self,
        booking_ids: Vec<i64>,
        name: String,
        color_hex: String,
    ) -> Result<TagChange, CoreError> {
        let color = clean_color(&color_hex)?;
        let name = clean_name(&name)?;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let (unsplit, skipped_split) = split_apart(&tx, &booking_ids)?;
        if unsplit.is_empty() && live_by_name(&tx, &name)?.is_none() {
            return Ok(TagChange {
                tag_id: None,
                changed: Vec::new(),
                skipped_split,
            });
        }
        let tag_id = known_or_new(&tx, &name, &color)?;
        let changed = add_links(&tx, &unsplit, tag_id)?;
        tx.commit()?;
        Ok(TagChange {
            tag_id: Some(tag_id),
            changed,
            skipped_split,
        })
    }

    /// Removes tag `tag_id` from the bookings `booking_ids`; reports the bookings that
    /// carried it and the split ones left out, as `add_tag_to_bookings`.
    pub fn remove_tag_from_bookings(
        &self,
        booking_ids: Vec<i64>,
        tag_id: i64,
    ) -> Result<TagChange, CoreError> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let (unsplit, skipped_split) = split_apart(&tx, &booking_ids)?;
        let mut changed = Vec::new();
        for id in unsplit {
            let n = tx.execute(
                "DELETE FROM transaction_tags WHERE transaction_id = ?1 AND part_uuid = '' AND tag_id = ?2",
                params![id, tag_id],
            )?;
            if n > 0 {
                changed.push(id);
            }
        }
        stamp_bookings(&tx, &changed)?;
        tx.commit()?;
        Ok(TagChange {
            tag_id: Some(tag_id),
            changed,
            skipped_split,
        })
    }
}
