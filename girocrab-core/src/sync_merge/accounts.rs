//! Connection and account merge by sync key, with joined life (creation vs. deletion).

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::stamped::{Edited, Stamped};
use super::{connection_ids, twins};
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

/// Match connections by origin or current login before mapping their accounts.
/// Lifecycle and login edits merge independently. Returns other id -> local id.
pub(crate) fn merge_connections(conn: &Connection) -> CoreResult<HashMap<i64, i64>> {
    let plan = connection_ids::plan(conn)?;
    let mut imported = HashMap::new();
    let mut renamed = HashSet::new();

    // includes soft-deleted rows: their stable keys travel with the tombstones
    let mut st = conn.prepare(
        "SELECT id, connector, display_name, login_name, bank_code, sf_symbol, state_json,
                last_sync_unix, created_ms, deleted_ms, login_ms
           FROM other.bank_connections ORDER BY id",
    )?;
    let mut rows = st.query([])?;
    let mut map = HashMap::new();
    while let Some(row) = rows.next()? {
        let oid: i64 = row.get(0)?;
        let connector: String = row.get(1)?;
        let login: String = row.get(3)?;
        let bank: String = row.get(4)?;
        let created: i64 = row.get(8)?;
        let deleted: Option<i64> = row.get(9)?;
        let planned = &plan[&oid];
        let key = &planned.key;
        let login_ms: i64 = row.get(10)?;

        let id = if let Some(id) = planned.local_id.or_else(|| imported.get(key).copied()) {
            let (lc, ld, local_login, local_ms): (i64, Option<i64>, String, i64) = conn
                .prepare_cached("SELECT created_ms, deleted_ms, login_name, login_ms FROM bank_connections WHERE id = ?1")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            let life = join_life(
                (lc, ld.filter(|_| !planned.partial_local_deletion)),
                (created, deleted.filter(|_| !planned.partial_peer_deletion)),
                None,
            );
            let mut merged_login = local_login.clone();
            let mut merged_ms = local_ms;
            super::take_newer(&mut merged_login, &mut merged_ms, login, login_ms);
            if life != (lc, ld) || merged_ms != local_ms || merged_login != local_login {
                conn.execute(
                    "UPDATE bank_connections SET created_ms = ?2, deleted_ms = ?3,
                         login_name = ?4, login_ms = ?5, sync_key = ?6 WHERE id = ?1",
                    params![id, life.0, life.1, merged_login, merged_ms, key],
                )?;
            }
            if life.1.is_some() {
                super::drop_connection_state(conn, id)?;
                crate::vault::Vault::purge_connection_secrets(conn, id)?;
            } else if merged_login != local_login {
                crate::vault::connections::clear_session_inner(conn, id)?;
                renamed.insert(id);
                // the new login may be the one of that other access, not this one's
                if planned.folded_elsewhere {
                    crate::vault::connections::forget_former_login(conn, id, None)?;
                }
            }
            id
        } else {
            conn.execute(
                "INSERT INTO bank_connections(connector, display_name, login_name, bank_code, sf_symbol,
                     state_json, last_sync_unix, created_ms, deleted_ms, sync_key, login_ms, sync_origins)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    connector, row.get::<_, String>(2)?, login, bank, row.get::<_, String>(5)?,
                    if deleted.is_some() { SecretJson::from_text("{}".into()) } else { row.get(6)? },
                    row.get::<_, Option<i64>>(7)?, created, deleted, key, login_ms, planned.origins,
                ],
            )?;
            let id = conn.last_insert_rowid();
            crate::vault::Vault::clear_reused_id(conn, id)?;
            imported.insert(key, id);
            id
        };
        map.insert(oid, id);
    }
    connection_ids::fold_merged_logins(conn, &mut map, &renamed)?;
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
                    // The other device knows a dated balance while this one still holds the
                    // unknown placeholder: take it over as a whole, so both devices show the
                    // same figure and go on with it alike. Not a plain 0: an older build
                    // stored an unread balance as a dated 0 too. A 0 derived from the
                    // bookings says so itself, one the bank reported has its observation.
                    conn.execute(
                        "UPDATE accounts SET balance_unknown = 0, balance_cents = o.balance_cents,
                                balance_date = o.balance_date, currency = o.currency,
                                card_balance_derived = o.card_balance_derived
                           FROM other.accounts o
                          WHERE o.id = ?2 AND o.balance_unknown = 0 AND o.balance_date <> ''
                            AND (o.balance_cents <> 0 OR o.card_balance_derived <> 0
                                 OR EXISTS (SELECT 1 FROM other.bank_balance_observations b
                                     WHERE b.account_id = o.id AND (b.balance_date, b.balance_cents, b.currency)
                                         = (o.balance_date, o.balance_cents, o.currency)))
                            AND accounts.id = ?1 AND accounts.balance_unknown = 1
                            AND accounts.deleted_ms IS NULL",
                        params![id, oid],
                    )?;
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
                             sort_order, initial_balance_cents, balance_derived, balance_unknown, card_balance_derived,
                             include_in_total, total_ms, kind_ms, owner_ms, initial_balance_ms, iban_ms, created_ms, deleted_ms)
                         SELECT ?2, ?3, external_ref, name, bank_name, owner, iban, account_number, currency,
                             kind, balance_cents, balance_date, sf_symbol, sort_order, initial_balance_cents,
                             balance_derived, balance_unknown, card_balance_derived, include_in_total, total_ms, kind_ms, owner_ms, initial_balance_ms,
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

