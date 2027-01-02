//! Vault merge for tags (iCloud peer snapshot, #228).
//!
//! Tags are matched by `uuid`. Per tag the newest edit (`updated_ms`) wins for
//! name, colour and order, a deletion stays. Two live tags with the same name
//! but different uuids (created on two devices after a rename or deletion)
//! become one: the smaller uuid survives, the other turns into a tombstone
//! merged into it. Nothing here is stamped with the current time, so both
//! merge orders reach the same state. The tag sets of the bookings follow in
//! `sync_merge::merge_bookings` ([`TagIds`]).

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{Connection, params};

use super::{fold, normalize_links};
use crate::error::CoreResult;
use crate::schema::{has_column, has_table};
use crate::sync_merge::stamped::Stamped;

#[derive(Debug, Clone, PartialEq, Eq)]
struct TagBody {
    name: String,
    color_hex: String,
    sort_order: i32,
}

impl TagBody {
    /// Explicit, total, version-stable tie-break key.
    fn tie_break_key(&self) -> (&str, &str, i32) {
        (self.name.as_str(), self.color_hex.as_str(), self.sort_order)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    body: Stamped<TagBody>,
    deleted_ms: Option<i64>,
    merged_into: Option<String>,
}

impl Row {
    /// Joins `o` into `self`; the same result in either order.
    fn merge(&mut self, o: &Row) {
        self.body
            .merge_cmp(&o.body, |a, b| a.tie_break_key().cmp(&b.tie_break_key()));
        self.deleted_ms = self.deleted_ms.max(o.deleted_ms);
        self.merged_into = self.merged_into.clone().max(o.merged_into.clone());
    }
}

fn load(conn: &Connection, schema: &str) -> CoreResult<BTreeMap<String, Row>> {
    if !has_table(conn, schema, "tags")? {
        return Ok(BTreeMap::new());
    }
    let rows = conn
        // includes tombstones: deletions travel
        .prepare(&format!(
            "SELECT uuid, name, color_hex, sort_order, updated_ms, deleted_ms, merged_into
               FROM {schema}.tags"
        ))?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Row {
                    body: Stamped::new(
                        TagBody {
                            name: r.get(1)?,
                            color_hex: r.get(2)?,
                            sort_order: r.get(3)?,
                        },
                        r.get(4)?,
                    ),
                    deleted_ms: r.get(5)?,
                    merged_into: r.get(6)?,
                },
            ))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// A peer's tag with the local rules applied: name collapsed and cut to the
/// length limit (a row without a usable name is dropped), colour reset when it
/// is not `#RRGGBB`.
fn sanitize_peer(mut r: Row) -> Option<Row> {
    let name = r
        .body
        .value
        .name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        return None;
    }
    r.body.value.name = name.chars().take(super::MAX_NAME).collect();
    r.body.value.color_hex = super::clean_color(&r.body.value.color_hex).unwrap_or_default();
    Some(r)
}

