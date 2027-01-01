//! Booking merge: per-field newest edit wins, splits and tags included. The
//! parts of a booking whose amount is not a synced unit are resolved against
//! the amount stored on its row (#1471).

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::stamped::Stamped;
use crate::booking_category::{Assignment, Stamp, Stored, clear_categories, write_category};
use crate::booking_edits::{EditStamp, write_checked, write_note};
use crate::error::CoreResult;
use crate::tags::merge::{EntryTags, PartStamps, entry_tags, merge_part_tags, write_hidden};

/// One split line: (part uuid, category uuid, amount, note).
type SplitLine = (String, Option<String>, i64, String);

/// The category of a booking as uuids of live local rows: set by hand, or by `rule`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Category {
    uuid: String,
    rule: Option<String>,
}

impl Category {
    /// From the columns of a booking; a category or rule that is gone counts as none.
    fn new(source: &str, uuid: Option<String>, rule: Option<String>) -> Option<Self> {
        let rule = match source {
            "manual" => None,
            "rule" => Some(rule?),
            _ => return None,
        };
        Some(Self { uuid: uuid?, rule })
    }

    fn by_rule(cat: &Option<Self>) -> bool {
        cat.as_ref().is_some_and(|c| c.rule.is_some())
    }

    /// `cat` with the ids of its category and rule in this vault.
    fn assignment(cat: &Option<Self>, category: Option<i64>, rule: Option<i64>) -> Assignment {
        match category {
            Some(category) if Self::by_rule(cat) => Assignment::Rule { category, rule },
            category => Assignment::by_hand(category),
        }
    }
}

/// The synced fields of a booking. The category is one field, whoever set it (#2957):
/// a merge takes over the other side's rule result and runs no rules itself.
#[derive(Clone, Debug, PartialEq, Eq)]
struct BookingEdits {
    cat: Stamped<Option<Category>>,
    note: Stamped<String>,
    checked: Stamped<bool>,
    text: Stamped<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
struct BookingFields {
    edits: BookingEdits,
    splits: Stamped<Vec<SplitLine>>,
    manual_amount: Option<i64>,
    /// edit stamp of `manual_dates` (#714): a date edit syncs on its own. For an Enable Banking
    /// booking the day the bank gave it (#4051)
    manual_dates: Stamped<Option<(String, Option<String>)>>,
    /// tag uuids, sorted (#228)
    tags: Stamped<crate::tags::merge::TagSet>,
    /// part uuid -> edit stamp of its tags, where it is not `tags.ms` (#2773)
    part_tags_ms: PartStamps,
    /// tags of the entries the booking does not show (#3974)
    hidden_tags: EntryTags,
    deleted_ms: Option<i64>,
    advanzia_hold_ms: i64,
    /// step 65 (#2404): > 0 the deletion it brought the booking back from,
    /// -1 a deletion from before it (possibly step 50's)
    restored_ms: i64,
}

impl BookingEdits {
    fn merge(&mut self, o: &Self) {
        // by hand before by rule before none
        self.cat.merge_by(&o.cat, |c| {
            c.clone().map(|c| (c.rule.is_none(), std::cmp::Reverse(c)))
        });
        self.note
            .merge_by(&o.note, |n| (n.chars().count(), n.clone()));
        self.checked.merge(&o.checked);
        self.text.merge_by(&o.text, |t| {
            (
                crate::text::is_clean(&t.0) && crate::text::is_clean(&t.1),
                t.clone(),
            )
        });
    }
}

/// Reconcile local booking edits before deduplicating the accounts containing them.
pub(crate) fn fold_booking_edits(conn: &Connection, keep: i64, duplicate: i64) -> CoreResult<()> {
    let mut stmt = conn.prepare_cached(
        "SELECT c.uuid, t.category_ms, t.note, t.note_ms, t.checked, t.checked_ms,
                t.counterparty, t.purpose, t.text_ms, t.category_source, r.uuid
           FROM transactions t
           LEFT JOIN categories c ON c.id=t.category_id AND c.deleted_ms IS NULL
           LEFT JOIN rules r ON r.id=t.rule_id AND r.deleted_ms IS NULL WHERE t.id=?1",
    )?;
    let mut read = |id| {
        stmt.query_row([id], |r| {
            Ok(BookingEdits {
                cat: Stamped::new(
                    Category::new(&r.get::<_, String>(9)?, r.get(0)?, r.get(10)?),
                    r.get(1)?,
                ),
                note: Stamped::new(r.get(2)?, r.get(3)?),
                checked: Stamped::new(r.get(4)?, r.get(5)?),
                text: Stamped::new((r.get(6)?, r.get(7)?), r.get(8)?),
            })
        })
    };
    let mut kept = read(keep)?;
    let mut other = read(duplicate)?;
    // Two legacy, unstamped rows keep their existing bank text and nonempty note.
    if kept.text.ms == 0 && other.text.ms == 0 {
        other.text.value.clone_from(&kept.text.value);
    }
    if kept.note.ms == 0 && other.note.ms == 0 && !kept.note.value.is_empty() {
        other.note.value.clone_from(&kept.note.value);
    }
    // A rule result was found for the amount and text of its own row: the copy's is no candidate.
    if Category::by_rule(&other.cat.value) {
        other.cat.clone_from(&kept.cat);
    }
    let old_kept = kept.clone();
    kept.merge(&other);
    if kept.cat != old_kept.cat {
        let category = if kept.cat.ms > 0 && kept.cat.value != old_kept.cat.value {
            let live = |table: &str, uuid: Option<&String>| {
                conn.query_row(
                    &format!("SELECT id FROM {table} WHERE uuid = ?1 AND deleted_ms IS NULL"),
                    [uuid],
                    |r| r.get(0),
                )
                .optional()
            };
            let category = live("categories", kept.cat.value.as_ref().map(|c| &c.uuid))?;
            let rule = live(
                "rules",
                kept.cat.value.as_ref().and_then(|c| c.rule.as_ref()),
            )?;
            Category::assignment(&kept.cat.value, category, rule)
        } else {
            Stored::read(conn, keep)?.assignment
        };
        write_category(conn, keep, category, Stamp::Exactly(kept.cat.ms))?;
    }
    if kept.note != old_kept.note {
        write_note(
            conn,
            keep,
            &kept.note.value,
            EditStamp::Exactly(kept.note.ms),
        )?;
    }
    if kept.checked != old_kept.checked {
        write_checked(
            conn,
            keep,
            kept.checked.value,
            EditStamp::Exactly(kept.checked.ms),
        )?;
    }
    if kept.text != old_kept.text {
        conn.execute(
            "UPDATE transactions SET counterparty=?2,purpose=?3,text_ms=?4 WHERE id=?1",
            params![keep, kept.text.value.0, kept.text.value.1, kept.text.ms],
        )?;
    }
    Ok(())
}

impl BookingFields {
    /// Merges the tags of a booking that is split on either side, for the parts `self` ended
    /// up with; two bookings that never had parts keep the whole-set merge of [`Self::merge`].
    fn merge_split_tags(&mut self, a: &Self, b: &Self) {
        if [a, b]
            .iter()
            .all(|f| f.splits.value.is_empty() && f.hidden_tags.is_empty())
        {
            return;
        }
        let parts = |f: &Self| {
            f.splits
                .value
                .iter()
                .map(|s| s.0.clone())
                .collect::<Vec<_>>()
        };
        let entries = |f: &Self| entry_tags(&parts(f), &f.tags.value, f.tags.ms, &f.part_tags_ms);
        (
            self.tags.value,
            self.tags.ms,
            self.part_tags_ms,
            self.hidden_tags,
        ) = merge_part_tags(
            [&entries(a), &entries(b)],
            [&a.hidden_tags, &b.hidden_tags],
            &parts(self),
            a.tags.ms.max(b.tags.ms),
            [a.splits.ms, b.splits.ms],
        );
    }

