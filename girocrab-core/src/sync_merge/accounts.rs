//! Connection and account merge by sync key, with joined life (creation vs. deletion).

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::{key_of_connection, twins};
use crate::error::{CoreError, CoreResult};
use crate::secret::SecretJson;

/// Joins the life of a connection or account: the newest `created_ms` and
/// the newest deletion (`extra`: the deletion of its connection) count, and
/// it is deleted when that deletion is not older than the creation (a row
/// added again after a deletion stays live). The same in any merge order: a
/// deletion dropped here is older than `created_ms`, which only grows.
fn join_life(
    local: (i64, Option<i64>),
    other: (i64, Option<i64>),
    extra: Option<i64>,
) -> (i64, Option<i64>) {
    let created = local.0.max(other.0);
    let deleted = local.1.max(other.1).max(extra);
    (created, deleted.filter(|&d| d >= created))
}

/// Applies an account's changed deletion to its bookings, as
/// `soft_delete_account` / `revive_account_if_deleted` do (derived, no
/// stamps): its cascade tombstones (`deleted_ms` = the old deletion) and live
/// bookings take the new deletion; on a revive the cascade tombstones come
/// back. Individually deleted bookings keep their own stamp.
fn recascade_account(
    conn: &Connection,
    id: i64,
    old: Option<i64>,
    new: Option<i64>,
) -> CoreResult<()> {
    if old == new {
        return Ok(());
    }
    if let Some(new) = new {
        conn.execute(
            "DELETE FROM loan_links WHERE loan_account_id = ?1
                OR transaction_id IN (SELECT id FROM transactions WHERE account_id = ?1
                                      AND (deleted_ms IS NULL OR deleted_ms IS ?2))",
            params![id, old],
        )?;
        conn.execute(
            "UPDATE transactions SET deleted_ms = ?3
              WHERE account_id = ?1 AND (deleted_ms IS NULL OR deleted_ms IS ?2)",
            params![id, old, new],
        )?;
    } else {
        conn.execute(
            "UPDATE transactions SET deleted_ms = NULL WHERE account_id = ?1 AND deleted_ms = ?2",
            params![id, old],
        )?;
    }
    Ok(())
}

/// Merges `other.bank_connections` by sync key: missing ones are inserted
/// with their `created_ms` / `deleted_ms`, existing ones take the joined
/// life (`join_life`). Returns other id -> local id.
pub(crate) fn merge_connections(conn: &Connection) -> CoreResult<HashMap<i64, i64>> {
    // local key -> id; a live row wins over a deleted one, then the lowest id
    // (rows read in reverse order of preference, the last one stays)
    let mut by_key: HashMap<String, (i64, i64, Option<i64>)> = HashMap::new();
    {
        // includes soft-deleted rows
        let mut st = conn.prepare(
            "SELECT id, connector, login_name, bank_code, created_ms, deleted_ms
               FROM main.bank_connections ORDER BY deleted_ms IS NULL, id DESC",
        )?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let key = key_of_connection(
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                &r.get::<_, String>(3)?,
            );
            by_key.insert(key, (r.get(0)?, r.get(4)?, r.get(5)?));
        }
    }
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        i64,
        String,
        String,
        String,
        String,
        String,
        SecretJson,
        Option<i64>,
        i64,
        Option<i64>,
    )> = conn
        .prepare(
            // includes soft-deleted rows: deleted connections travel as tombstones
            "SELECT id, connector, display_name, login_name, bank_code, sf_symbol, state_json,
                    last_sync_unix, created_ms, deleted_ms
               FROM other.bank_connections ORDER BY id",
        )?
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    let mut map = HashMap::new();
    for (oid, connector, name, login, bank, sym, state, last, created, deleted) in rows {
        let key = key_of_connection(&connector, &login, &bank);
        let id = match by_key.get(&key).copied() {
            Some((id, lc, ld)) => {
                let joined = join_life((lc, ld), (created, deleted), None);
                if joined != (lc, ld) {
                    conn.execute(
                        "UPDATE bank_connections SET created_ms = ?2, deleted_ms = ?3 WHERE id = ?1",
                        params![id, joined.0, joined.1],
                    )?;
                    by_key.insert(key, (id, joined.0, joined.1));
                }
                if joined.1.is_some() {
                    // a deleted connection keeps no bank session and no stored secrets
                    conn.execute(
                        "UPDATE bank_connections SET state_json = '{}' WHERE id = ?1 AND state_json <> '{}'",
                        [id],
                    )?;
                    crate::vault::Vault::purge_connection_secrets(conn, id)?;
                }
                id
            }
            None => {
                conn.execute(
                    "INSERT INTO bank_connections(connector, display_name, login_name, bank_code, sf_symbol,
                         state_json, last_sync_unix, created_ms, deleted_ms, sync_key, login_ms, sync_origins)
                     SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9, COALESCE(sync_key, ?10), login_ms,
                         CASE WHEN sync_origins = '[]' THEN
                             json_array('v65:' || created_ms || ':' || COALESCE(sync_key, ?10))
                             ELSE sync_origins END
                     FROM other.bank_connections WHERE id = ?11",
                    params![
                        connector,
                        name,
                        login,
                        bank,
                        sym,
                        // a deleted connection keeps no bank session
                        if deleted.is_some() { SecretJson::from_text("{}".into()) } else { state },
                        last,
                        created,
                        deleted,
                        key,
                        oid
                    ],
                )?;
                let id = conn.last_insert_rowid();
                by_key.insert(key, (id, created, deleted));
                id
            }
        };
        map.insert(oid, id);
    }
    Ok(map)
}