/// Merges `other.tags` into `main.tags`, then moves booking links off merged
/// and deleted tags.
pub(crate) fn merge_attached(conn: &Connection) -> CoreResult<()> {
    let local = load(conn, "main")?;
    let mut state = local.clone();
    for (uuid, o) in load(conn, "other")? {
        // A peer's rows get the checks local edits and the local API enforce:
        // a name that is empty or absurdly long, or a colour that is no #RRGGBB,
        // must not arrive through a sync folder.
        let Some(o) = sanitize_peer(o) else { continue };
        state.entry(uuid).and_modify(|r| r.merge(&o)).or_insert(o);
    }
    // same name, different uuid: the smaller uuid survives (BTreeMap order)
    let mut survivors: HashMap<String, (String, i64)> = HashMap::new();
    for (uuid, r) in &mut state {
        if r.deleted_ms.is_some() {
            continue;
        }
        match survivors.entry(fold(&r.body.value.name)) {
            Entry::Occupied(e) => {
                let (survivor, survivor_ms) = e.get();
                r.deleted_ms = Some(r.body.ms.max(*survivor_ms));
                r.merged_into = Some(survivor.clone());
            }
            Entry::Vacant(e) => {
                e.insert((uuid.clone(), r.body.ms));
            }
        }
    }
    for (uuid, r) in &state {
        let b = &r.body.value;
        match local.get(uuid) {
            Some(old) if old == r => {}
            Some(_) => {
                conn.execute(
                    "UPDATE tags SET name = ?2, color_hex = ?3, sort_order = ?4, updated_ms = ?5,
                            deleted_ms = ?6, merged_into = ?7
                      WHERE uuid = ?1",
                    params![
                        uuid,
                        b.name,
                        b.color_hex,
                        b.sort_order,
                        r.body.ms,
                        r.deleted_ms,
                        r.merged_into
                    ],
                )?;
            }
            None => {
                conn.execute(
                    "INSERT INTO tags(uuid, name, color_hex, sort_order, updated_ms, deleted_ms, merged_into)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        uuid,
                        b.name,
                        b.color_hex,
                        b.sort_order,
                        r.body.ms,
                        r.deleted_ms,
                        r.merged_into
                    ],
                )?;
            }
        }
    }
    normalize_links(conn)
}

/// Tag ids of both sides as uuids of live local tags, after [`merge_attached`].
pub(crate) struct TagIds {
    /// live local tag: uuid -> id
    id_of: HashMap<String, i64>,
    /// other tag id -> its live local survivor's uuid
    other: HashMap<i64, String>,
    /// local tag id -> uuid (live only)
    local: HashMap<i64, String>,
    /// any tag uuid of either side -> its live local survivor's uuid
    survivor: HashMap<String, String>,
    other_has_tags: bool,
}

/// Sorted `(part uuid, tag uuid)` pairs of one booking; part `""` = the whole booking (#2773).
pub(crate) type TagSet = Vec<(String, String)>;

/// Part uuid -> the edit stamp of its tags, for the parts whose stamp is not the booking's.
pub(crate) type PartStamps = BTreeMap<String, i64>;

/// The tags of one booking by entry (its parts, or `""` for one that is not split), each with
/// the stamp of its last edit.
pub(crate) type EntryTags = BTreeMap<String, (i64, BTreeSet<String>)>;

/// Reserved non-UUIDs in hidden_part_tags. These describe one undo, never tag edits.
pub(crate) const FOLDED_PATTERN: &str = "@folded-*";
const FOLDED_SPLIT: &str = "@folded-split";
const FOLDED_BASE: &str = "@folded-base";
const FOLDED_PART: &str = "@folded-part:";

/// A new allocation or undo supersedes the previous undo. Before removing the
/// parts, capture just the links still visible on them, with their own stamps.
pub(crate) fn reset_fold(conn: &Connection, id: i64, undo: bool) -> CoreResult<()> {
    conn.execute(
        "DELETE FROM hidden_part_tags WHERE transaction_id = ?1 AND part_uuid GLOB ?2",
        params![id, FOLDED_PATTERN],
    )?;
    if undo {
        conn.execute(
            "INSERT INTO hidden_part_tags(transaction_id, part_uuid, tags_ms, tag_uuids)
             SELECT ?1, ?2 || part, stamp, json_group_array(tag) FROM (
                SELECT s.uuid AS part, COALESCE(s.tags_ms, t.tags_ms) AS stamp, g.uuid AS tag
                FROM transactions t JOIN transaction_splits s ON s.transaction_id = t.id
                JOIN transaction_tags x ON x.transaction_id = t.id AND x.part_uuid = s.uuid
                JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL
                WHERE t.id = ?1 ORDER BY s.uuid, g.uuid)
             GROUP BY part, stamp",
            params![id, FOLDED_PART],
        )?;
    }
    Ok(())
}

