//! Vault merge for mandates and creditor IDs (iCloud peer snapshot, #143).
//!
//! A mandate is identified by creditor account + reference. The newest edit
//! (`updated_ms`) of a mandate wins as a whole; the due date of the last
//! collection is the later of both sides, so a collection made on one device
//! is never taken back (a collection does not touch `updated_ms`, so it never
//! overrides someone else's edit). A mandate switched off with a collection the newer edit did not know
//! stays off (`stays_off`). A deleted mandate leaves a mark in `mandate_deletions`
//! and stays deleted unless it was edited again after that; it then comes back with the
//! collection the mark remembers, so a used one-off mandate stays used. One entered again after
//! the deletion (`created_ms`) starts without it. Creditor IDs: the newest value wins (a removed ID is an empty value with a stamp). Two edits after the same
//! stamp get the same one (`next_version_stamp`): then the larger content wins, and a
//! deletion or removal wins over an edit: a mandate that comes back could be collected again. Unclear collections: see `unclear`.

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

use crate::error::CoreResult;
use crate::schema::has_table;
use crate::sync_merge::stamped::{LaterDate, Stamped};

/// Account, reference, edit stamp and last collection of a mandate.
pub(super) type Key = (i64, String, i64, Option<String>);

pub(super) fn key_of(db: &Connection, id: i64) -> CoreResult<Option<Key>> {
    Ok(db
        .query_row(
            "SELECT account_id, reference, updated_ms, last_collected FROM mandates WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?)
}

/// Last collection of a deleted mandate and the stamp of that deletion: a mandate created later
/// under the same reference is another one, the collection is not its own.
pub(super) type Collected = (String, i64);

/// Remembers that the mandate was deleted and its last collection (the later values stay).
pub(super) fn mark_deleted(
    db: &Connection,
    account_id: i64,
    reference: &str,
    now_ms: i64,
    collected: Option<Collected>,
) -> CoreResult<()> {
    let (last_collected, collected_ms) = collected.unzip();
    db.execute(
        "INSERT INTO mandate_deletions(account_id, reference, deleted_ms, last_collected, collected_ms)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(account_id, reference) DO UPDATE SET deleted_ms = max(deleted_ms, ?3),
            last_collected = max(coalesce(last_collected, ?4), coalesce(?4, last_collected)),
            collected_ms = max(coalesce(collected_ms, ?5), coalesce(?5, collected_ms))",
        params![account_id, reference, now_ms, last_collected, collected_ms],
    )?;
    Ok(())
}

/// Stamp and last collection of the mandate deleted under this key.
pub(super) fn deletion(
    db: &Connection,
    account_id: i64,
    reference: &str,
) -> CoreResult<Option<(i64, Option<Collected>)>> {
    Ok(db
        .query_row(
            "SELECT deleted_ms, last_collected, collected_ms FROM mandate_deletions
             WHERE account_id = ?1 AND reference = ?2",
            params![account_id, reference],
            |r| Ok((r.get(0)?, Option::zip(r.get(1)?, r.get(2)?))),
        )
        .optional()?)
}

/// A mandate saved again under this key is no longer a deleted one.
pub(super) fn unmark_deleted(db: &Connection, account_id: i64, reference: &str) -> CoreResult<()> {
    db.execute(
        "DELETE FROM mandate_deletions WHERE account_id = ?1 AND reference = ?2",
        params![account_id, reference],
    )?;
    Ok(())
}

/// Editable fields of a mandate replaced as one unit on merge.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MandateBody {
    debtor_name: String,
    debtor_iban: String,
    debtor_bic: String,
    signed_date: String,
    scheme: String,
    one_off: i64,
    default_amount_cents: i64,
    default_purpose: String,
    note: String,
    active: i64,
}

impl MandateBody {
    /// Explicit, total, version-stable tie-break key (never Rust struct field order
    /// or SQLite `json_array` string formatting).
    #[allow(clippy::type_complexity)]
    fn tie_break_key(&self) -> (&str, &str, &str, &str, &str, i64, i64, &str, &str, i64) {
        (
            self.debtor_name.as_str(),
            self.debtor_iban.as_str(),
            self.debtor_bic.as_str(),
            self.signed_date.as_str(),
            self.scheme.as_str(),
            self.one_off,
            self.default_amount_cents,
            self.default_purpose.as_str(),
            self.note.as_str(),
            self.active,
        )
    }

    fn from_row(r: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            debtor_name: r.get(at)?,
            debtor_iban: r.get(at + 1)?,
            debtor_bic: r.get(at + 2)?,
            signed_date: r.get(at + 3)?,
            scheme: r.get(at + 4)?,
            one_off: r.get(at + 5)?,
            default_amount_cents: r.get(at + 6)?,
            default_purpose: r.get(at + 7)?,
            note: r.get(at + 8)?,
            active: r.get(at + 9)?,
        })
    }
}