    fn snapshot_deletion(&self) -> Option<i64> {
        self.advanzia_hold_ms
            .checked_neg()
            .filter(|stamp| *stamp > 0)
    }

    fn permanent_deletion(&self) -> Option<i64> {
        self.deleted_ms
            .filter(|&stamp| Some(stamp) != self.snapshot_deletion())
    }

    /// Joins `o` into `self`; the same result in either order. Splits of two
    /// bookings whose amount is not a synced unit are left alone: whether an
    /// allocation fits the amount stored on its own row decides its candidacy,
    /// so the caller resolves them against that amount (#1471) instead of
    /// ranking the two stamps only.
    fn merge(&mut self, o: &BookingFields) {
        let own_amount = self.manual_amount;
        // the date of a manual booking has its own stamp: neither a text edit nor an amount
        // or split edit of a peer can replace a newer date with a stale one
        self.manual_dates.merge(&o.manual_dates);
        // amount and parts of a manual booking stay one unit (`splits.ms`)
        if self.manual_amount.is_some() && o.manual_amount.is_some() {
            let mut unit = Stamped::new(
                (self.manual_amount, self.splits.value.clone()),
                self.splits.ms,
            );
            let other_unit = Stamped::new((o.manual_amount, o.splits.value.clone()), o.splits.ms);
            unit.merge(&other_unit);
            (self.manual_amount, self.splits.value) = unit.value;
            self.splits.ms = unit.ms;
        } else if self.manual_amount.is_some() || o.manual_amount.is_some() {
            // one manual booking and one statement booking: the parts rank by stamp alone;
            // the caller checks them against the amount the booking keeps
            self.splits.merge(&o.splits);
        }
        // Rules can match amounts, so a rule result belongs to the amount it was found for: the
        // one of the amount that lost is no candidate, however it is stamped.
        if own_amount.is_some() && o.manual_amount.is_some() && own_amount != o.manual_amount {
            let mut other = o.edits.clone();
            let (won, lost) = if self.manual_amount == own_amount {
                (&self.edits, &mut other)
            } else {
                (&o.edits, &mut self.edits)
            };
            if Category::by_rule(&lost.cat.value) {
                lost.cat.clone_from(&won.cat);
            }
            self.edits.merge(&other);
        } else {
            self.edits.merge(&o.edits);
        }
        // the tag set as a whole; equal stamps: the larger set by value. The caller merges
        // the tags of a split booking per part, once its parts are settled (`merge_part_tags`)
        self.tags.merge(&o.tags);
        // A bank snapshot can supersede a previous snapshot, never a permanent deletion.
        // A booking step 65 brought back on any device outranks the deletions a
        // vault held before step 65 (possibly step 50's); one made since always
        // wins (#2404).
        let deletion = |f: &Self, before: bool| {
            f.permanent_deletion()
                .filter(|_| (f.restored_ms < 0) == before)
        };
        let made_since = deletion(self, false).max(deletion(o, false));
        let restored = self.restored_ms.max(o.restored_ms).max(0);
        let permanent = if made_since.is_some() || restored > 0 {
            made_since
        } else {
            deletion(self, true).max(deletion(o, true))
        };
        self.restored_ms = if permanent.is_some() && made_since.is_none() {
            -1
        } else {
            restored
        };
        let rank = |stamp: i64| (stamp.unsigned_abs(), stamp > 0);
        if permanent.is_some() {
            self.advanzia_hold_ms = 0;
        } else if rank(o.advanzia_hold_ms) > rank(self.advanzia_hold_ms) {
            self.advanzia_hold_ms = o.advanzia_hold_ms;
        }
        self.deleted_ms = permanent.or_else(|| self.snapshot_deletion());
    }
}

/// transaction id -> its split lines in user order, categories as uuids, and the own
/// tag stamps of its parts.
fn load_splits(
    conn: &Connection,
    schema: &str,
    uuid_of: impl Fn(Option<i64>) -> Option<String>,
) -> CoreResult<HashMap<i64, (Vec<SplitLine>, PartStamps)>> {
    let mut out: HashMap<i64, (Vec<SplitLine>, PartStamps)> = HashMap::new();
    for (t, parts) in crate::planning::parts::load(conn, schema, crate::planning::parts::Of::All)? {
        let (lines, stamps) = out.entry(t).or_default();
        for p in parts {
            if let Some(ms) = p.tags_ms {
                stamps.insert(p.uuid.clone(), ms);
            }
            lines.push((p.uuid, uuid_of(p.category_id), p.amount_cents, p.note));
        }
    }
    Ok(out)
}

/// One row of `other.transactions`.
struct OtherBooking {
    id: i64,
    account_id: i64,
    external_id: String,
    import_fp: String,
    /// `import_fp`, or one computed from the booking (see `match_fingerprint`)
    match_fp: String,
    /// booking_date .. salary_flag, copied as they are into a new row
    rest: Vec<rusqlite::types::Value>,
    /// end_to_end_id, mandate_id, creditor_id, item_refs
    sepa_refs: Vec<rusqlite::types::Value>,
    fields: BookingFields,
    /// (amount_cents, amount_ms): corrected imported order/refund amounts
    /// carry a stamp; ordinary bank amounts keep 0 (#337).
    amount: (i64, i64),
}

// includes soft-deleted rows: deleted bookings travel as tombstones
fn other_bookings_sql() -> String {
    format!("SELECT id, account_id, external_id, import_fp,
        booking_date, value_date, amount_cents, currency, counterparty_iban, booking_text,
        imported_unix, purpose_code, gvc, salary_flag,
        category_id, category_source, rule_id, category_ms, note, note_ms, checked, checked_ms,
        counterparty, purpose, text_ms, splits_ms, deleted_ms,
        end_to_end_id, mandate_id, creditor_id, item_refs, tags_ms,
        external_id LIKE 'manual-%' AND EXISTS(SELECT 1 FROM other.accounts a WHERE a.id=transactions.account_id AND a.connection_id IS NULL AND {offline_kind}),
        date_ms, amount_ms, advanzia_hold_ms, restored_ms
     FROM other.transactions ORDER BY account_id, external_id",
    offline_kind = crate::offline::OFFLINE_KIND_SQL,
)
}

/// The id both sides keep for one booking known under two ids: the bank's
/// (not a MoneyMoney `mm-` id), else the smaller. A card hold „Abrufweg
/// umstellen“ dropped keeps its freed id (`switch-stale-<id>:pending-hold-…`):
/// taking the hold's own id back would leave it deleted, and the bank's open
/// hold, reported again after switching back, would stay deleted (#1134).
fn canonical_external_id<'a>(a: &'a str, b: &'a str) -> &'a str {
    let freed_hold = |s: &str| s.starts_with("switch-stale-") && s.contains(":pending-hold-");
    match (freed_hold(a), freed_hold(b)) {
        (true, false) => return a,
        (false, true) => return b,
        _ => {}
    }
    match (a.starts_with("mm-"), b.starts_with("mm-")) {
        (true, false) => b,
        (false, true) => a,
        _ => a.min(b),
    }
}

/// A card hold of the bank in any of its forms: open or settled
/// (`pending-hold-…`), dropped by „Abrufweg umstellen“
/// (`switch-stale-<id>:pending-hold-…`) or marked by an older switch
/// (`mm-switch-pending-hold-…`). The fingerprint pairs card holds only with
/// card holds: a hold (often deleted) has the date, amount and text of its
/// payment, and pairing it with the posted booking would delete the booking
/// (#1134). Transfer bookings of the app (`pending-<e2e>`, marked
/// `mm-switch-pending-<e2e>`) pair as before, both forms of one transfer alike.
pub(super) fn is_hold_id(ext: &str) -> bool {
    ext.starts_with("pending-hold-")
        || crate::connectors::advanzia::is_advanzia_hold(ext)
        || ext.starts_with("mm-switch-pending-hold-")
        || (ext.starts_with("switch-stale-") && ext.contains(":pending-hold-"))
}

fn has_advanzia_bank_id(external_id: &str) -> bool {
    external_id.starts_with("advanzia-post-")
        || crate::connectors::advanzia::is_advanzia_hold(external_id)
}

/// Merges `other.transactions` and their splits: bookings are matched by
/// account + external id (else import fingerprint), new ones are inserted
/// with their stamps and deletion, existing ones take the newest edit per
/// field. Afterwards nothing points at a deleted category. Never runs rules
/// and never stamps anything itself.
/// The fingerprint a booking is paired by when the two sides know it under
/// different ids: the stored one (MoneyMoney import, „Abrufweg umstellen“),
/// else computed the same way from the booking. So a booking fetched over
/// the bank's API on one device pairs with the same booking another device
/// fetched via FinTS after switching (#537).
pub(super) fn match_fingerprint(
    stored: String,
    date: &str,
    cents: i64,
    iban: &str,
    name: &str,
    purpose: &str,
) -> String {
    if !stored.is_empty() {
        return stored;
    }
    crate::importers::moneymoney_import::fingerprint(date, cents, iban, name, purpose)
}

pub(crate) fn merge_bookings(
    conn: &Connection,
    acc_map: &HashMap<i64, i64>,
    cat_map: &HashMap<i64, i64>,
    rule_map: &HashMap<i64, i64>,
    stats: &mut crate::vault::MergeStats,
) -> CoreResult<HashMap<i64, i64>> {
    // live local categories: id <-> uuid
    let live_cats: Vec<(i64, String)> = conn
        .prepare("SELECT id, uuid FROM categories WHERE deleted_ms IS NULL AND uuid IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let uuid_of_id: HashMap<i64, String> = live_cats.iter().cloned().collect();
    let id_of_uuid: HashMap<String, i64> = live_cats.into_iter().map(|(i, u)| (u, i)).collect();
    let local_uuid = |c: Option<i64>| c.and_then(|c| uuid_of_id.get(&c).cloned());
    let other_uuid = |c: Option<i64>| c.and_then(|c| local_uuid(cat_map.get(&c).copied()));
    let cat_id = |u: &Option<String>| u.as_ref().and_then(|u| id_of_uuid.get(u).copied());
    // live local rules: id <-> uuid
    let live_rules: Vec<(i64, String)> = conn
        .prepare("SELECT id, uuid FROM rules WHERE deleted_ms IS NULL AND uuid IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let rule_uuid_of_id: HashMap<i64, String> = live_rules.iter().cloned().collect();
    let rule_ids: HashMap<String, i64> = live_rules.into_iter().map(|(i, u)| (u, i)).collect();
    let local_rule = |r: Option<i64>| r.and_then(|r| rule_uuid_of_id.get(&r).cloned());
    let other_rule = |r: Option<i64>| r.and_then(|r| local_rule(rule_map.get(&r).copied()));

    // tags: merged before the bookings, as uuids of live local tags
    let tag_ids = crate::tags::merge::TagIds::load(conn)?;
    let mut local_tags = tag_ids.sets(conn, "main")?;
    let mut other_tags = tag_ids.sets(conn, "other")?;
    let mut local_hidden = tag_ids.hidden(conn, "main")?;
    let mut other_hidden = tag_ids.hidden(conn, "other")?;

    // local bookings, deleted ones included
    let mut local_splits = load_splits(conn, "main", local_uuid)?;
    let mut by_key: HashMap<(i64, String), i64> = HashMap::new();
    // (account, import_fp) -> (external_id, id) of local fingerprinted rows
    let mut fp_rows: Vec<((i64, String, bool), (String, i64))> = Vec::new();
    let mut local: HashMap<i64, BookingFields> = HashMap::new();
    let mut local_amounts: HashMap<i64, (i64, i64)> = HashMap::new();
    // refund ids carry the amount as their last segment (#337): the same
    // captured row under a rising cumulative value — match by the prefix
    let mut refund_keys: HashMap<(i64, String), i64> = HashMap::new();
    let mut id_map = HashMap::new();
    let mut pending_splits = HashMap::new();
    {
        let mut st = conn.prepare(&format!(
            // includes soft-deleted rows
            "SELECT id, account_id, external_id, import_fp, category_id, category_source,
                    category_ms, note, note_ms, checked, checked_ms, counterparty, purpose,
                    text_ms, splits_ms, deleted_ms, booking_date, amount_cents, counterparty_iban,
                    tags_ms, external_id LIKE 'manual-%' AND EXISTS(SELECT 1 FROM main.accounts a WHERE a.id=transactions.account_id AND a.connection_id IS NULL AND {offline_kind}), value_date, date_ms, amount_ms, advanzia_hold_ms, restored_ms, rule_id
             FROM main.transactions ORDER BY id",
            offline_kind = crate::offline::OFFLINE_KIND_SQL,
        ))?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let (splits, part_tags_ms) = local_splits.remove(&id).unwrap_or_default();
            local_amounts.insert(id, (r.get(17)?, r.get(23)?));
            let acc: i64 = r.get(1)?;
            let ext: String = r.get(2)?;
            by_key.insert((acc, ext.clone()), id);
            if ext.starts_with("amazon-refund:")
                && let Some((prefix, _)) = ext.rsplit_once(':')
            {
                refund_keys.insert((acc, format!("{prefix}:")), id);
            }
            // Mirrored loan payments match by source links, not by similar payment text.
            if !crate::offline::loan_payments::is_payment_key(&ext) {
                let fp = match_fingerprint(
                    r.get(3)?,
                    &r.get::<_, String>(16)?,
                    r.get(17)?,
                    &r.get::<_, String>(18)?,
                    &r.get::<_, String>(11)?,
                    &r.get::<_, String>(12)?,
                );
                fp_rows.push(((acc, fp, is_hold_id(&ext)), (ext, id)));
            }
            local.insert(
                id,
                BookingFields {
                    edits: BookingEdits {
                        cat: Stamped::new(
                            Category::new(
                                &r.get::<_, String>(5)?,
                                local_uuid(r.get(4)?),
                                local_rule(r.get(26)?),
                            ),
                            r.get(6)?,
                        ),
                        note: Stamped::new(r.get(7)?, r.get(8)?),
                        checked: Stamped::new(r.get(9)?, r.get(10)?),
                        text: Stamped::new((r.get(11)?, r.get(12)?), r.get(13)?),
                    },
                    splits: Stamped::new(splits, r.get(14)?),
                    manual_amount: r.get::<_, bool>(20)?.then(|| r.get(17)).transpose()?,
                    manual_dates: Stamped::new(
                        r.get::<_, bool>(20)?
                            .then(|| Ok::<_, rusqlite::Error>((r.get(16)?, r.get(21)?)))
                            .transpose()?,
                        r.get(22)?,
                    ),
                    tags: Stamped::new(local_tags.remove(&id).unwrap_or_default(), r.get(19)?),
                    part_tags_ms,
                    hidden_tags: local_hidden.remove(&id).unwrap_or_default(),
                    deleted_ms: r.get(15)?,
                    advanzia_hold_ms: r.get(24)?,
                    restored_ms: r.get(25)?,
                },
            );
        }
    }

    let mut other_splits = load_splits(conn, "other", other_uuid)?;
    let others: Vec<OtherBooking> = conn
        .prepare(&other_bookings_sql())?
        .query_map([], |r| {
            Ok(OtherBooking {
                id: r.get(0)?,
                account_id: r.get(1)?,
                external_id: r.get(2)?,
                import_fp: r.get(3)?,
                match_fp: match_fingerprint(
                    r.get(3)?,
                    &r.get::<_, String>(4)?,
                    r.get(6)?,
                    &r.get::<_, String>(8)?,
                    &r.get::<_, String>(22)?,
                    &r.get::<_, String>(23)?,
                ),
                rest: (4..14).map(|i| r.get(i)).collect::<Result<_, _>>()?,
                sepa_refs: (27..31).map(|i| r.get(i)).collect::<Result<_, _>>()?,
                fields: BookingFields {
                    edits: BookingEdits {
                        cat: Stamped::new(
                            Category::new(
                                &r.get::<_, String>(15)?,
                                other_uuid(r.get(14)?),
                                other_rule(r.get(16)?),
                            ),
                            r.get(17)?,
                        ),
                        note: Stamped::new(r.get(18)?, r.get(19)?),
                        checked: Stamped::new(r.get(20)?, r.get(21)?),
                        text: Stamped::new((r.get(22)?, r.get(23)?), r.get(24)?),
                    },
                    splits: Stamped::new(Vec::new(), r.get(25)?),
                    manual_amount: r.get::<_, bool>(32)?.then(|| r.get(6)).transpose()?,
                    manual_dates: Stamped::new(
                        r.get::<_, bool>(32)?
                            .then(|| Ok::<_, rusqlite::Error>((r.get(4)?, r.get(5)?)))
                            .transpose()?,
                        r.get(33)?,
                    ),
                    tags: Stamped::new(Vec::new(), r.get(31)?),
                    part_tags_ms: PartStamps::new(),
                    hidden_tags: EntryTags::new(),
                    deleted_ms: r.get(26)?,
                    advanzia_hold_ms: r.get(35)?,
                    restored_ms: r.get(36)?,
                },
                amount: (r.get(6)?, r.get(34)?),
            })
        })?
        .collect::<Result<_, _>>()?;

    // The fingerprint stands in for the external id where the two sides gave
    // one booking different ids (MoneyMoney import here, bank fetch there):
    // only local rows whose key the other side lacks take part. It is a
    // multiset (two identical coffees share one), so the unmatched rows of a
    // fingerprint are paired in external-id order, the i-th local with the
    // i-th incoming, each used once; leftovers are inserted. The pairing
    // ignores deletions (the pair stays deleted if either side deleted it):
    // pairing by status first would let the merge order decide which rows
    // pair, because a merged pair's status changes between the two merges.
    // Both sides then keep one id for the pair (`canonical_external_id`), so
    // the next merge matches it by key. Holds pair only with holds (`is_hold_id`).
    let other_keys: HashSet<(i64, &str)> = others
        .iter()
        .filter_map(|o| Some((*acc_map.get(&o.account_id)?, o.external_id.as_str())))
        .collect();
    let mut by_fp: HashMap<(i64, String, bool), Vec<(String, i64)>> = HashMap::new();
    for (k, (ext, id)) in fp_rows {
        if !other_keys.contains(&(k.0, ext.as_str())) {
            by_fp.entry(k).or_default().push((ext, id));
        }
    }
    drop(other_keys);
    for bucket in by_fp.values_mut() {
        bucket.sort();
    }

    // A booking deleted together with its account (its `deleted_ms` is the
    // account's) follows the merged account: deleted with it, back when the
    // account was added again after that deletion. Only individual deletions
    // join as such, so an older cascade tombstone on the other side never
    // deletes the bookings of a revived account again.
    let deletions = |schema: &str| -> CoreResult<HashMap<i64, Option<i64>>> {
        Ok(conn
            // includes soft-deleted rows
            .prepare(&format!("SELECT id, deleted_ms FROM {schema}.accounts"))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?)
    };
    let local_acc_deleted = deletions("main")?;
    let other_acc_deleted = deletions("other")?;
    let individual = |d: Option<i64>, account: Option<i64>| d.filter(|_| d != account);

    for mut o in others {
        let Some(&acc) = acc_map.get(&o.account_id) else {
            continue;
        };
        let acc_deleted = local_acc_deleted.get(&acc).copied().flatten();
        o.fields.deleted_ms = individual(
            o.fields.deleted_ms,
            other_acc_deleted.get(&o.account_id).copied().flatten(),
        );
        (o.fields.splits.value, o.fields.part_tags_ms) =
            other_splits.remove(&o.id).unwrap_or_default();
        o.fields.tags.value = other_tags.remove(&o.id).unwrap_or_default();
        o.fields.hidden_tags = other_hidden.remove(&o.id).unwrap_or_default();
        let refund_prefix = || {
            o.external_id
                .starts_with("amazon-refund:")
                .then(|| o.external_id.rsplit_once(':').map(|(p, _)| format!("{p}:")))
                .flatten()
        };
        // A generated reversal id names one booking of its direction on both
        // devices: if the directions disagree, this is not the same booking
        // (align_reversal_ids resolves the misalignment before we get here).
        let existing = match by_key.get(&(acc, o.external_id.clone())) {
            Some(&id)
                if !o.external_id.contains('\u{1f}')
                    || (local_amounts[&id].0 < 0) == (o.amount.0 < 0) =>
            {
                Some((id, false))
            }
            Some(_) => None,
            None if crate::offline::loan_payments::is_payment_key(&o.external_id) => None,
            None => match refund_prefix().and_then(|p| refund_keys.get(&(acc, p))) {
                // the amount-free identity of the same cumulative refund
                Some(&id) => Some((id, true)),
                None => match by_fp.get_mut(&(acc, o.match_fp.clone(), is_hold_id(&o.external_id)))
                {
                    Some(bucket) => bucket
                        .iter()
                        .position(|(ext, _)| {
                            // Different bank IDs can be two real Advanzia payments,
                            // even when separate devices have only seen one each.
                            !has_advanzia_bank_id(ext) || !has_advanzia_bank_id(&o.external_id)
                        })
                        .map(|i| {
                            let (ext, id) = bucket.remove(i);
                            let key = canonical_external_id(&ext, &o.external_id).to_string();
                            let renamed = key != ext;
                            if renamed {
                                conn.execute(
                                    "UPDATE transactions SET external_id = ?2 WHERE id = ?1",
                                    params![id, key],
                                )?;
                                by_key.remove(&(acc, ext));
                                by_key.insert((acc, key), id);
                            }
                            Ok::<_, rusqlite::Error>((id, renamed))
                        })
                        .transpose()?,
                    None => None,
                },
            },
        };
        match existing {
            Some((id, renamed)) => {
                // Only explicitly corrected amounts carry a stamp (#337): the
                // newer (amount_ms, amount) wins; unstamped bank amounts keep
                // the existing immutable contract.
                let previous = local_amounts[&id];
                let amount_changed =
                    o.amount.1 > 0 && (o.amount.1, o.amount.0) > (previous.1, previous.0);
                if amount_changed {
                    conn.execute(
                        "UPDATE transactions SET amount_cents=?2, amount_ms=?3 WHERE id=?1",
                        params![id, o.amount.0, o.amount.1],
                    )?;
                    local_amounts.insert(id, o.amount);
                }
                id_map.insert(o.id, id);
                let old = local[&id].clone();
                let mut m = old.clone();
                m.deleted_ms = individual(m.deleted_ms, acc_deleted);
                m.merge(&o.fields);
                // a date edit belongs to a manual booking: dates merge by revision only when both
                // sides are manual; a statement booking on either side keeps the stored dates
                // (CodeRabbit #1852: also when the incoming row is the statement). Of two
                // statement bookings the later of the bank's days wins (#4051), not the one given
                // last: if the bank moves a booking back, a device that has not fetched since
                // brings the later day again. That can hide an equal refund, but adds no booking.
                // The stamp of a date edited while the account was offline is no such day.
                if old.manual_dates.value.is_none() || o.fields.manual_dates.value.is_none() {
                    m.manual_dates = old.manual_dates.clone();
                }
                if old.manual_dates.value.is_none() && o.fields.manual_dates.value.is_none() {
                    let day = |f: &BookingFields| crate::dates::bank_day_ms(f.manual_dates.ms);
                    m.manual_dates.ms =
                        day(&old).max(day(&o.fields)).unwrap_or(old.manual_dates.ms);
                }
                // Two bookings whose amount is not a synced unit (manual bookings rank
                // their parts above). An allocation must sum to the amount STORED on its
                // own row (#1471): one that does not is no candidate — it
                // neither outranks a fitting allocation of the other side
                // nor acts as an explicit clear, and its stamp must not
                // become a synthetic clear outranking a later fitting
                // allocation. Fitting allocations and explicit clears rank
                // by stamp as before; a clear born from a rejection
                // carries no clock at all — only a real clear or a real
                // edit stamps one.
                if old.manual_amount.is_none() && o.fields.manual_amount.is_none() {
                    let amount = local_amounts[&id].0;
                    let fits = |s: &[SplitLine]| {
                        s.is_empty() || s.iter().map(|sp| sp.2).sum::<i64>() == amount
                    };
                    match (fits(&old.splits.value), fits(&o.fields.splits.value)) {
                        (true, true) => m.splits.merge(&o.fields.splits),
                        // the other side's allocation does not sum to the amount this
                        // booking keeps (another unstamped amount, an obsolete allocation):
                        // the local state stays, stamp included
                        (true, false) => {}
                        // the local allocation is obsolete: the other side's state
                        // wins with its own stamp — a fitting allocation, or the
                        // explicit clear as it was made
                        (false, true) => {
                            m.splits = o.fields.splits.clone();
                        }
                        // nothing fits the stored amount: clear without a clock of
                        // its own (0) — a rejection must not outrank a fitting
                        // allocation that an offline peer stamped before the correction
                        (false, false) => {
                            m.splits.value.clear();
                            m.splits.ms = 0;
                        }
                    }
                }
                // checked against the amount this booking keeps; a 0-€ booking exists only
                // through its parts, so an empty vector does not apply to it — unless a
                // stamped correction has just moved the amount to 0: the parts were dropped
                // with that correction and summed to the previous amount (#1471)
                let kept_amount = m.manual_amount.unwrap_or(local_amounts[&id].0);
                if (!m.splits.value.is_empty()
                    && m.splits
                        .value
                        .iter()
                        .try_fold(0i128, |sum, p| sum.checked_add(i128::from(p.2)))
                        != Some(i128::from(kept_amount)))
                    || (m.splits.value.is_empty()
                        && !old.splits.value.is_empty()
                        && kept_amount == 0
                        && !amount_changed)
                {
                    m.splits = old.splits.clone();
                    m.manual_amount = old.manual_amount;
                }
                m.merge_split_tags(&old, &o.fields);
                m.deleted_ms = m.deleted_ms.or(acc_deleted);
                // derived balances count live bookings only (#1471): apply
                // the booking's live contribution after the merge minus its
                // live contribution before — a deleted booking contributes
                // nothing, whatever its amount says
                if amount_changed {
                    let before = if old.deleted_ms.is_none() {
                        previous.0
                    } else {
                        0
                    };
                    let after = if m.deleted_ms.is_none() {
                        o.amount.0
                    } else {
                        0
                    };
                    if after != before {
                        conn.execute(
                            "UPDATE accounts SET balance_cents = balance_cents + ?2
                              WHERE id = ?1 AND balance_derived = 1",
                            params![acc, after - before],
                        )?;
                    }
                }
                if m == old {
                    if renamed || amount_changed {
                        stats.bookings_updated += 1;
                    }
                    continue;
                }
                if m.splits.value != old.splits.value {
                    pending_splits.insert(id, m.splits.value.clone());
                }
                write_diff(conn, id, &old, &m, &cat_id, &rule_ids, &tag_ids)?;
                if let Some(amount) = m.manual_amount {
                    local_amounts.get_mut(&id).unwrap().0 = amount;
                }
                local.insert(id, m);
                stats.bookings_updated += 1;
            }
            None => {
                o.fields.deleted_ms = o
                    .fields
                    .deleted_ms
                    .or_else(|| o.fields.snapshot_deletion())
                    .or(acc_deleted);
                let f = &o.fields;
                let (cat, source, rule) =
                    assignment(&f.edits.cat.value, &cat_id, &rule_ids).columns();
                let mut p: Vec<rusqlite::types::Value> = vec![
                    acc.into(),
                    o.external_id.clone().into(),
                    o.import_fp.clone().into(),
                ];
                p.extend(o.rest.iter().cloned());
                p.extend([
                    cat.into(),
                    source.to_string().into(),
                    rule.into(),
                    f.edits.cat.ms.into(),
                    f.edits.note.value.clone().into(),
                    f.edits.note.ms.into(),
                    f.edits.checked.value.into(),
                    f.edits.checked.ms.into(),
                    f.edits.text.value.0.clone().into(),
                    f.edits.text.value.1.clone().into(),
                    f.edits.text.ms.into(),
                    f.splits.ms.into(),
                    f.deleted_ms.into(),
                ]);
                p.extend(o.sepa_refs.iter().cloned());
                p.push(f.tags.ms.into());
                p.push(f.manual_dates.ms.into());
                p.push(o.amount.1.into());
                p.push(f.advanzia_hold_ms.into());
                p.push(f.restored_ms.into());
                conn.execute(
                    "INSERT INTO transactions(account_id, external_id, import_fp,
                        booking_date, value_date, amount_cents, currency, counterparty_iban, booking_text,
                        imported_unix, purpose_code, gvc, salary_flag,
                        category_id, category_source, rule_id, category_ms, note, note_ms, checked, checked_ms,
                        counterparty, purpose, text_ms, splits_ms, deleted_ms,
                        end_to_end_id, mandate_id, creditor_id, item_refs, tags_ms, date_ms, amount_ms, advanzia_hold_ms,
                        restored_ms)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31,?32,?33,?34,?35)",
                    rusqlite::params_from_iter(p),
                )?;
                let id = conn.last_insert_rowid();
                id_map.insert(o.id, id);
                if !f.splits.value.is_empty() {
                    pending_splits.insert(id, f.splits.value.clone());
                }
                if !f.tags.value.is_empty() {
                    tag_ids.write(conn, id, &f.tags.value)?;
                }
                if !f.hidden_tags.is_empty() {
                    write_hidden(conn, id, &f.hidden_tags)?;
                }
                by_key.insert((acc, o.external_id), id);
                local_amounts.insert(id, o.amount);
                local.insert(id, o.fields);
                if local[&id].deleted_ms.is_none() {
                    stats.bookings_added += 1;
                }
            }
        }
    }