/// Called once the undo has its stamp and the links have moved to the booking.
/// A later amount edit also advances splits_ms, even before the first sync.
pub(crate) fn record_fold(conn: &Connection, id: i64) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO hidden_part_tags(transaction_id, part_uuid, tags_ms, tag_uuids)
         SELECT t.id, ?2, t.splits_ms,
                (SELECT json_group_array(uuid) FROM
                    (SELECT g.uuid FROM transaction_tags x JOIN tags g ON g.id = x.tag_id
                      WHERE x.transaction_id = t.id AND x.part_uuid = '' AND g.deleted_ms IS NULL
                      ORDER BY g.uuid))
           FROM transactions t WHERE t.id = ?1",
        params![id, FOLDED_SPLIT],
    )?;
    Ok(())
}

/// Choose an undo as a unit (#4343). An undo that saw the winning whole
/// edit takes precedence, then the later undo. Never rank the derived display.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct FoldedSplit {
    base: (i64, BTreeSet<String>),
    split: (i64, BTreeSet<String>),
    parts: EntryTags,
}

impl FoldedSplit {
    fn read(shown: &EntryTags, hidden: &EntryTags, splits_ms: i64) -> Option<Self> {
        let saved = hidden.get(FOLDED_SPLIT);
        let split = match shown.get("") {
            // Older snapshots can lack a separate undo stamp.
            Some((0, tags)) if !hidden.is_empty() => {
                saved.cloned().unwrap_or_else(|| (splits_ms, tags.clone()))
            }
            Some(_) => return None,
            None => saved?.clone(),
        };
        let base = hidden
            .get(FOLDED_BASE)
            .or_else(|| hidden.get(""))
            .cloned()
            .unwrap_or_default();
        let parts = hidden
            .iter()
            .filter_map(|(key, state)| {
                Some((key.strip_prefix(FOLDED_PART)?.to_owned(), state.clone()))
            })
            .collect();
        Some(Self { base, split, parts })
    }

    fn display(&self, known: &EntryTags) -> BTreeSet<String> {
        let Some(whole) = known.get("").filter(|edit| **edit != self.base) else {
            return self.split.1.clone();
        };
        // A concurrent whole edit covers the older parts. A tag must have been
        // visible on this very part at undo and still belong to it after sync.
        let mut tags = whole.1.clone();
        for (part, (ms, visible)) in &self.parts {
            if *ms > whole.0
                && let Some((_, current)) = known.get(part)
            {
                tags.extend(visible.intersection(current).cloned());
            }
        }
        tags
    }

    fn save(self, known: &mut EntryTags) {
        known.insert(FOLDED_BASE.to_owned(), self.base);
        known.insert(FOLDED_SPLIT.to_owned(), self.split);
        for (part, state) in self.parts {
            known.insert(format!("{FOLDED_PART}{part}"), state);
        }
    }
}

/// The entries of a booking with the parts `parts`.
pub(crate) fn entry_tags(
    parts: &[String],
    tags: &TagSet,
    tags_ms: i64,
    part_ms: &PartStamps,
) -> EntryTags {
    let whole = [String::new()];
    let entries = if parts.is_empty() { &whole } else { parts };
    let mut out: EntryTags = entries
        .iter()
        .map(|e| {
            let ms = part_ms.get(e).copied().unwrap_or(tags_ms);
            (e.clone(), (ms, BTreeSet::new()))
        })
        .collect();
    for (part, tag) in tags {
        if let Some((_, set)) = out.get_mut(part) {
            set.insert(tag.clone());
        }
    }
    out
}

