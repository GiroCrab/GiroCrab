//! Per-login account selection, shared by all connector imports. No ledger migration.
use super::{FetchResult, RemoteAccount};
use crate::{
    error::{CoreError, CoreResult},
    models::ConnectorKind,
    vault::Vault,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Debug, Serialize, Deserialize, uniffi::Record)]
pub struct ConnectionAccountChoice {
    pub account_ref: String,
    pub name: String,
    pub number: String,
    pub owner: String,
    pub enabled: bool,
    pub pending: bool,
    pub existing_connection: String,
}

/// Choices displayed by a draft and, for DAB, the login generation that owns them.
#[derive(Clone, Debug, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ConnectionAccountSelectionSnapshot {
    pub choices: Vec<ConnectionAccountChoice>,
    pub dab_incarnation: Option<i64>,
    /// Restoring an archived account leaves its stored choice off.
    pub archived_refs: Vec<String>,
}

fn dab_selection_incarnation(db: &Connection, connection_id: i64) -> CoreResult<Option<i64>> {
    Ok(db.query_row(
        "SELECT created_ms FROM bank_connections WHERE id=?1 AND connector='dab' AND deleted_ms IS NULL",
        [connection_id], |r| r.get(0),
    ).optional()?)
}
fn archived_refs(db: &Connection, connection_id: i64) -> CoreResult<Vec<String>> {
    Ok(db
        .prepare(
            "SELECT external_ref FROM accounts WHERE connection_id=?1 AND deleted_ms IS NULL
             AND archived_unix IS NOT NULL ORDER BY external_ref",
        )?
        .query_map([connection_id], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}
pub(crate) fn key(db: &Connection, id: i64) -> CoreResult<String> {
    Ok(format!(
        "account_selection:{}",
        crate::sync_merge::connection_key(db, id)?
    ))
}
fn load(db: &Connection, id: i64) -> CoreResult<Vec<ConnectionAccountChoice>> {
    load_key(db, &key(db, id)?)
}
fn load_key(db: &Connection, key: &str) -> CoreResult<Vec<ConnectionAccountChoice>> {
    let raw: Option<String> = db
        .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .optional()?;
    raw.map(|s| {
        serde_json::from_str(&s).map_err(|_| CoreError::invalid("Invalid account selection"))
    })
    .unwrap_or_else(|| Ok(vec![]))
}
fn save(db: &Connection, id: i64, rows: &[ConnectionAccountChoice]) -> CoreResult<()> {
    save_key(db, &key(db, id)?, rows)
}
fn save_key(db: &Connection, key: &str, rows: &[ConnectionAccountChoice]) -> CoreResult<()> {
    let raw = serde_json::to_string(rows).map_err(|e| CoreError::invalid(e.to_string()))?;
    db.execute("INSERT INTO settings(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key,raw])?;
    Ok(())
}
/// Connection keys can change owners in a single merge. Read the choices
/// before reusing any old key so they follow the original local access.
pub(crate) fn move_keys<'a>(
    db: &Connection,
    moves: impl Iterator<Item = (&'a str, &'a str)>,
) -> CoreResult<()> {
    let mut pending = Vec::new();
    for (from, to) in moves {
        let from = format!("account_selection:{from}");
        let choices = load_key(db, &from)?;
        db.execute("DELETE FROM settings WHERE key=?1", [&from])?;
        if !choices.is_empty() {
            pending.push((format!("account_selection:{to}"), choices));
        }
    }
    for (to, mut choices) in pending {
        let existing = load_key(db, &to)?;
        let moved_refs: HashSet<_> = choices.iter().map(|c| c.account_ref.clone()).collect();
        choices.extend(
            existing
                .into_iter()
                .filter(|c| !moved_refs.contains(&c.account_ref)),
        );
        save_key(db, &to, &choices)?;
    }
    Ok(())
}
pub(super) fn rename_refs(db: &Connection, id: i64, refs: &[(String, String)]) -> CoreResult<()> {
    if refs.is_empty() {
        return Ok(());
    }
    let mut choices = load(db, id)?;
    for (old, new) in refs.iter().filter(|(old, new)| old != new) {
        let old_key = reopen_key(db, id, old)?;
        db.execute(
            "INSERT INTO settings (key, value)
             SELECT ?1, value FROM settings WHERE key = ?2
             ON CONFLICT(key) DO UPDATE SET value = excluded.value
             WHERE CAST(excluded.value AS INTEGER) > CAST(settings.value AS INTEGER)",
            params![reopen_key(db, id, new)?, old_key],
        )?;
        db.execute("DELETE FROM settings WHERE key = ?1", [old_key])?;
        if let Some(mut choice) = choices
            .iter()
            .find(|choice| &choice.account_ref == old)
            .cloned()
        {
            choices.retain(|row| &row.account_ref != old && &row.account_ref != new);
            choice.account_ref = new.clone();
            choices.push(choice);
        }
    }
    save(db, id, &choices)
}

/// „Abrufweg umstellen“ (#3285): the other way reports every account under a
/// reference of its own, so the stored entries name accounts it never delivers
/// and the list would show each account twice. They go; a switched-off account
/// stays archived, which the list shows, and the next fetch offers the rest
/// again. `marked`: (old, marked reference) of the switched accounts, so a
/// deleted account's reopen choice follows it.
pub(crate) fn forget_for_switch(
    db: &Connection,
    id: i64,
    marked: &[(String, String)],
) -> CoreResult<()> {
    rename_refs(db, id, marked)?;
    db.execute("DELETE FROM settings WHERE key = ?1", [key(db, id)?])?;
    Ok(())
}

fn reopen_key(db: &Connection, id: i64, reference: &str) -> CoreResult<String> {
    Ok(format!("{}:reopen:{reference}", key(db, id)?))
}

fn reopen_stamp(db: &Connection, id: i64, reference: &str) -> CoreResult<Option<i64>> {
    Ok(Vault::setting_inner(db, &reopen_key(db, id, reference)?)?
        .and_then(|value| value.parse().ok()))
}

pub(super) fn reopen_requested(db: &Connection, id: i64, reference: &str) -> CoreResult<bool> {
    let deleted = db
        .query_row(
            "SELECT deleted_ms FROM accounts WHERE connection_id = ?1 AND external_ref = ?2",
            params![id, reference],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten();
    Ok(match deleted {
        Some(stamp) => reopen_stamp(db, id, reference)? == Some(stamp),
        None => false,
    })
}

pub(crate) fn account_deleted(db: &Connection, id: i64, account: i64) -> CoreResult<()> {
    let mut rows = load(db, id)?;
    let choice = db.query_row(
        "SELECT external_ref, name, account_number, owner FROM accounts WHERE id = ?1",
        [account],
        |r| {
            Ok(ConnectionAccountChoice {
                account_ref: r.get(0)?,
                name: r.get(1)?,
                number: r.get(2)?,
                owner: r.get(3)?,
                enabled: false,
                pending: false,
                existing_connection: String::new(),
            })
        },
    )?;
    if let Some(row) = rows
        .iter_mut()
        .find(|row| row.account_ref == choice.account_ref)
    {
        *row = choice;
    } else {
        rows.push(choice);
    }
    save(db, id, &rows)
}

fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect()
}

/// FinTS banks may list an entry without an account (#2997). Earlier versions stored it as
/// an account with an empty reference, which no fetch delivers any more: it goes, also from
/// the selection, unless it holds something.
pub(super) fn drop_accountless_entry(
    db: &Connection,
    kind: ConnectorKind,
    id: i64,
    data: &FetchResult,
) -> CoreResult<()> {
    let fints = matches!(
        kind,
        ConnectorKind::FinTsGeneric
            | ConnectorKind::VolksbankKasselGoettingen
            | ConnectorKind::Direkt1822
    );
    // a sync of one account leaves the others alone (`FetchResult::keep_only`); without
    // another account the login would be left with none
    if !fints || data.single_account || !data.accounts.iter().any(|a| !a.external_ref.is_empty()) {
        return Ok(());
    }
    let stored: Option<(i64, bool)> = db
        .query_row(
            "SELECT a.id, a.note <> ''
                 OR EXISTS (SELECT 1 FROM transactions t WHERE t.account_id = a.id AND t.deleted_ms IS NULL)
                 OR EXISTS (SELECT 1 FROM holdings h WHERE h.account_id = a.id)
                 OR EXISTS (SELECT 1 FROM booking_documents d WHERE d.account_id = a.id)
                 OR EXISTS (SELECT 1 FROM document_links l WHERE l.account_id = a.id AND l.deleted_ms IS NULL)
               FROM accounts a
              WHERE a.connection_id = ?1 AND a.external_ref = '' AND a.deleted_ms IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match stored {
        Some((_, true)) => return Ok(()),
        Some((account, false)) => crate::sync_merge::soft_delete_account(db, account)?,
        None => {}
    }
    let mut choices = load(db, id)?;
    let before = choices.len();
    choices.retain(|c| !c.account_ref.is_empty());
    if choices.len() != before {
        save(db, id, &choices)?;
    }
    Ok(())
}

pub(super) fn prepare(
    db: &Connection,
    kind: ConnectorKind,
    id: i64,
    data: &FetchResult,
) -> CoreResult<(HashSet<String>, HashSet<String>)> {
    let mut choices = load(db, id)?;
    // A held-back account this fetch no longer delivers and that was never
    // stored (a card matched to another account since) is dropped.
    let complete =
        (data.accounts_complete && !data.accounts.is_empty()) || data.account_inventory.is_some();
    let mut stale = Vec::new();
    // DAB captures one product at a time; omitted products remain selectable.
    for c in choices
        .iter()
        .filter(|c| c.pending && (kind != ConnectorKind::Dab || !data.single_account || complete))
    {
        let stored: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE connection_id=?1 AND external_ref=?2)",
            params![id, c.account_ref],
            |r| r.get(0),
        )?;
        if !stored
            && !data
                .accounts
                .iter()
                .any(|a| a.external_ref == c.account_ref)
        {
            stale.push(c.account_ref.clone());
        }
    }
    choices.retain(|c| !stale.contains(&c.account_ref));
    let mut visible_deleted = HashSet::new();
    let mut stmt = db.prepare(
        "SELECT a.external_ref, a.deleted_ms, a.deleted_ms > c.created_ms
           FROM accounts a JOIN bank_connections c ON c.id = a.connection_id
          WHERE a.connection_id = ?1 AND a.deleted_ms IS NOT NULL
            AND a.external_ref NOT LIKE 'retired-account:%'",
    )?;
    for row in stmt.query_map([id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, bool>(2)?,
        ))
    })? {
        let (reference, stamp, same_login) = row?;
        let offered = data.account_inventory.as_ref().map_or_else(
            || data.accounts.iter().any(|a| a.external_ref == reference),
            |inventory| inventory.contains(&reference),
        );
        if complete && !offered {
            choices.retain(|c| c.account_ref != reference);
            db.execute(
                "DELETE FROM settings WHERE key = ?1",
                [reopen_key(db, id, &reference)?],
            )?;
        } else if same_login {
            if let Some(c) = choices.iter_mut().find(|c| c.account_ref == reference) {
                c.enabled = reopen_stamp(db, id, &reference)? == Some(stamp);
            }
            visible_deleted.insert(reference);
        }
    }
    let bank_code: String = db.query_row(
        "SELECT bank_code FROM bank_connections WHERE id=?1",
        [id],
        |r| r.get(0),
    )?;
    let bank_name = data.bank_name.as_deref().unwrap_or("");
    for a in &data.accounts {
        if let Some(c) = choices.iter_mut().find(|c| c.account_ref == a.external_ref) {
            c.name = a.name.clone();
            c.number = a.account_number.clone();
            c.owner = a.owner.clone();
            continue;
        }
        let already: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE connection_id=?1 AND external_ref=?2)",
            params![id, a.external_ref],
            |r| r.get(0),
        )?;
        let mut existing = String::new();
        // An imported account with this IBAN, parked on a connection that never
        // synced (the import's own, of any connector, #2283), is not "another
        // connection's account": the fetch takes
        // it over (`moneymoney_db::adopt_account` matches by the same IBAN), so
        // it is not held back for it. Without an IBAN nothing is taken over and
        // the account is held back as before.
        if !already {
            let mut q = db.prepare("SELECT a.iban,a.account_number,a.bank_name,c.bank_code,c.connector,c.display_name FROM accounts a JOIN bank_connections c ON c.id=a.connection_id WHERE a.connection_id<>?1 AND a.deleted_ms IS NULL AND a.archived_unix IS NULL AND a.access_revoked=0 AND c.deleted_ms IS NULL AND a.currency=?2 AND a.kind=?3 AND NOT (a.external_ref LIKE 'moneymoney-db:%' AND c.last_sync_unix IS NULL AND ?4 <> '' AND upper(replace(a.iban, ' ', '')) = ?4) ORDER BY c.id,a.id")?;
            let candidates = q.query_map(
                params![
                    id,
                    a.currency,
                    a.kind.as_str(),
                    crate::iban::normalize_iban(&a.iban)
                ],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                },
            )?;
            for row in candidates {
                let (iban, number, bank, code, connector, name) = row?;
                let same_iban =
                    !normalized(&a.iban).is_empty() && normalized(&a.iban) == normalized(&iban);
                let same_bank = if !bank_code.is_empty() && !code.is_empty() {
                    bank_code == code
                } else {
                    connector == kind.as_str()
                        && !matches!(
                            kind,
                            ConnectorKind::EnableBanking | ConnectorKind::FinTsGeneric
                        )
                        && !bank_name.is_empty()
                        && bank == bank_name
                };
                if same_iban
                    || (same_bank
                        && !normalized(&a.account_number).is_empty()
                        && normalized(&a.account_number) == normalized(&number))
                {
                    existing = name;
                    break;
                }
            }
        }
        let pending = !existing.is_empty() || (data.confirm_new_accounts && !already);
        choices.push(ConnectionAccountChoice {
            account_ref: a.external_ref.clone(),
            name: a.name.clone(),
            number: a.account_number.clone(),
            owner: a.owner.clone(),
            enabled: !pending && !visible_deleted.contains(&a.external_ref),
            pending,
            existing_connection: existing,
        });
    }
    save(db, id, &choices)?;
    let blocked = choices
        .iter()
        .filter(|c| !c.enabled || c.pending)
        .map(|c| c.account_ref.clone())
        .collect();
    let pending = choices
        .iter()
        .filter(|c| c.pending)
        .map(|c| c.account_ref.clone())
        .collect();
    Ok((blocked, pending))
}