    // no vector changed: the stored UUIDs are unique already (unique index)
    let live: HashSet<i64> = if pending_splits.is_empty() {
        HashSet::new()
    } else {
        conn.prepare("SELECT t.id FROM transactions t JOIN accounts a ON a.id=t.account_id WHERE t.deleted_ms IS NULL AND a.deleted_ms IS NULL")?
            .query_map([],|r|r.get(0))?.collect::<Result<_,_>>()?
    };
    let mut owners: HashMap<String, Vec<(i64, usize)>> = HashMap::new();
    let mut keys = HashMap::new();
    for (&id, fields) in local.iter().filter(|_| !pending_splits.is_empty()) {
        for (position, line) in fields.splits.value.iter().enumerate() {
            owners
                .entry(line.0.clone())
                .or_default()
                .push((id, position));
        }
    }
    let mut reserved: HashSet<String> = owners.keys().cloned().collect();
    let mut collisions: Vec<_> = owners
        .iter()
        .filter(|(_, entries)| entries.len() > 1)
        .collect();
    collisions.sort_unstable_by_key(|(uuid, _)| *uuid);
    for (_, entries) in collisions {
        for &(id, _) in entries {
            keys.insert(id, super::booking_key(conn, id)?);
        }
        let &(winner, _) = entries
            .iter()
            .max_by(|&&(a, ap), &&(b, bp)| {
                live.contains(&a).cmp(&live.contains(&b)).then_with(|| {
                    if !live.contains(&a) {
                        return keys[&b].cmp(&keys[&a]);
                    }
                    let (af, bf) = (&local[&a], &local[&b]);
                    let (pa, pb) = (&af.splits.value[ap], &bf.splits.value[bp]);
                    (af.splits.ms, &pa.1, pa.2, &pa.3, &keys[&a]).cmp(&(
                        bf.splits.ms,
                        &pb.1,
                        pb.2,
                        &pb.3,
                        &keys[&b],
                    ))
                })
            })
            .unwrap();
        let mut losers: Vec<_> = entries
            .iter()
            .copied()
            .filter(|(id, _)| *id != winner)
            .collect();
        losers.sort_unstable_by(|(a, ap), (b, bp)| (&keys[a], ap).cmp(&(&keys[b], bp)));
        let mut repaired_ids: Vec<i64> = Vec::new();
        for (id, position) in losers {
            let fields = local.get_mut(&id).unwrap();
            // seeded by the booking key and the part's own colliding UUID (not its position): the
            // same inputs give the same replacement on every device, also after a reorder
            let old = fields.splits.value[position].0.clone();
            let seed = format!("split-owner|{}|{old}", keys[&id]);
            fields.splits.value[position].0 = (0u64..)
                .find_map(|attempt| {
                    let key = if attempt == 0 {
                        seed.clone()
                    } else {
                        format!("{seed}|{attempt}")
                    };
                    let uuid = uuid::Uuid::new_v5(&super::NAMESPACE, key.as_bytes()).to_string();
                    reserved.insert(uuid.clone()).then_some(uuid)
                })
                .unwrap();
            // the part's tags follow its new identity (#2773); the tags are written above
            crate::tags::rename_part(conn, id, &old, &fields.splits.value[position].0)?;
            if let Some(ms) = fields.part_tags_ms.remove(&old) {
                let uuid = fields.splits.value[position].0.clone();
                fields.part_tags_ms.insert(uuid, ms);
            }
            if !repaired_ids.contains(&id) {
                repaired_ids.push(id);
            }
        }
        for id in repaired_ids {
            pending_splits.insert(id, local[&id].splits.value.clone());
        }
    }