/// Merges the tags of one booking on two devices for the parts `parts` it has afterwards
/// (none: not split). `shown`: the entries each device shows, `hidden`: those it only keeps.
/// Per entry the newest edit wins, shown or not; equal stamps: the larger set by value. An
/// edit of the whole booking reaches every part. A removed part takes its tags with it, even
/// if a peer edited them later: they come back only with the part. Last in the result: the
/// tags of the entries the booking does not show, for the next merge (#3974).
/// `newest_ms` is the newer tag stamp. `splits_ms` ranks two undone splits.
pub(crate) fn merge_part_tags(
    shown: [&EntryTags; 2],
    hidden: [&EntryTags; 2],
    parts: &[String],
    newest_ms: i64,
    splits_ms: [i64; 2],
) -> (TagSet, i64, PartStamps, EntryTags) {
    let mut known = EntryTags::new();
    // Undoing a split shows a union with no edit stamp (#4343). Only the real whole
    // edit kept alongside it can compete with the individual parts when they return.
    let undo = [0, 1].map(|i| FoldedSplit::read(shown[i], hidden[i], splits_ms[i]));
    let edits = (0..2)
        .filter(|&i| undo[i].is_none() || !shown[i].contains_key(""))
        .map(|i| shown[i]);
    for (e, state) in edits.chain(hidden).flatten() {
        if e.starts_with("@folded-") {
            continue;
        }
        let newest = known.entry(e.clone()).or_default();
        if state > newest {
            newest.clone_from(state);
        }
    }
    if parts.is_empty() && !shown.iter().any(|s| s.contains_key("")) {
        // Neither allocation fit the corrected amount. There is no explicit
        // deletion on either device, so keep the union on the booking.
        let last = || shown.into_iter().flat_map(|s| s.values());
        let ms = last().map(|g| g.0).max().unwrap_or(0);
        let tags = last().flat_map(|g| g.1.iter().cloned()).collect();
        known.insert(String::new(), (ms, tags));
    }
    let whole = known.get("").cloned();
    let entries = if parts.is_empty() {
        &[String::new()]
    } else {
        parts
    };
    let undo = undo.into_iter().flatten().max();
    let display = undo
        .as_ref()
        .filter(|_| parts.is_empty() && shown.iter().any(|s| s.contains_key("")))
        .map(|u| u.display(&known));
    let merged: EntryTags = entries
        .iter()
        .map(|e| {
            let state = display
                .as_ref()
                .map(|tags| (0, tags.clone()))
                .unwrap_or_else(|| known.remove(e).max(whole.clone()).unwrap_or_default());
            (e.clone(), state)
        })
        .collect();
    // an entry the whole booking's edit covers needs no state of its own
    known.retain(|e, state| e.is_empty() || Some(&*state) > whole.as_ref());
    let newest_ms = merged
        .values()
        .chain(known.values())
        .fold(newest_ms, |ms, state| ms.max(state.0));
    // a booking without parts has only the one stamp, which must be that of its tags
    let tags_ms = match merged.get("") {
        Some((ms, _)) => *ms,
        None => newest_ms,
    };
    let stamps = merged
        .iter()
        .filter(|(e, (ms, _))| !e.is_empty() && *ms != tags_ms)
        .map(|(e, (ms, _))| (e.clone(), *ms))
        .collect();
    let tags = merged
        .into_iter()
        .flat_map(|(e, (_, set))| set.into_iter().map(move |tag| (e.clone(), tag)))
        .collect();
    if let Some(undo) = undo
        && (!parts.is_empty() || display.is_some())
    {
        undo.save(&mut known);
    }
    (tags, tags_ms, stamps, known)
}

/// Replaces the hidden entries of local booking `id`.
pub(crate) fn write_hidden(conn: &Connection, id: i64, hidden: &EntryTags) -> CoreResult<()> {
    conn.execute(
        "DELETE FROM hidden_part_tags WHERE transaction_id = ?1",
        [id],
    )?;
    for (entry, (ms, tags)) in hidden {
        conn.execute(
            "INSERT INTO hidden_part_tags(transaction_id, part_uuid, tags_ms, tag_uuids)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, entry, ms, serde_json::to_string(tags)?],
        )?;
    }
    Ok(())
}