/// Whether the login has a choice for this account, held back ones included.
pub(super) fn has_choice(db: &Connection, id: i64, reference: &str) -> CoreResult<bool> {
    Ok(load(db, id)?.iter().any(|c| c.account_ref == reference))
}

/// Takes over an account without asking the user, also when another login has it.
pub(super) fn accept(db: &Connection, id: i64, account: &RemoteAccount) -> CoreResult<()> {
    let mut choices = load(db, id)?;
    choices.push(ConnectionAccountChoice {
        account_ref: account.external_ref.clone(),
        name: account.name.clone(),
        number: account.account_number.clone(),
        owner: account.owner.clone(),
        enabled: true,
        pending: false,
        existing_connection: String::new(),
    });
    save(db, id, &choices)
}

/// External refs of a connection whose fetched data is not stored: switched
/// off or pending in the account selection, archived or deleted accounts.
pub(super) fn skipped_refs(db: &Connection, connection_id: i64) -> CoreResult<Vec<String>> {
    let mut refs: Vec<String> = load(db, connection_id)?
        .into_iter()
        .filter(|c| !c.enabled || c.pending)
        .map(|c| c.account_ref)
        .collect();
    let mut st = db.prepare(
        "SELECT external_ref FROM accounts
          WHERE connection_id = ?1 AND (archived_unix IS NOT NULL OR deleted_ms IS NOT NULL)",
    )?;
    for r in st.query_map([connection_id], |r| r.get::<_, String>(0))? {
        let r = r?;
        if !refs.contains(&r) && !reopen_requested(db, connection_id, &r)? {
            refs.push(r);
        }
    }
    refs.sort();
    Ok(refs)
}