/// Merges `other.accounts` by connection + external ref: missing ones are
/// inserted with their `created_ms` / `deleted_ms`, existing ones take the
/// joined life (`join_life`), and an account of a deleted connection goes with
/// it unless it was added after that deletion. A changed deletion is applied
/// to the account's bookings here (`recascade_account`). Returns other id ->
/// local id and the ids of the accounts inserted (`accounts_added` counts the
/// live ones).
/// The other device's account `other_id` under another reference on the
/// same login: that device fetches it another way (comdirect via FinTS
/// there, via its API here, #537). Same IBAN and currency – else same
/// account number – and kind. Each side keeps its own reference, which
/// its next fetch looks for. An IBAN the user typed in (#2607) does not count, on
/// either side: the number decides, also against the bank's IBAN of the other device.
fn same_account_on_login(
    conn: &Connection,
    connection_id: i64,
    other_id: i64,
) -> CoreResult<Option<i64>> {
    #[allow(clippy::type_complexity)]
    let (iban, number, currency, kind, ext, deleted): (
        String,
        String,
        String,
        String,
        String,
        Option<i64>,
    ) = conn.query_row(
        "SELECT CASE WHEN iban_ms > 0 THEN '' ELSE upper(replace(IFNULL(iban, ''), ' ', '')) END,
                    IFNULL(account_number, ''), upper(IFNULL(currency, '')), kind, external_ref, deleted_ms
               FROM other.accounts WHERE id = ?1",
        [other_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )?;
    // live bank accounts only: tombstones and imported accounts follow the
    // twin rules (`twins`), a tombstone must never delete a live account here
    if deleted.is_some()
        || retired_reference(&ext).is_some()
        || ext.starts_with("moneymoney-db:")
        || (iban.is_empty() && number.trim().is_empty())
    {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT id FROM main.accounts
              WHERE connection_id = ?1 AND deleted_ms IS NULL AND kind = ?4
                AND external_ref NOT LIKE 'moneymoney-db:%'
                AND external_ref NOT LIKE 'retired-account:%'
                AND upper(IFNULL(currency, '')) = ?5
                AND CASE WHEN ?2 <> '' AND iban_ms = 0 THEN upper(replace(IFNULL(iban, ''), ' ', '')) = ?2
                         ELSE trim(?3) <> '' AND trim(IFNULL(account_number, '')) = trim(?3) END
              ORDER BY id LIMIT 1",
            params![connection_id, iban, number, kind, currency],
            |r| r.get(0),
        )
        .optional()?)
}