impl TagIds {
    pub(crate) fn load(conn: &Connection) -> CoreResult<Self> {
        let main: Vec<(i64, String, Option<i64>, Option<String>)> = conn
            .prepare("SELECT id, uuid, deleted_ms, merged_into FROM main.tags")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        let by_uuid: HashMap<&str, (bool, Option<&str>)> = main
            .iter()
            .map(|(_, u, d, m)| (u.as_str(), (d.is_none(), m.as_deref())))
            .collect();
        // a uuid's live survivor (bounded against merge cycles)
        let live = |uuid: &str| -> Option<String> {
            let mut cur = uuid;
            for _ in 0..32 {
                match by_uuid.get(cur)? {
                    (true, _) => return Some(cur.to_string()),
                    (false, next) => cur = (*next)?,
                }
            }
            None
        };
        let local: HashMap<i64, String> = main
            .iter()
            .filter(|(_, _, d, _)| d.is_none())
            .map(|(id, u, _, _)| (*id, u.clone()))
            .collect();
        let survivor = main
            .iter()
            .filter_map(|(_, u, _, _)| Some((u.clone(), live(u)?)))
            .collect();
        let id_of = local.iter().map(|(id, u)| (u.clone(), *id)).collect();
        let other_has_tags =
            has_table(conn, "other", "tags")? && has_table(conn, "other", "transaction_tags")?;
        let mut other = HashMap::new();
        if other_has_tags {
            let rows: Vec<(i64, String)> = conn
                .prepare("SELECT id, uuid FROM other.tags")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            for (id, uuid) in rows {
                if let Some(u) = live(&uuid) {
                    other.insert(id, u);
                }
            }
        }
        Ok(Self {
            id_of,
            other,
            local,
            survivor,
            other_has_tags,
        })
    }

    /// The live tags of a stored `hidden_part_tags.tag_uuids`. None: an unreadable row says
    /// nothing about the tags, which is not "no tags".
    pub(crate) fn resolve(&self, tag_uuids: &str) -> Option<BTreeSet<String>> {
        let uuids: Vec<String> = serde_json::from_str(tag_uuids).ok()?;
        let live = |u: &String| self.survivor.get(u).cloned();
        Some(uuids.iter().filter_map(live).collect())
    }