/// Kind, owner, original loan amount (#2164) and IBAN (#2607) of the
/// accounts both vaults know. Bank-sourced IBANs (`iban_ms = 0`, non-empty)
/// outrank user-typed IBANs (`iban_ms > 0`) symmetrically in both merge
/// directions; other fields only travel once edited (`*_ms > 0`).
/// Runs after bookings, depot values, Sachwerte and loans are merged: a new
/// kind on a live account moves it into its section and revalues it like a
/// local edit. Returns the number of live accounts whose values changed.
pub(crate) fn merge_kind_owner_amount(
    conn: &Connection,
    acc_map: &HashMap<i64, i64>,
) -> CoreResult<u32> {
    let rows: Vec<(i64, AccountSpecs)> = conn
        .prepare(
            "SELECT id,
                    kind, kind_ms, owner, owner_ms, initial_balance_cents, initial_balance_ms,
                    IFNULL(iban, ''), iban_ms
               FROM other.accounts
              WHERE deleted_ms IS NULL
                AND (kind_ms > 0 OR owner_ms > 0 OR initial_balance_ms > 0
                     OR iban_ms > 0 OR IFNULL(iban, '') <> '')",
        )?
        .query_map([], |r| Ok((r.get(0)?, read_account_specs(r, 1)?)))?
        .collect::<Result<_, _>>()?;
    let mut changed = 0u32;
    for (oid, mut theirs) in rows {
        let Some(&id) = acc_map.get(&oid) else {
            continue;
        };
        // A MoneyMoney twin folded here, still live and edited on a peer that
        // hadn't folded it yet: forward the edit to the live bank account without
        // mutating the twin tombstone's identity columns (`kind`/`iban`) that
        // `folded_into` relies on.
        let target = match crate::sync_merge::twins::folded_into(conn, id)? {
            Some(bank) => {
                if matches!(theirs.iban, AccountIban::Bank(_)) {
                    theirs.iban = AccountIban::Unset;
                }
                bank
            }
            None => id,
        };
        changed += u32::from(apply_account_specs(conn, target, &theirs)?);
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

/// Account IBAN join-semilattice (#2607):
/// `Unset` (`"", 0`) < `Typed(Stamped<String>)` (`ms > 0`) < `Bank(String)` (`ms == 0`, non-empty).
/// A bank-sourced IBAN always outranks a user-typed IBAN in both merge directions. Two different
/// ones from the bank both stay, each on its device: no stamp tells which is the outdated one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AccountIban {
    Unset,
    Typed(Stamped<String>),
    Bank(String),
}

impl AccountIban {
    pub(crate) fn from_columns(iban: String, ms: i64) -> Self {
        if ms > 0 {
            Self::Typed(Stamped::new(iban, ms))
        } else if !iban.is_empty() {
            Self::Bank(iban)
        } else {
            Self::Unset
        }
    }

    pub(crate) fn columns(&self) -> (&str, i64) {
        match self {
            Self::Unset => ("", 0),
            Self::Typed(s) => (s.value.as_str(), s.ms),
            Self::Bank(iban) => (iban.as_str(), 0),
        }
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        match (&mut *self, other) {
            (_, Self::Unset) => {}
            (Self::Unset, _) => *self = other.clone(),
            (Self::Typed(a), Self::Typed(b)) => a.merge(b),
            (Self::Typed(_), Self::Bank(_)) => *self = other.clone(),
            (Self::Bank(_), _) => {}
        }
    }
}

/// Synced kind, owner, original loan amount, and IBAN of an account row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountSpecs {
    pub(crate) kind: Edited<String>,
    pub(crate) owner: Edited<String>,
    pub(crate) initial_balance: Edited<Option<i64>>,
    pub(crate) iban: AccountIban,
}