fn retired_reference(reference: &str) -> Option<(i64, &str)> {
    let (stamp, original) = reference
        .strip_prefix("retired-account:")?
        .split_once(':')?;
    Some((stamp.parse().ok()?, super::unmarked(original)))
}

pub(crate) fn merge_accounts(
    conn: &Connection,
    conn_map: &HashMap<i64, i64>,
    group_map: &HashMap<i64, i64>,
    stats: &mut crate::vault::MergeStats,
) -> CoreResult<(HashMap<i64, i64>, HashSet<i64>)> {
    // local id -> (created, deleted) before this merge
    let before: HashMap<i64, (i64, Option<i64>)> = conn
        // includes soft-deleted rows
        .prepare("SELECT id, created_ms, deleted_ms FROM main.accounts")?
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<Result<_, _>>()?;
    let mut now = before.clone();
    // what the table holds
    let mut stored = before.clone();

    let mut acc_map: HashMap<i64, i64> = HashMap::new();
    let mut inserted: HashSet<i64> = HashSet::new();
    {
        let mut st = conn.prepare(
            // includes soft-deleted rows: deleted accounts travel as tombstones.
            // Bank accounts first: one may take over a local MoneyMoney account
            // (twins) before a tombstone for that MoneyMoney key reaches it.
            "SELECT id, connection_id, group_id, external_ref, created_ms, deleted_ms
               FROM other.accounts ORDER BY external_ref NOT LIKE 'retired-account:%',
                   external_ref LIKE 'moneymoney-db:%', id",
        )?;
        #[allow(clippy::type_complexity)]
        let rows: Vec<(i64, Option<i64>, i64, String, i64, Option<i64>)> = st
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        let mut retired = HashMap::<(Option<i64>, String), Vec<(i64, String)>>::new();
        let mut stmt = conn.prepare(
            "SELECT connection_id, external_ref FROM main.accounts
              WHERE external_ref LIKE 'retired-account:%' AND deleted_ms IS NOT NULL",
        )?;
        let mut local_retired = stmt.query([])?;
        while let Some(row) = local_retired.next()? {
            let reference: String = row.get(1)?;
            if let Some((stamp, original)) = retired_reference(&reference) {
                retired
                    .entry((row.get(0)?, original.to_owned()))
                    .or_default()
                    .push((stamp, reference));
            }
        }
        drop(local_retired);
        drop(stmt);

        for (oid, ocon, ogrp, ext, created, deleted) in rows {
            let con = ocon.and_then(|c| conn_map.get(&c).copied());
            if let Some((stamp, original)) = retired_reference(&ext).filter(|_| deleted.is_some()) {
                // A device that has not seen this deletion still has the old
                // account under its original reference. Move that generation
                // before importing any fresh account under that reference.
                conn.execute(
                    "UPDATE accounts SET external_ref = ?3
                      WHERE id = (
                        SELECT id FROM accounts
                         WHERE connection_id IS ?1 AND external_ref IN (?2, ?5 || ?2)
                           AND created_ms <= ?4 ORDER BY external_ref = ?2 DESC, id LIMIT 1
                      ) AND NOT EXISTS (
                        SELECT 1 FROM accounts WHERE connection_id IS ?1 AND external_ref = ?3
                      )",
                    params![
                        con,
                        original,
                        ext,
                        stamp,
                        crate::vault::connections::SWITCH_MARK
                    ],
                )?;
                retired
                    .entry((con, original.to_owned()))
                    .or_default()
                    .push((stamp, ext.clone()));
            }
            // In the opposite merge direction, route old offline rows and
            // their bookings to the retired account, never the fresh one.
            let reference = retired
                .get(&(con, super::unmarked(&ext).to_owned()))
                .and_then(|versions| versions.iter().filter(|(stamp, _)| created <= *stamp).min())
                .map_or(ext.as_str(), |(_, reference)| reference.as_str());
            let existing: Option<i64> = conn
                .query_row(
                    // includes soft-deleted rows; a reference marked by
                    // „Abrufweg umstellen“ on one side is the same account (#537)
                    "SELECT id FROM accounts WHERE connection_id IS ?1
                       AND (external_ref = ?2 OR external_ref = ?3 || ?2 OR ?3 || external_ref = ?2)
                     ORDER BY external_ref = ?2 DESC, id LIMIT 1",
                    params![con, reference, crate::vault::connections::SWITCH_MARK],
                    |r| r.get(0),
                )
                .optional()?;
            let existing = match (existing, con) {
                (None, Some(c)) => match twins::adopt_on_merge(conn, c, oid)? {
                    Some(id) => Some(id),
                    None => same_account_on_login(conn, c, oid)?,
                },
                (found, _) => found,
            };
            let id = match existing {
                Some(id) => {
                    let joined = join_life(now[&id], (created, deleted), None);
                    now.insert(id, joined);
                    id
                }
                None => {
                    let grp = group_map
                        .get(&ogrp)
                        .copied()
                        .ok_or_else(|| CoreError::Database {
                            message: "merge: unknown account group".into(),
                        })?;
                    conn.execute(
                        "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, owner,
                             iban, account_number, currency, kind, balance_cents, balance_date, sf_symbol,
                             sort_order, initial_balance_cents, balance_derived, include_in_total, total_ms,
                             kind_ms, owner_ms, initial_balance_ms, iban_ms, created_ms, deleted_ms)
                         SELECT ?2, ?3, external_ref, name, bank_name, owner, iban, account_number, currency,
                             kind, balance_cents, balance_date, sf_symbol, sort_order, initial_balance_cents,
                             balance_derived, include_in_total, total_ms, kind_ms, owner_ms, initial_balance_ms,
                             iban_ms, created_ms, deleted_ms
                           FROM other.accounts WHERE id = ?1",
                        params![oid, con, grp],
                    )?;
                    let id = conn.last_insert_rowid();
                    if deleted.is_none() {
                        stats.accounts_added += 1;
                    }
                    inserted.insert(id);
                    now.insert(id, (created, deleted));
                    stored.insert(id, (created, deleted));
                    id
                }
            };
            acc_map.insert(oid, id);
        }
    }

    // an account goes with its deleted connection (unless added after it)
    let con_deleted: HashMap<i64, Option<i64>> = conn
        // includes soft-deleted rows
        .prepare("SELECT a.id, c.deleted_ms FROM accounts a JOIN bank_connections c ON c.id = a.connection_id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (id, life) in now.iter_mut() {
        if let Some(&d) = con_deleted.get(id) {
            *life = join_life(*life, *life, d);
        }
    }

    let mut ids: Vec<i64> = now.keys().copied().collect();
    ids.sort();
    for id in ids {
        let life = now[&id];
        if stored[&id] != life {
            conn.execute(
                "UPDATE accounts SET created_ms = ?2, deleted_ms = ?3 WHERE id = ?1",
                params![id, life.0, life.1],
            )?;
        }
        // inserted accounts have no local bookings yet
        if let Some(&(_, old)) = before.get(&id) {
            recascade_account(conn, id, old, life.1)?;
        }
    }
    Ok((acc_map, inserted))
}