    /// booking id -> the tags of the entries it does not show (#3974), for `schema`. Tags
    /// deleted or merged since are resolved here, so the rows need no upkeep.
    pub(crate) fn hidden(
        &self,
        conn: &Connection,
        schema: &str,
    ) -> CoreResult<HashMap<i64, EntryTags>> {
        let mut out: HashMap<i64, EntryTags> = HashMap::new();
        if !has_table(conn, schema, "hidden_part_tags")? {
            return Ok(out);
        }
        let rows: Vec<(i64, String, i64, String)> = conn
            .prepare(&format!(
                "SELECT transaction_id, part_uuid, tags_ms, tag_uuids FROM {schema}.hidden_part_tags"
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        for (id, entry, ms, tags) in rows {
            if let Some(tags) = self.resolve(&tags) {
                out.entry(id).or_default().insert(entry, (ms, tags));
            }
        }
        Ok(out)
    }

    /// booking id -> its tag set, for `schema` ("main" or "other").
    pub(crate) fn sets(&self, conn: &Connection, schema: &str) -> CoreResult<HashMap<i64, TagSet>> {
        let map = if schema == "main" {
            &self.local
        } else {
            if !self.other_has_tags {
                return Ok(HashMap::new());
            }
            &self.other
        };
        // a peer table without parts (built before #2773) tags whole bookings
        let part = if has_column(conn, schema, "transaction_tags", "part_uuid")? {
            "part_uuid"
        } else {
            "''"
        };
        let rows: Vec<(i64, String, i64)> = conn
            .prepare(&format!(
                "SELECT transaction_id, {part}, tag_id FROM {schema}.transaction_tags"
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        let mut out: HashMap<i64, TagSet> = HashMap::new();
        for (t, part, tag) in rows {
            if let Some(u) = map.get(&tag) {
                out.entry(t).or_default().push((part, u.clone()));
            }
        }
        for set in out.values_mut() {
            set.sort();
            set.dedup();
        }
        Ok(out)
    }

    /// Replaces the tags of local booking `id` by `set`; `normalize_part_tags` fits them to
    /// the parts the merge keeps.
    pub(crate) fn write(&self, conn: &Connection, id: i64, set: &TagSet) -> CoreResult<()> {
        conn.execute(
            "DELETE FROM transaction_tags WHERE transaction_id = ?1",
            [id],
        )?;
        for (part, uuid) in set {
            if let Some(tag) = self.id_of.get(uuid) {
                conn.execute(
                    "INSERT OR IGNORE INTO transaction_tags(transaction_id, part_uuid, tag_id)
                     VALUES (?1, ?2, ?3)",
                    params![id, part, tag],
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_merge::stamped::assert_semilattice;

    fn sample(
        name: &str,
        color: &str,
        order: i32,
        updated_ms: i64,
        deleted_ms: Option<i64>,
        merged_into: Option<&str>,
    ) -> Row {
        Row {
            body: Stamped::new(
                TagBody {
                    name: name.into(),
                    color_hex: color.into(),
                    sort_order: order,
                },
                updated_ms,
            ),
            deleted_ms,
            merged_into: merged_into.map(Into::into),
        }
    }

    #[test]
    fn tag_row_merge_is_a_semilattice() {
        let join = |a: &Row, b: &Row| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let a = sample("Arbeit", "#2563EB", 1, 100, None, None);
        let b = sample("Steuer", "#059669", 2, 100, Some(200), Some("t0"));
        let c = sample("Urlaub", "#DC2626", 0, 150, Some(250), None);
        assert_semilattice(&a, &b, &c, join);
        let merged = join(&join(&a, &b), &c);
        assert_eq!(merged.body.value.name, "Urlaub");
        assert_eq!(merged.deleted_ms, Some(250));
        assert_eq!(merged.merged_into.as_deref(), Some("t0"));
    }

    fn state(entry: &str, ms: i64, tag: &str) -> EntryTags {
        EntryTags::from([(entry.to_string(), (ms, BTreeSet::from([tag.to_string()])))])
    }

    #[test]
    fn equal_stamps_of_a_part_and_the_whole_booking_do_not_depend_on_the_order() {
        let parts = ["p".to_string()];
        let merge = |a: &EntryTags, b: &EntryTags| {
            let none = EntryTags::new();
            let (tags, tags_ms, part_ms, _) =
                merge_part_tags([a, b], [&none, &none], &parts, 200, [0; 2]);
            entry_tags(&parts, &tags, tags_ms, &part_ms)
        };
        let (whole, part, older) = (
            state("", 200, "z"),
            state("p", 200, "a"),
            state("p", 100, "a"),
        );
        let direct = merge(&whole, &part);
        assert_eq!(direct, state("p", 200, "z"));
        assert_eq!(direct, merge(&part, &whole));
        assert_eq!(direct, merge(&merge(&whole, &older), &part));
    }

    /// Neither allocation fits a corrected amount: the tags of all parts stay on the booking,
    /// whatever it had before it was split (#1471).
    #[test]
    fn hidden_tags_do_not_replace_the_union_of_two_rejected_allocations() {
        let (a, b, whole) = (state("p", 5, "x"), state("q", 5, "y"), state("", 5, "z"));
        let tag = |t: &str| (String::new(), t.to_string());
        for (shown, hidden) in [
            ([&a, &b], [&whole, &EntryTags::new()]),
            ([&b, &a], [&EntryTags::new(), &whole]),
        ] {
            let (tags, tags_ms, ..) = merge_part_tags(shown, hidden, &[], 5, [0; 2]);
            assert_eq!((tags, tags_ms), (vec![tag("x"), tag("y")], 5));
        }
    }
}