impl AccountSpecs {
    pub(crate) fn merge(&mut self, other: &Self) {
        self.kind.merge(&other.kind);
        self.owner.merge(&other.owner);
        self.initial_balance.merge(&other.initial_balance);
        self.iban.merge(&other.iban);
    }
}

struct StoredAccountSpecs {
    raw_kind: String,
    raw_owner: String,
    raw_initial_balance: Option<i64>,
    raw_iban: String,
    specs: AccountSpecs,
}

fn read_account_specs(r: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<AccountSpecs> {
    Ok(AccountSpecs {
        kind: Edited::from_columns(r.get(at)?, r.get(at + 1)?),
        owner: Edited::from_columns(r.get(at + 2)?, r.get(at + 3)?),
        initial_balance: Edited::from_columns(r.get(at + 4)?, r.get(at + 5)?),
        iban: AccountIban::from_columns(r.get(at + 6)?, r.get(at + 7)?),
    })
}

fn load_stored_account_specs(conn: &Connection, id: i64) -> CoreResult<Option<StoredAccountSpecs>> {
    // Deleted account tombstones take no further spec edits (#2164 review);
    // `merge_accounts` has already joined `deleted_ms` symmetrically before this runs.
    Ok(conn
        .query_row(
            "SELECT kind, kind_ms, owner, owner_ms, initial_balance_cents, initial_balance_ms,
                    IFNULL(iban, ''), iban_ms
               FROM accounts WHERE id = ?1 AND deleted_ms IS NULL",
            [id],
            |r| {
                let raw_kind: String = r.get(0)?;
                let kind_ms: i64 = r.get(1)?;
                let raw_owner: String = r.get(2)?;
                let owner_ms: i64 = r.get(3)?;
                let raw_initial_balance: Option<i64> = r.get(4)?;
                let initial_balance_ms: i64 = r.get(5)?;
                let raw_iban: String = r.get(6)?;
                let iban_ms: i64 = r.get(7)?;
                Ok(StoredAccountSpecs {
                    specs: AccountSpecs {
                        kind: Edited::from_columns(raw_kind.clone(), kind_ms),
                        owner: Edited::from_columns(raw_owner.clone(), owner_ms),
                        initial_balance: Edited::from_columns(
                            raw_initial_balance,
                            initial_balance_ms,
                        ),
                        iban: AccountIban::from_columns(raw_iban.clone(), iban_ms),
                    },
                    raw_kind,
                    raw_owner,
                    raw_initial_balance,
                    raw_iban,
                })
            },
        )
        .optional()?)
}

/// A MoneyMoney twin folded into `bank` passes its kind, owner, original
/// amount and typed-in IBAN on by the merge's rules, like its note and archive state (#2164).
pub(crate) fn pass_kind_owner_amount_on(conn: &Connection, twin: i64, bank: i64) -> CoreResult<()> {
    let mut theirs = conn.query_row(
        // includes soft-deleted rows (a folded twin)
        "SELECT kind, kind_ms, owner, owner_ms, initial_balance_cents, initial_balance_ms,
                IFNULL(iban, ''), iban_ms
           FROM accounts WHERE id = ?1",
        [twin],
        |r| read_account_specs(r, 0),
    )?;
    // On a MoneyMoney twin fold, only an explicitly typed IBAN (`iban_ms > 0`) travels
    // from the twin; the bank account's own connector IBAN stays authoritative.
    if matches!(theirs.iban, AccountIban::Bank(_)) {
        theirs.iban = AccountIban::Unset;
    }
    apply_account_specs(conn, bank, &theirs)?;
    Ok(())
}

/// Merges `theirs` into live account `id` and writes only changed columns (`write_diff`).
/// A changed `kind` moves and revalues the account via `Vault::apply_account_kind`.
/// Deleted tombstones are skipped (`load_stored_account_specs` returns `None`).
/// Returns whether any value changed.
fn apply_account_specs(conn: &Connection, id: i64, theirs: &AccountSpecs) -> CoreResult<bool> {
    let Some(stored) = load_stored_account_specs(conn, id)? else {
        return Ok(false);
    };
    let mut merged = stored.specs.clone();
    merged.merge(theirs);
    if merged == stored.specs {
        return Ok(false);
    }
    write_specs_diff(conn, id, &stored, &merged)
}

fn write_specs_diff(
    conn: &Connection,
    id: i64,
    stored: &StoredAccountSpecs,
    merged: &AccountSpecs,
) -> CoreResult<bool> {
    let mut values_changed = false;
    if merged.owner != stored.specs.owner
        && let Some(owner) = merged.owner.as_ref()
    {
        conn.execute(
            "UPDATE accounts SET owner = ?2, owner_ms = ?3 WHERE id = ?1",
            params![id, owner.value, owner.ms],
        )?;
        values_changed |= owner.value != stored.raw_owner;
    }
    if merged.iban != stored.specs.iban {
        let (iban, iban_ms) = merged.iban.columns();
        conn.execute(
            "UPDATE accounts SET iban = ?2, iban_ms = ?3 WHERE id = ?1",
            params![id, iban, iban_ms],
        )?;
        values_changed |= iban != stored.raw_iban;
    }
    // display only: nothing is recomputed from it; no amount is the smaller value
    if merged.initial_balance != stored.specs.initial_balance
        && let Some(amount) = merged.initial_balance.as_ref()
    {
        conn.execute(
            "UPDATE accounts SET initial_balance_cents = ?2, initial_balance_ms = ?3 WHERE id = ?1",
            params![id, amount.value, amount.ms],
        )?;
        values_changed |= amount.value != stored.raw_initial_balance;
    }
    if merged.kind != stored.specs.kind
        && let Some(kind) = merged.kind.as_ref()
    {
        if kind.value == stored.raw_kind {
            conn.execute(
                "UPDATE accounts SET kind_ms = ?2 WHERE id = ?1",
                params![id, kind.ms],
            )?;
        } else {
            let parsed = crate::models::AccountKind::from_str(&kind.value);
            crate::vault::Vault::apply_account_kind(conn, id, parsed, Some(kind.ms))?;
            values_changed = true;
        }
    }
    Ok(values_changed)
}

/// Archive state of an account (#43, #998): known state beats unknown at equal stamps,
/// and between two known states the larger `archived_unix` (archived over active) wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArchiveState {
    pub(crate) archived_unix: Option<i64>,
    pub(crate) unknown: bool,
}