/// Whether the selection of a login leaves out a depot (switched off, not chosen yet or deleted)
/// that is no account in the vault. Only its reference and name tell that it is one: the selection
/// does not keep the kind of an account.
pub(super) fn hides_depot(db: &Connection, connection_id: i64) -> CoreResult<bool> {
    let mut stored = db.prepare(
        "SELECT EXISTS(SELECT 1 FROM accounts
                        WHERE connection_id = ?1 AND external_ref = ?2 AND deleted_ms IS NULL)",
    )?;
    for c in load(db, connection_id)? {
        let depot = [&c.account_ref, &c.name]
            .iter()
            .map(|s| s.to_lowercase())
            .any(|s| s.contains("depot") || s.contains("wertpapier"));
        if (!c.enabled || c.pending)
            && depot
            && !stored.query_row(params![connection_id, c.account_ref], |r| r.get(0))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Deferred browser captures retain the identity of the login that produced them.
pub(crate) struct DeferredAccountFetch {
    pub kind: ConnectorKind,
    pub incarnation: Option<i64>,
    pub data: FetchResult,
}

/// Retain only pending accounts for an immediate replay after the user chooses.
pub(super) fn deferred(data: &FetchResult, pending: &HashSet<String>) -> FetchResult {
    let mut copy = data.clone();
    copy.retain_accounts(|r| pending.contains(r));
    copy.accounts_complete = false;
    copy.account_inventory = None;
    copy.state = None;
    copy.revoked_refs.clear();
    copy.renamed_refs.clear();
    copy.name_updates.clear();
    copy
}

fn choices_on(db: &Connection, connection_id: i64) -> CoreResult<Vec<ConnectionAccountChoice>> {
    // Backfill existing connections, so settings work before their next sync.
    let mut rows = load(db, connection_id)?;
    let mut q=db.prepare("SELECT external_ref,name,account_number,owner FROM accounts WHERE connection_id=?1 AND deleted_ms IS NULL ORDER BY name,id")?;
    for a in q.query_map([connection_id], |r| {
        Ok(ConnectionAccountChoice {
            account_ref: r.get(0)?,
            name: r.get(1)?,
            number: r.get(2)?,
            owner: r.get(3)?,
            enabled: true,
            pending: false,
            existing_connection: String::new(),
        })
    })? {
        let a = a?;
        if !rows.iter().any(|c| c.account_ref == a.account_ref) {
            rows.push(a);
        }
    }
    // An archived account is not fetched, so the list shows it as switched off.
    let mut archived = db.prepare(
        "SELECT external_ref FROM accounts WHERE connection_id=?1 AND deleted_ms IS NULL AND archived_unix IS NOT NULL",
    )?;
    let archived: HashSet<String> = archived
        .query_map([connection_id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut stmt = db.prepare(
        "SELECT external_ref, deleted_ms FROM accounts WHERE connection_id = ?1 AND deleted_ms IS NOT NULL",
    )?;
    let deleted: std::collections::HashMap<String, i64> = stmt
        .query_map([connection_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for c in &mut rows {
        if let Some(stamp) = deleted.get(&c.account_ref) {
            c.enabled = reopen_stamp(db, connection_id, &c.account_ref)? == Some(*stamp);
        } else if archived.contains(&c.account_ref) {
            c.enabled = false;
        }
    }
    Ok(rows)
}

#[uniffi::export]
impl Vault {
    pub fn connection_account_choices(
        &self,
        connection_id: i64,
    ) -> CoreResult<Vec<ConnectionAccountChoice>> {
        let db = self.db()?;
        choices_on(&db, connection_id)
    }
    pub fn connection_account_selection_snapshot(
        &self,
        connection_id: i64,
    ) -> CoreResult<ConnectionAccountSelectionSnapshot> {
        let db = self.db()?;
        Ok(ConnectionAccountSelectionSnapshot {
            choices: choices_on(&db, connection_id)?,
            dab_incarnation: dab_selection_incarnation(&db, connection_id)?,
            archived_refs: archived_refs(&db, connection_id)?,
        })
    }

    /// Save a UI draft only if the DAB access, displayed inventory and selection
    /// state still match. An old draft must not overwrite a newer decision.
    pub fn set_connection_account_choices_from_snapshot(
        self: Arc<Self>,
        connection_id: i64,
        snapshot: ConnectionAccountSelectionSnapshot,
        enabled_refs: Vec<String>,
    ) -> CoreResult<()> {
        self.set_connection_account_choices_inner(connection_id, enabled_refs, Some(snapshot))
    }

    pub fn set_connection_account_choices(
        self: Arc<Self>,
        connection_id: i64,
        enabled_refs: Vec<String>,
    ) -> CoreResult<()> {
        self.set_connection_account_choices_inner(connection_id, enabled_refs, None)
    }
}

impl Vault {
    fn set_connection_account_choices_inner(
        self: Arc<Self>,
        connection_id: i64,
        enabled_refs: Vec<String>,
        snapshot: Option<ConnectionAccountSelectionSnapshot>,
    ) -> CoreResult<()> {
        // The lock precedes both vault and cache locks. A fresh DAB capture
        // cannot commit between removing and replaying an older capture.
        let _capture = self
            .dab_capture_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Keep the choice read, validation, settings write and archive changes
        // under one vault transaction. A delete/re-add cannot reuse the ID or
        // sync key between reading one incarnation and writing another.
        {
            let db = self.db()?;
            let tx = db.unchecked_transaction()?;
            let deleted_dab: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM bank_connections WHERE id=?1 AND connector='dab' AND deleted_ms IS NOT NULL)",
                [connection_id], |r| r.get(0),
            )?;
            if deleted_dab {
                return Err(super::dab::invalid());
            }
            let mut rows = choices_on(&tx, connection_id)?;
            if let Some(snapshot) = snapshot {
                let current = dab_selection_incarnation(&tx, connection_id)?;
                if (current.is_some() || snapshot.dab_incarnation.is_some())
                    && (current != snapshot.dab_incarnation
                        || archived_refs(&tx, connection_id)? != snapshot.archived_refs
                        || rows
                            .iter()
                            .map(|c| (&c.account_ref, c.enabled, c.pending))
                            .collect::<HashSet<_>>()
                            != snapshot
                                .choices
                                .iter()
                                .map(|c| (&c.account_ref, c.enabled, c.pending))
                                .collect::<HashSet<_>>())
                {
                    return Err(CoreError::invalid(crate::i18n::tr(
                        "DAB: Die Kontenauswahl hat sich geändert. Bitte schließen und erneut öffnen.",
                    )));
                }
            }
            if enabled_refs
                .iter()
                .any(|r| !rows.iter().any(|c| &c.account_ref == r))
            {
                return Err(CoreError::invalid("Unknown account selection"));
            }
            // Switching an account off archives it; switching it on reactivates
            // it. Pending products do not yet have an account row to archive.
            for c in &mut rows {
                let enabled = enabled_refs.contains(&c.account_ref);
                if c.enabled != enabled {
                    let deleted = tx.query_row(
                        "SELECT deleted_ms FROM accounts WHERE connection_id = ?1 AND external_ref = ?2",
                        params![connection_id, c.account_ref],
                        |r| r.get::<_, Option<i64>>(0),
                    ).optional()?.flatten();
                    if let Some(stamp) = deleted {
                        let key = reopen_key(&tx, connection_id, &c.account_ref)?;
                        if enabled {
                            tx.execute(
                                "INSERT INTO settings(key, value) VALUES (?1, ?2)
                                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                                params![key, stamp.to_string()],
                            )?;
                        } else {
                            tx.execute("DELETE FROM settings WHERE key = ?1", [key])?;
                        }
                    }
                }
                c.enabled = enabled;
                c.pending = false;
            }
            save(&tx, connection_id, &rows)?;
            let mut q = tx.prepare(
                "SELECT id, external_ref, archived_unix IS NOT NULL FROM accounts WHERE connection_id=?1 AND deleted_ms IS NULL",
            )?;
            let stored = q
                .query_map([connection_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, bool>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(q);
            for (id, account_ref, archived) in stored {
                if let Some(wanted) = rows
                    .iter()
                    .find(|c| c.account_ref == account_ref)
                    .map(|c| !c.enabled)
                    && wanted != archived
                {
                    crate::user_groups::set_account_archived_checked(&tx, id, wanted)?;
                }
            }
            tx.commit()?;
        }
        // Never hold the cache lock while importing (store_fetch also uses it).
        let deferred = self
            .pending_account_fetches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&connection_id);
        let mut entries = deferred.into_iter().flatten();
        while let Some(entry) = entries.next() {
            if let Some(incarnation) = entry.incarnation {
                let result = super::persist::store_dab_fetch_locked(
                    &self,
                    connection_id,
                    incarnation,
                    entry.data.clone(),
                );
                if let Err(error) = result {
                    // Replay succeeded for the earlier entries, so keep only
                    // the failed and unattempted captures of the live login.
                    // If the vault cannot be read, keep the captures for a later
                    // attempt; replay still checks policy and the live incarnation.
                    let db = self.db();
                    let remaining: Vec<_> = std::iter::once(entry)
                        .chain(entries)
                        .filter(|entry| {
                            entry.incarnation.is_some_and(|token| {
                                db.as_ref()
                                    .map(|db| {
                                        super::dab::live_incarnation(db, connection_id, token)
                                            .unwrap_or(true)
                                    })
                                    .unwrap_or(true)
                            })
                        })
                        .collect();
                    if !remaining.is_empty() {
                        self.pending_account_fetches
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .entry(connection_id)
                            .or_default()
                            .extend(remaining);
                    }
                    return Err(error);
                }
            } else {
                super::store_fetch(&self, entry.kind, connection_id, entry.data)?;
            }
        }
        self.checkpoint()?;
        Ok(())
    }
}

#[uniffi::export]
impl Vault {
    /// Demo only (`--demo-sheet account-selection`, screenshots): a second login of the
    /// demo bank that also reaches the shared joint account. Returns its connection id.
    pub fn seed_demo_account_selection(&self) -> CoreResult<i64> {
        let db = self.db()?;
        let (kind, code, symbol, first_name): (String, String, String, String) = db.query_row(
            "SELECT connector, bank_code, sf_symbol, display_name FROM bank_connections
             WHERE deleted_ms IS NULL ORDER BY id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name, bank_code, sf_symbol, last_sync_unix, sync_key, sync_origins)
             VALUES (?1, ?2, 'demo-partner', ?3, ?4, strftime('%s','now') - 600, ?5, json_array(lower(hex(randomblob(16)))))",
            params![kind, format!("{first_name} (Partner)"), code, symbol, crate::sync_merge::key_of_connection(&kind, "demo-partner", &code)],
        )?;
        let id = db.last_insert_rowid();
        let row = |r: &str, name: &str, number: &str, owner: &str, pending: bool| {
            ConnectionAccountChoice {
                account_ref: r.into(),
                name: name.into(),
                number: number.into(),
                owner: owner.into(),
                enabled: !pending,
                pending,
                existing_connection: if pending {
                    first_name.clone()
                } else {
                    String::new()
                },
            }
        };
        let rows = vec![
            row(
                "P1",
                "Girokonto Partner",
                "1002003004",
                "Anna Muster",
                false,
            ),
            row(
                "P2",
                "Tagesgeld Partner",
                "1002003005",
                "Anna Muster",
                false,
            ),
            row(
                "J1",
                "Gemeinschaftskonto",
                "1002003006",
                "Anna Muster, Max Muster",
                true,
            ),
            row("K1", "Kinderdepot", "99135505031", "Mia Muster", true),
        ];
        save(&db, id, &rows)?;
        Ok(id)
    }
    pub fn pending_account_selection_connections(&self) -> CoreResult<Vec<i64>> {
        let db = self.db()?;
        let mut q =
            db.prepare("SELECT id FROM bank_connections WHERE deleted_ms IS NULL ORDER BY id")?;
        let ids = q
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        ids.into_iter()
            .filter_map(|id| match load(&db, id) {
                Ok(c) if c.iter().any(|c| c.pending) => Some(Ok(id)),
                Ok(_) => None,
                Err(e) => Some(Err(e)),
            })
            .collect()
    }
}