/// Synced state of a live mandate: newest body (`updated_ms`, `created_ms` comes along) +
/// monotonic [`LaterDate`] for `last_collected`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SyncedMandate {
    body: Stamped<MandateBody>,
    created_ms: i64,
    last_collected: LaterDate,
}

impl SyncedMandate {
    fn merge(&mut self, other: &Self) {
        let mine = self.clone();
        self.body.merge_cmp(&other.body, |a, b| {
            a.tie_break_key().cmp(&b.tie_break_key())
        });
        let (newer, older) = if self.body == mine.body {
            (&mine, other)
        } else {
            self.created_ms = other.created_ms;
            (other, &mine)
        };
        self.last_collected.merge(&other.last_collected);
        if newer.stays_off(older) {
            // one above the edit, the same on both devices: a copy of the edit loses to it, also one that
            // learned of the collection in another way, and hardly any later edit does
            self.body.value.active = 0;
            self.body.ms += 1;
        }
    }

    /// The `older` edit switched the mandate off and knows a later collection than this newer one: that edit was made
    /// without knowing of the last collection (`FNAL`) and must not switch the mandate on again (#4435). Switching it on
    /// on purpose comes after a merge, then both know the collection. A mandate entered after the switch-off is another one.
    fn stays_off(&self, older: &Self) -> bool {
        self.body.value.active != 0
            && older.body.value.active == 0
            && older.last_collected.0 > self.last_collected.0
            && self.created_ms <= older.body.ms
    }
}

struct IncomingMandate {
    account_id: i64,
    reference: String,
    synced: SyncedMandate,
}