/// Kind, owner, original loan amount (#2164) and typed-in IBAN (#2607) of the
/// accounts both vaults know. Only an edit travels (stamp > 0): the newer one wins, an equal
/// stamp the larger value, so both sides end up identical; values neither side
/// edited stay as they are (they may differ from before the stamps). Inserted
/// accounts brought values and stamps with them; deleted rows on either side
/// take no part (a MoneyMoney twin's tombstone maps onto the live bank account).
/// Runs after bookings, depot values, Sachwerte and loans are merged: a new
/// kind moves the account into its section and revalues it like a local edit.
/// Returns the number of accounts whose values changed.
pub(crate) fn merge_kind_owner_amount(
    conn: &Connection,
    acc_map: &HashMap<i64, i64>,
) -> CoreResult<u32> {
    let rows: Vec<(i64, KindOwnerAmount)> = conn
        .prepare(
            "SELECT id, kind, kind_ms, owner, owner_ms, initial_balance_cents, initial_balance_ms,
                    IFNULL(iban, ''), iban_ms
               FROM other.accounts
              WHERE deleted_ms IS NULL
                AND (kind_ms > 0 OR owner_ms > 0 OR initial_balance_ms > 0 OR iban_ms > 0)",
        )?
        .query_map([], |r| Ok((r.get(0)?, read_kind_owner_amount(r, 1)?)))?
        .collect::<Result<_, _>>()?;
    let mut changed = 0u32;
    for (oid, theirs) in rows {
        let Some(&id) = acc_map.get(&oid) else {
            continue;
        };
        // a MoneyMoney twin folded here, edited on a device that hadn't folded
        // it yet: the edit goes on to the bank account, like the note
        let target = match crate::sync_merge::twins::folded_into(conn, id)? {
            Some(bank) => bank,
            None => id,
        };
        changed += u32::from(apply_kind_owner_amount(conn, target, theirs)?);
    }
    Ok(changed + drop_doubled_typed_ibans(conn)?)
}