    for id in pending_splits.keys() {
        conn.execute(
            "DELETE FROM transaction_splits WHERE transaction_id=?1",
            [id],
        )?;
    }
    for (id, lines) in pending_splits {
        insert_splits(conn, id, &lines, &local[&id].part_tags_ms, &cat_id)?;
    }
    // a safety net: `merge_split_tags` left links only on the parts that stayed (#2773)
    crate::tags::normalize_part_tags(conn, None)?;

    // nothing points at a deleted category (derived, no stamps)
    clear_categories(
        conn,
        "category_id IN (SELECT id FROM categories WHERE deleted_ms IS NOT NULL)",
        [],
    )?;
    conn.execute(
        "UPDATE transaction_splits SET category_id = NULL
         WHERE category_id IN (SELECT id FROM categories WHERE deleted_ms IS NOT NULL)",
        [],
    )?;
    Ok(id_map)
}

/// The category `cat` stands for in this vault.
fn assignment(
    cat: &Option<Category>,
    cat_id: &impl Fn(&Option<String>) -> Option<i64>,
    rule_ids: &HashMap<String, i64>,
) -> Assignment {
    let (uuid, rule) = cat.clone().map(|c| (c.uuid, c.rule)).unzip();
    let rule = rule.flatten().and_then(|r| rule_ids.get(&r).copied());
    Category::assignment(cat, cat_id(&uuid), rule)
}