/// Vault merge: carries the account-level fallback lock (`collection.uncertain`) written when
/// the core could not store a mandate's `unclear_due` marker. The app stores local account row
/// IDs there, so the other side's IDs go through `acc_map`; copying them unchanged could lock
/// an unrelated account on this device. Locks are unioned, never silently cleared by a merge.
pub(crate) fn merge_collection_uncertain(
    conn: &Connection,
    acc_map: &HashMap<i64, i64>,
) -> CoreResult<()> {
    let read = |schema: &str| -> CoreResult<HashSet<i64>> {
        let value: Option<String> = conn
            .query_row(
                &format!("SELECT value FROM {schema}.settings WHERE key = 'collection.uncertain'"),
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(value
            .unwrap_or_default()
            .split(',')
            .filter_map(|id| id.trim().parse::<i64>().ok())
            .filter(|id| *id > 0)
            .collect())
    };
    let mut ids = read("main")?;
    let before = ids.len();
    for theirs in read("other")? {
        if let Some(&local) = acc_map.get(&theirs) {
            ids.insert(local);
        }
    }
    if ids.len() == before && before == 0 {
        return Ok(());
    }
    if ids.is_empty() {
        conn.execute(
            "DELETE FROM main.settings WHERE key = 'collection.uncertain'",
            [],
        )?;
    } else {
        let mut ids: Vec<i64> = ids.into_iter().collect();
        ids.sort_unstable();
        let value = ids
            .into_iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        conn.execute(
            "INSERT INTO main.settings(key, value) VALUES ('collection.uncertain', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value
             WHERE main.settings.value <> excluded.value",
            [value],
        )?;
    }
    Ok(())
}

/// Vault merge: takes over mandates, deletion marks and creditor IDs of the
/// attached `other` vault. `acc_map` maps its account ids to ours.
pub(crate) fn merge_attached(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    if !has_table(conn, "other", "mandates")? {
        return Ok(());
    }
    let rows: Vec<IncomingMandate> = {
        let mut q = conn.prepare(
            "SELECT account_id, reference, created_ms, updated_ms, last_collected,
                    debtor_name, debtor_iban, debtor_bic, signed_date, scheme,
                    one_off, default_amount_cents, default_purpose, note, active
             FROM other.mandates",
        )?;
        let it = q.query_map([], |r| {
            Ok(IncomingMandate {
                account_id: r.get(0)?,
                reference: r.get(1)?,
                synced: SyncedMandate {
                    body: Stamped::new(MandateBody::from_row(r, 5)?, r.get(3)?),
                    created_ms: r.get(2)?,
                    last_collected: LaterDate::new(r.get(4)?),
                },
            })
        })?;
        it.collect::<Result<_, _>>()?
    };
    // deletion marks first: they remove local mandates the other side deleted later
    let marks: Vec<(i64, String, i64, Option<Collected>)> = {
        let mut q = conn.prepare(
            "SELECT account_id, reference, deleted_ms, last_collected, collected_ms
             FROM other.mandate_deletions",
        )?;
        let it = q.query_map([], |r| {
            let collected = Option::zip(r.get(3)?, r.get(4)?);
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, collected))
        })?;
        it.collect::<Result<_, _>>()?
    };
    for (acc, reference, ms, collected) in marks {
        let Some(&local) = acc_map.get(&acc) else {
            continue;
        };
        let mine: Option<(i64, i64, i64, Option<String>)> = conn
            .query_row(
                "SELECT id, updated_ms, created_ms, last_collected FROM mandates
                 WHERE account_id = ?1 AND reference = ?2",
                params![local, reference],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        match mine {
            // edited after the other side deleted it: the edit wins, its collection stays known
            Some((_, updated, created, last)) if updated > ms => {
                if let Some((date, until)) = collected
                    && created < until
                {
                    conn.execute(
                        "UPDATE mandates SET last_collected = ?3
                         WHERE account_id = ?1 AND reference = ?2",
                        params![local, reference, last.max(Some(date))],
                    )?;
                }
            }
            Some((id, _, _, last)) => {
                super::unclear::keep_of(conn, id, local, &reference, ms)?;
                conn.execute(
                    "DELETE FROM mandates WHERE account_id = ?1 AND reference = ?2",
                    params![local, reference],
                )?;
                mark_deleted(conn, local, &reference, ms, collected)?;
                mark_deleted(conn, local, &reference, ms, last.map(|date| (date, ms)))?;
            }
            None => mark_deleted(conn, local, &reference, ms, collected)?,
        }
    }
    for mut r in rows {
        let Some(&local) = acc_map.get(&r.account_id) else {
            continue;
        };
        if let Some((deleted, collected)) = deletion(conn, local, &r.reference)? {
            if deleted >= r.synced.body.ms {
                // deleted here, not before the other side's last edit
                let last = r.synced.last_collected.0.map(|date| (date, deleted));
                mark_deleted(conn, local, &r.reference, deleted, last)?;
                continue;
            }
            if let Some((date, until)) = collected
                && r.synced.created_ms < until
            {
                r.synced.last_collected.merge(&LaterDate::new(Some(date)));
            }
        }
        let mine: Option<(i64, SyncedMandate)> = conn
            .query_row(
                "SELECT id, updated_ms, last_collected, created_ms,
                        debtor_name, debtor_iban, debtor_bic, signed_date, scheme,
                        one_off, default_amount_cents, default_purpose, note, active
                   FROM mandates
                  WHERE account_id = ?1 AND reference = ?2",
                params![local, r.reference],
                |q| {
                    Ok((
                        q.get(0)?,
                        SyncedMandate {
                            body: Stamped::new(MandateBody::from_row(q, 4)?, q.get(1)?),
                            created_ms: q.get(3)?,
                            last_collected: LaterDate::new(q.get(2)?),
                        },
                    ))
                },
            )
            .optional()?;
        match mine {
            None => {
                let b = &r.synced.body.value;
                conn.execute(
                    "INSERT INTO mandates(account_id, debtor_name, debtor_iban, debtor_bic,
                        reference, signed_date, scheme, one_off, default_amount_cents,
                        default_purpose, note, active, last_collected, created_ms, updated_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    params![
                        local,
                        b.debtor_name,
                        b.debtor_iban,
                        b.debtor_bic,
                        r.reference,
                        b.signed_date,
                        b.scheme,
                        b.one_off,
                        b.default_amount_cents,
                        b.default_purpose,
                        b.note,
                        b.active,
                        r.synced.last_collected.0,
                        r.synced.created_ms,
                        r.synced.body.ms
                    ],
                )?;
                unmark_deleted(conn, local, &r.reference)?;
            }
            Some((id, old)) => {
                let mut merged = old.clone();
                merged.merge(&r.synced);
                write_diff(conn, id, &old, &merged)?;
            }
        }
    }
    if has_table(conn, "other", "creditor_ids")? {
        let ids: Vec<(i64, String, i64)> = {
            let mut q =
                conn.prepare("SELECT account_id, creditor_id, updated_ms FROM other.creditor_ids")?;
            let it = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            it.collect::<Result<_, _>>()?
        };
        for (acc, id, ms) in ids {
            let Some(&local) = acc_map.get(&acc) else {
                continue;
            };
            conn.execute(
                "INSERT INTO creditor_ids(account_id, creditor_id, updated_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT(account_id) DO UPDATE SET creditor_id = ?2, updated_ms = ?3
                 WHERE (?3, ?2 = '', ?2)
                     > (creditor_ids.updated_ms, creditor_ids.creditor_id = '', creditor_ids.creditor_id)",
                params![local, id, ms],
            )?;
        }
    }
    super::unclear::merge(conn, acc_map)
}