/// Two devices typed one IBAN into two different accounts (#2607 review); on one
/// device `set_account_iban` refuses that. The IBAN from a bank or the newer typed
/// one stays, the other is cleared under a newer stamp, which clears it on the
/// other device too. Under an equal stamp the one of the smaller reference stays;
/// an account has no identity shared by every device, so equal references (other
/// logins) clear both, and so may references that differ between devices (#537):
/// the user types it again, never are two accounts left with it. IBANs compare
/// normalised. Returns the number cleared.
fn drop_doubled_typed_ibans(conn: &Connection) -> CoreResult<u32> {
    // (id, IBAN, stamp, reference) of the live accounts with an IBAN
    let held: Vec<(i64, String, i64, String)> = conn
        .prepare(
            "SELECT id, iban, iban_ms, external_ref FROM accounts
              WHERE deleted_ms IS NULL AND IFNULL(iban, '') <> ''",
        )?
        .query_map([], |r| {
            let iban: String = r.get(1)?;
            Ok((
                r.get(0)?,
                crate::iban::normalize_iban(&iban),
                r.get(2)?,
                r.get(3)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    let mut cleared = 0u32;
    for (id, iban, ms, reference) in &held {
        let gives_way = *ms > 0
            && held.iter().any(|(o, o_iban, o_ms, o_ref)| {
                o != id
                    && o_iban == iban
                    && (*o_ms == 0 || o_ms > ms || (o_ms == ms && o_ref <= reference))
            });
        if gives_way {
            conn.execute(
                "UPDATE accounts SET iban = '', iban_ms = iban_ms + 1 WHERE id = ?1",
                [id],
            )?;
            cleared += 1;
        }
    }
    Ok(cleared)
}

/// Kind, stamp, owner, stamp, original amount, stamp, IBAN, stamp of an account row.
type KindOwnerAmount = (String, i64, String, i64, Option<i64>, i64, String, i64);

fn read_kind_owner_amount(r: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<KindOwnerAmount> {
    Ok((
        r.get(at)?,
        r.get(at + 1)?,
        r.get(at + 2)?,
        r.get(at + 3)?,
        r.get(at + 4)?,
        r.get(at + 5)?,
        r.get(at + 6)?,
        r.get(at + 7)?,
    ))
}

/// A MoneyMoney twin folded into `bank` passes its kind, owner, original
/// amount and typed-in IBAN on by the merge's rules, like its note and archive state (#2164).
pub(crate) fn pass_kind_owner_amount_on(conn: &Connection, twin: i64, bank: i64) -> CoreResult<()> {
    let theirs = conn.query_row(
        // includes soft-deleted rows (a folded twin)
        "SELECT kind, kind_ms, owner, owner_ms, initial_balance_cents, initial_balance_ms,
                IFNULL(iban, ''), iban_ms
           FROM accounts WHERE id = ?1",
        [twin],
        |r| read_kind_owner_amount(r, 0),
    )?;
    apply_kind_owner_amount(conn, bank, theirs)?;
    Ok(())
}

/// Applies the stamped values that win (`wins`) to the live account `id`; a
/// new kind moves and revalues it like a local edit. Whether a value changed.
fn apply_kind_owner_amount(
    conn: &Connection,
    id: i64,
    (kind, kind_ms, owner, owner_ms, amount, amount_ms, iban, iban_ms): KindOwnerAmount,
) -> CoreResult<bool> {
    // a locally deleted account takes no edits either
    let mine: Option<KindOwnerAmount> = conn
        .query_row(
            "SELECT kind, kind_ms, owner, owner_ms, initial_balance_cents, initial_balance_ms,
                    IFNULL(iban, ''), iban_ms
               FROM accounts WHERE id = ?1 AND deleted_ms IS NULL",
            [id],
            |r| read_kind_owner_amount(r, 0),
        )
        .optional()?;
    let Some((
        mine_kind,
        mine_kind_ms,
        mine_owner,
        mine_owner_ms,
        mine_amount,
        mine_amount_ms,
        mine_iban,
        mine_iban_ms,
    )) = mine
    else {
        return Ok(false);
    };
    let mut values_changed = false;
    if wins(&owner, owner_ms, &mine_owner, mine_owner_ms) {
        conn.execute(
            "UPDATE accounts SET owner = ?2, owner_ms = ?3 WHERE id = ?1",
            params![id, owner, owner_ms],
        )?;
        values_changed |= owner != mine_owner;
    }
    // a typed-in IBAN never replaces one this side has from its bank (#2607)
    let mine_iban_editable = mine_iban.is_empty() || mine_iban_ms > 0;
    if mine_iban_editable && wins(&iban, iban_ms, &mine_iban, mine_iban_ms) {
        conn.execute(
            "UPDATE accounts SET iban = ?2, iban_ms = ?3 WHERE id = ?1",
            params![id, iban, iban_ms],
        )?;
        values_changed |= iban != mine_iban;
    }
    // display only: nothing is recomputed from it; no amount is the smaller value
    if wins(&amount, amount_ms, &mine_amount, mine_amount_ms) {
        conn.execute(
            "UPDATE accounts SET initial_balance_cents = ?2, initial_balance_ms = ?3 WHERE id = ?1",
            params![id, amount, amount_ms],
        )?;
        values_changed |= amount != mine_amount;
    }
    if wins(&kind, kind_ms, &mine_kind, mine_kind_ms) {
        if kind == mine_kind {
            conn.execute(
                "UPDATE accounts SET kind_ms = ?2 WHERE id = ?1",
                params![id, kind_ms],
            )?;
        } else {
            let kind = crate::models::AccountKind::from_str(&kind);
            crate::vault::Vault::apply_account_kind(conn, id, kind, Some(kind_ms))?;
            values_changed = true;
        }
    }
    Ok(values_changed)
}

/// Whether the other side's stamped value replaces ours: a newer edit, or the
/// larger value under an equal stamp. An unedited value (stamp 0) never wins.
fn wins<T: PartialOrd>(other: &T, other_ms: i64, mine: &T, mine_ms: i64) -> bool {
    other_ms > 0 && (other_ms > mine_ms || (other_ms == mine_ms && other > mine))
}