impl ArchiveState {
    pub(crate) fn rank(&self) -> (bool, i64) {
        (!self.unknown, self.archived_unix.unwrap_or(-1))
    }
}

/// Synced sidebar/grouping metadata of an account merged in `user_groups::merge_attached`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountMeta {
    pub(crate) placement: Edited<(Option<String>, i64)>,
    pub(crate) name: Edited<String>,
    pub(crate) color_hex: Edited<Option<String>>,
    pub(crate) archive: Stamped<ArchiveState>,
    pub(crate) include_in_total: Stamped<bool>,
    pub(crate) bank_label: Stamped<Option<String>>,
    pub(crate) last_fetch_unix: Option<i64>,
    pub(crate) sf_symbol: Edited<String>,
}

impl AccountMeta {
    pub(crate) fn merge(&mut self, other: &Self) {
        self.placement.merge_by(&other.placement, |(u, ord)| {
            (u.as_deref().unwrap_or("").to_string(), *ord)
        });
        self.name.merge(&other.name);
        self.color_hex
            .merge_by(&other.color_hex, |c| c.as_deref().unwrap_or("").to_string());
        self.archive.merge_by(&other.archive, ArchiveState::rank);
        self.include_in_total.merge(&other.include_in_total);
        self.bank_label.merge(&other.bank_label);
        if other.last_fetch_unix > self.last_fetch_unix {
            self.last_fetch_unix = other.last_fetch_unix;
        }
        self.sf_symbol.merge(&other.sf_symbol);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_merge::stamped::assert_semilattice;

    #[test]
    fn account_iban_is_a_semilattice_with_bank_precedence() {
        let join = |a: &AccountIban, b: &AccountIban| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let unset = AccountIban::Unset;
        let typed_old = AccountIban::from_columns("DE02120300000000202051".into(), 100);
        let typed_new = AccountIban::from_columns("DE75512108001245126199".into(), 200);
        let bank = AccountIban::from_columns("DE89370400440532013000".into(), 0);

        assert_semilattice(&unset, &typed_old, &typed_new, join);
        assert_semilattice(&typed_old, &typed_new, &bank, join);
        // Bank IBAN always beats typed IBAN in either direction
        assert_eq!(join(&typed_new, &bank), bank);
        assert_eq!(join(&bank, &typed_new), bank);
    }

    #[test]
    fn account_specs_and_meta_are_semilattices() {
        let join_specs = |a: &AccountSpecs, b: &AccountSpecs| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let sa = AccountSpecs {
            kind: Edited::from_columns("checking".into(), 0),
            owner: Edited::from_columns("Alice".into(), 100),
            initial_balance: Edited::from_columns(Some(10_000), 100),
            iban: AccountIban::from_columns("DE02120300000000202051".into(), 100),
        };
        let sb = AccountSpecs {
            kind: Edited::from_columns("savings".into(), 200),
            owner: Edited::from_columns("Bob".into(), 100),
            initial_balance: Edited::from_columns(None, 200),
            iban: AccountIban::from_columns("DE89370400440532013000".into(), 0),
        };
        let sc = AccountSpecs {
            kind: Edited::from_columns("credit_card".into(), 200),
            owner: Edited::from_columns("Default".into(), 0),
            initial_balance: Edited::from_columns(Some(5_000), 100),
            iban: AccountIban::Unset,
        };
        assert_semilattice(&sa, &sb, &sc, join_specs);

        let join_meta = |a: &AccountMeta, b: &AccountMeta| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let ma = AccountMeta {
            placement: Edited::from_columns((Some("g1".into()), 1), 100),
            name: Edited::from_columns("Giro".into(), 100),
            color_hex: Edited::from_columns(Some("#2563EB".into()), 100),
            archive: Stamped::new(
                ArchiveState {
                    archived_unix: None,
                    unknown: true,
                },
                100,
            ),
            include_in_total: Stamped::new(false, 100),
            bank_label: Stamped::new(None, 100),
            last_fetch_unix: Some(1000),
            sf_symbol: Edited::from_columns("building".into(), 0),
        };
        let mb = AccountMeta {
            placement: Edited::from_columns((Some("g2".into()), 0), 100),
            name: Edited::from_columns("Hauptkonto".into(), 100),
            color_hex: Edited::from_columns(None, 100),
            archive: Stamped::new(
                ArchiveState {
                    archived_unix: None,
                    unknown: false,
                },
                100,
            ),
            include_in_total: Stamped::new(true, 100),
            bank_label: Stamped::new(Some(String::new()), 100),
            last_fetch_unix: Some(2000),
            sf_symbol: Edited::from_columns("star".into(), 150),
        };
        let mc = AccountMeta {
            placement: Edited::from_columns((None, 0), 200),
            name: Edited::from_columns("Default".into(), 0),
            color_hex: Edited::from_columns(Some("#DC2626".into()), 200),
            archive: Stamped::new(
                ArchiveState {
                    archived_unix: Some(5000),
                    unknown: false,
                },
                100,
            ),
            include_in_total: Stamped::new(false, 50),
            bank_label: Stamped::new(Some("Meine Bank".into()), 100),
            last_fetch_unix: None,
            sf_symbol: Edited::from_columns("wallet".into(), 150),
        };
        assert_semilattice(&ma, &mb, &mc, join_meta);
        // Verify archive tie-break: known archived > known active > unknown
        assert_eq!(
            join_meta(&ma, &mb).archive.value,
            ArchiveState {
                archived_unix: None,
                unknown: false
            }
        );
        assert_eq!(
            join_meta(&mb, &mc).archive.value,
            ArchiveState {
                archived_unix: Some(5000),
                unknown: false
            }
        );
        // Verify bank_label tie-break: text > hidden ("") > bank name (None)
        assert_eq!(join_meta(&ma, &mb).bank_label.value, Some(String::new()));
        assert_eq!(
            join_meta(&mb, &mc).bank_label.value,
            Some("Meine Bank".into())
        );
    }
}