fn write_diff(
    conn: &Connection,
    id: i64,
    old: &SyncedMandate,
    merged: &SyncedMandate,
) -> CoreResult<()> {
    if merged == old {
        return Ok(());
    }
    if merged.body != old.body {
        let b = &merged.body.value;
        conn.execute(
            "UPDATE mandates SET debtor_name=?2, debtor_iban=?3, debtor_bic=?4,
                signed_date=?5, scheme=?6, one_off=?7, default_amount_cents=?8,
                default_purpose=?9, note=?10, active=?11, last_collected=?12,
                updated_ms=?13, created_ms=?14 WHERE id = ?1",
            params![
                id,
                b.debtor_name,
                b.debtor_iban,
                b.debtor_bic,
                b.signed_date,
                b.scheme,
                b.one_off,
                b.default_amount_cents,
                b.default_purpose,
                b.note,
                b.active,
                merged.last_collected.0,
                merged.body.ms,
                merged.created_ms
            ],
        )?;
    } else if merged.last_collected != old.last_collected {
        conn.execute(
            "UPDATE mandates SET last_collected = ?2 WHERE id = ?1",
            params![id, merged.last_collected.0],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_merge::stamped::assert_semilattice;

    fn sample(name: &str, amount: i64, updated_ms: i64, last: Option<&str>) -> SyncedMandate {
        SyncedMandate {
            body: Stamped::new(
                MandateBody {
                    debtor_name: name.into(),
                    debtor_iban: "DE89370400440532013000".into(),
                    debtor_bic: String::new(),
                    signed_date: "2026-01-01".into(),
                    scheme: "CORE".into(),
                    one_off: 0,
                    default_amount_cents: amount,
                    default_purpose: "Beitrag".into(),
                    note: String::new(),
                    active: 1,
                },
                updated_ms,
            ),
            created_ms: updated_ms - amount,
            last_collected: LaterDate::new(last.map(Into::into)),
        }
    }

    #[test]
    fn synced_mandate_merge_is_a_semilattice() {
        let join = |a: &SyncedMandate, b: &SyncedMandate| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let a = sample("Alice", 1000, 100, Some("2026-02-01"));
        let b = sample("Bob", 2000, 100, None);
        let c = sample("Clara", 1500, 200, Some("2026-03-15"));
        assert_semilattice(&a, &b, &c, join);
        // Body comes from newest stamp (Clara), last_collected from monotonic LaterDate
        let ab = join(&a, &b);
        assert_eq!(ab.body.value.debtor_name, "Bob");
        assert_eq!(ab.last_collected.0.as_deref(), Some("2026-02-01"));
        let abc = join(&ab, &c);
        assert_eq!(abc.body.value.debtor_name, "Clara");
        assert_eq!(abc.created_ms, c.created_ms);
        assert_eq!(abc.last_collected.0.as_deref(), Some("2026-03-15"));
    }
}

#[cfg(test)]
mod uncertain_merge_tests {
    use super::*;

    #[test]
    fn merge_collection_uncertain_counts_no_change_when_value_is_unchanged() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             ATTACH DATABASE ':memory:' AS other;
             CREATE TABLE other.settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO other.settings(key, value) VALUES ('collection.uncertain', '1');",
        )
        .unwrap();
        let acc_map = HashMap::from([(1i64, 5i64)]);
        merge_collection_uncertain(&conn, &acc_map).unwrap();
        let first: String = conn
            .query_row(
                "SELECT value FROM main.settings WHERE key = 'collection.uncertain'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!("5", first);
        let before = conn.total_changes();
        merge_collection_uncertain(&conn, &acc_map).unwrap();
        assert_eq!(
            before,
            conn.total_changes(),
            "unchanged lock union must not touch settings"
        );
    }
}