fn insert_splits(
    conn: &Connection,
    id: i64,
    lines: &[SplitLine],
    part_tags_ms: &PartStamps,
    cat_id: &impl Fn(&Option<String>) -> Option<i64>,
) -> CoreResult<()> {
    for (position, (uuid, cat, amount, note)) in lines.iter().enumerate() {
        conn.execute(
            "INSERT INTO transaction_splits(transaction_id, category_id, amount_cents, note, uuid, position, tags_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                cat_id(cat),
                amount,
                note,
                uuid,
                position as i64,
                part_tags_ms.get(uuid)
            ],
        )?;
    }
    Ok(())
}

/// Writes only the fields that changed between `old` and `m` onto local booking `id`.
fn write_diff(
    conn: &Connection,
    id: i64,
    old: &BookingFields,
    m: &BookingFields,
    cat_id: &impl Fn(&Option<String>) -> Option<i64>,
    rule_ids: &HashMap<String, i64>,
    tag_ids: &crate::tags::merge::TagIds,
) -> CoreResult<()> {
    if m.manual_dates.value != old.manual_dates.value
        && let Some((date, value_date)) = &m.manual_dates.value
    {
        conn.execute(
            "UPDATE transactions SET booking_date=?2,value_date=?3 WHERE id=?1",
            params![id, date, value_date],
        )?;
    }
    if m.manual_amount != old.manual_amount {
        conn.execute(
            "UPDATE transactions SET amount_cents=?2 WHERE id=?1",
            params![id, m.manual_amount],
        )?;
    }
    if m.edits.cat != old.edits.cat {
        let category = if m.edits.cat.value == old.edits.cat.value {
            Stored::read(conn, id)?.assignment
        } else {
            assignment(&m.edits.cat.value, cat_id, rule_ids)
        };
        write_category(conn, id, category, Stamp::Exactly(m.edits.cat.ms))?;
    }
    if m.edits.note != old.edits.note {
        write_note(
            conn,
            id,
            &m.edits.note.value,
            EditStamp::Exactly(m.edits.note.ms),
        )?;
    }
    if m.edits.checked != old.edits.checked {
        write_checked(
            conn,
            id,
            m.edits.checked.value,
            EditStamp::Exactly(m.edits.checked.ms),
        )?;
    }
    if m.tags.value != old.tags.value {
        tag_ids.write(conn, id, &m.tags.value)?;
    }
    if m.hidden_tags != old.hidden_tags {
        write_hidden(conn, id, &m.hidden_tags)?;
    }
    if m.part_tags_ms != old.part_tags_ms && m.splits.value == old.splits.value {
        for (uuid, ..) in &m.splits.value {
            conn.execute(
                "UPDATE transaction_splits SET tags_ms = ?3 WHERE transaction_id = ?1 AND uuid = ?2",
                params![id, uuid, m.part_tags_ms.get(uuid)],
            )?;
        }
    }
    if m.deleted_ms.is_some() && old.deleted_ms.is_none() {
        // what a deletion does besides the stamp (see soft_delete_booking)
        conn.execute("DELETE FROM loan_links WHERE transaction_id = ?1", [id])?;
    }
    let row_changed = m.edits.text != old.edits.text
        || m.splits.ms != old.splits.ms
        || m.deleted_ms != old.deleted_ms
        || m.tags.ms != old.tags.ms
        || m.manual_dates.ms != old.manual_dates.ms
        || m.advanzia_hold_ms != old.advanzia_hold_ms
        || m.restored_ms != old.restored_ms;
    if row_changed {
        conn.execute(
            "UPDATE transactions SET counterparty = ?2, purpose = ?3, text_ms = ?4, splits_ms = ?5,
                deleted_ms = ?6, tags_ms = ?7, date_ms = ?8, advanzia_hold_ms = ?9,
                restored_ms = ?10
             WHERE id = ?1",
            params![
                id,
                m.edits.text.value.0,
                m.edits.text.value.1,
                m.edits.text.ms,
                m.splits.ms,
                m.deleted_ms,
                m.tags.ms,
                m.manual_dates.ms,
                m.advanzia_hold_ms,
                m.restored_ms
            ],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_merge::stamped::assert_semilattice;

    fn sample_edits(
        cat: Option<(&str, Option<&str>)>,
        cat_ms: i64,
        note: &str,
        note_ms: i64,
        checked: bool,
        checked_ms: i64,
        text: (&str, &str),
        text_ms: i64,
    ) -> BookingEdits {
        BookingEdits {
            cat: Stamped::new(
                cat.map(|(u, r)| Category {
                    uuid: u.into(),
                    rule: r.map(Into::into),
                }),
                cat_ms,
            ),
            note: Stamped::new(note.into(), note_ms),
            checked: Stamped::new(checked, checked_ms),
            text: Stamped::new((text.0.into(), text.1.into()), text_ms),
        }
    }

    fn base_fields(edits: BookingEdits) -> BookingFields {
        BookingFields {
            edits,
            splits: Stamped::new(Vec::new(), 0),
            manual_amount: None,
            manual_dates: Stamped::new(None, 0),
            tags: Stamped::new(Vec::new(), 0),
            part_tags_ms: PartStamps::new(),
            hidden_tags: EntryTags::new(),
            deleted_ms: None,
            advanzia_hold_ms: 0,
            restored_ms: 0,
        }
    }

    #[test]
    fn booking_edits_merge_is_a_semilattice() {
        let join = |a: &BookingEdits, b: &BookingEdits| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let a = sample_edits(
            Some(("cat-b", None)),
            100,
            "short",
            100,
            false,
            100,
            ("Bäcker", "Brötchen"),
            100,
        );
        let b = sample_edits(
            Some(("cat-a", Some("rule-1"))),
            100,
            "longer note",
            100,
            true,
            100,
            ("BÃ¤cker", "BrÃ¶tchen"),
            100,
        );
        let c = sample_edits(
            Some(("cat-a", None)),
            100,
            "other",
            200,
            false,
            50,
            ("Supermarkt", "Einkauf"),
            200,
        );
        assert_semilattice(&a, &b, &c, join);
        // Manual beats rule at equal stamp, smaller category UUID breaks manual-vs-manual tie
        assert_eq!(
            join(&a, &b).cat.value,
            Some(Category {
                uuid: "cat-b".into(),
                rule: None
            })
        );
        assert_eq!(
            join(&a, &c).cat.value,
            Some(Category {
                uuid: "cat-a".into(),
                rule: None
            })
        );
    }

    #[test]
    fn booking_fields_deletion_and_advanzia_lifecycle_is_a_semilattice() {
        let join = |a: &BookingFields, b: &BookingFields| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let empty = sample_edits(None, 0, "", 0, false, 0, ("", ""), 0);

        // Pre-step-65 deletion vs step-65 restore vs post-step-65 deletion
        let mut a = base_fields(empty.clone());
        a.deleted_ms = Some(100);
        a.restored_ms = -1;

        let mut b = base_fields(empty.clone());
        b.restored_ms = 200;

        let mut c = base_fields(empty.clone());
        c.deleted_ms = Some(300);
        c.restored_ms = 0;

        assert_semilattice(&a, &b, &c, join);
        let merged = join(&join(&a, &b), &c);
        assert_eq!(merged.deleted_ms, Some(300));

        // Advanzia hold snapshot deletion vs newer live snapshot vs permanent deletion
        let mut h1 = base_fields(empty.clone());
        h1.advanzia_hold_ms = -150;
        h1.deleted_ms = Some(150);

        let mut h2 = base_fields(empty.clone());
        h2.advanzia_hold_ms = 200;

        let mut h3 = base_fields(empty);
        h3.deleted_ms = Some(120);

        assert_semilattice(&h1, &h2, &h3, join);
        // Permanent deletion always outranks Advanzia hold snapshots
        let merged_h = join(&join(&h1, &h2), &h3);
        assert_eq!(merged_h.deleted_ms, Some(120));
        assert_eq!(merged_h.advanzia_hold_ms, 0);
    }
}
