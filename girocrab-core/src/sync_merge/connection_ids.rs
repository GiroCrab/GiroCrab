//! Match bank connections before their account IDs are translated. A creation
//! origin travels with copies. Independent setups can learn one another's
//! origins while their live logins agree, so a later rename or stale snapshot
//! still finds the same row.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, params};

use super::{key_of_connection, successor_connection_key};
use crate::error::{CoreError, CoreResult};

struct Identity {
    id: i64,
    key: String,
    scope: String,
    current: String,
    has_login: bool,
    edited: bool,
    live: bool,
    origins: BTreeSet<String>,
}

fn read(conn: &Connection, schema: &str) -> CoreResult<Vec<Identity>> {
    // includes soft-deleted rows: their creation identities travel with them
    let mut st = conn.prepare(&format!(
        "SELECT id, connector, login_name, bank_code, sync_key, login_ms, deleted_ms, sync_origins
         FROM {schema}.bank_connections ORDER BY deleted_ms IS NOT NULL, id"
    ))?;
    let mut rows = st.query([])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let connector: String = row.get(1)?;
        let login: String = row.get(2)?;
        let bank: String = row.get(3)?;
        let current = key_of_connection(&connector, &login, &bank);
        let scope = key_of_connection(&connector, "", &bank);
        let key = row
            .get::<_, Option<String>>(4)?
            .unwrap_or_else(|| current.clone());
        let origins = decode_origins(&row.get::<_, String>(7)?, &key)?;
        result.push(Identity {
            id: row.get(0)?,
            key,
            has_login: current != scope,
            current,
            scope,
            edited: row.get::<_, i64>(5)? > 0,
            live: row.get::<_, Option<i64>>(6)?.is_none(),
            origins,
        });
    }
    Ok(result)
}

fn decode_origins(data: &str, key: &str) -> CoreResult<BTreeSet<String>> {
    let mut origins: BTreeSet<String> = serde_json::from_str(data)?;
    if origins.is_empty() {
        origins.insert(format!("legacy:{key}"));
    }
    Ok(origins)
}

/// When a local edit folds two equivalent logins, their old snapshots must
/// still recognize the surviving connection after another rename.
pub(crate) fn retain_origins(conn: &Connection, keep: i64, duplicate: i64) -> CoreResult<()> {
    let mut origins = BTreeSet::new();
    for id in [keep, duplicate] {
        let data: String = conn.query_row(
            "SELECT sync_origins FROM bank_connections WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?;
        origins.extend(decode_origins(&data, &super::connection_key(conn, id)?)?);
    }
    conn.execute(
        "UPDATE bank_connections SET sync_origins = ?1 WHERE id = ?2",
        params![serde_json::to_string(&origins)?, keep],
    )?;
    Ok(())
}

pub(super) struct Match {
    pub local_id: Option<i64>,
    pub key: String,
    pub origins: String,
}

struct Group<'a> {
    local: Option<&'a Identity>,
    peer: Option<&'a Identity>,
    key: String,
    edited: bool,
    origins: BTreeSet<String>,
}

impl<'a> Group<'a> {
    fn new(local: Option<&'a Identity>, peer: Option<&'a Identity>) -> Self {
        // Keep a key already disambiguated on another device. For a
        // previously matched setup, prefer the row with more known origins
        // over a stale snapshot. Otherwise prefer the renamed row's key.
        // Ties use synced content, never device-local row IDs.
        let rows = local.into_iter().chain(peer);
        let owner = rows
            .clone()
            .max_by_key(|r| {
                (
                    !r.key.contains('|'),
                    r.origins.len(),
                    r.edited,
                    Reverse(&r.key),
                )
            })
            .expect("a connection group has a member");
        Self {
            local,
            peer,
            key: owner.key.clone(),
            edited: rows.clone().any(|r| r.edited),
            origins: rows.flat_map(|r| r.origins.iter().cloned()).collect(),
        }
    }
}

pub(super) fn plan(conn: &Connection) -> CoreResult<HashMap<i64, Match>> {
    let local = read(conn, "main")?;
    let peer = read(conn, "other")?;
    // A key may change owners within one bank when a login is reused. It
    // must never join data across banks, including incoming tombstones.
    let mut scopes = HashMap::new();
    for row in local.iter().chain(&peer) {
        if let Some(scope) = scopes.insert(&row.key, &row.scope)
            && scope != &row.scope
        {
            return Err(CoreError::invalid(
                "Conflicting banks for the same connection sync key",
            ));
        }
    }
    let mut by_origin = HashMap::new();
    for (i, row) in local.iter().enumerate() {
        for origin in &row.origins {
            by_origin.entry(origin).or_insert(i);
        }
    }

    // Reserve all known copies first. A stale copy's former login must not
    // claim a newly created access that now uses that login.
    let mut pairs = vec![None; peer.len()];
    let mut claimed = HashSet::new();
    for (i, row) in peer.iter().enumerate() {
        for origin in &row.origins {
            if let Some(&j) = by_origin.get(origin) {
                if local[j].scope != row.scope {
                    return Err(CoreError::invalid(
                        "Conflicting banks for the same connection origin",
                    ));
                }
                if pairs[i].is_some_and(|prior| prior != j) {
                    return Err(CoreError::invalid(
                        "Connection origins refer to multiple local rows",
                    ));
                }
                pairs[i] = Some(j);
                claimed.insert(j);
            }
        }
    }
    // An independent creation is evidence of equivalence only at the same
    // current login. Two different edits without a shared origin are
    // ambiguous; keeping both avoids moving bookings between accesses.
    let mut by_login = HashMap::<_, Vec<usize>>::new();
    for (j, row) in local.iter().enumerate() {
        by_login.entry(&row.current).or_default().push(j);
    }
    for (row, pair) in peer.iter().zip(&mut pairs) {
        if pair.is_some() {
            continue;
        }
        let Some(candidates) = by_login.get(&row.current) else {
            continue;
        };
        if let Some(&j) = candidates.iter().find(|&&j| {
            let other = &local[j];
            !claimed.contains(&j)
                && other.scope == row.scope
                && ((row.has_login && row.live && other.live) || row.key == other.key)
        }) {
            *pair = Some(j);
            claimed.insert(j);
        }
    }

    let mut groups: Vec<_> = peer
        .iter()
        .zip(pairs)
        .map(|(p, j)| Group::new(j.map(|j| &local[j]), Some(p)))
        .collect();
    groups.extend(
        local
            .iter()
            .enumerate()
            .filter(|(j, _)| !claimed.contains(j))
            .map(|(_, l)| Group::new(Some(l), None)),
    );

    // Two genuinely different accesses can have been assigned the very same
    // creation key offline. As on local reuse, the renamed one keeps it.
    groups.sort_by(|a, b| (&a.key, !a.edited, &a.origins).cmp(&(&b.key, !b.edited, &b.origins)));
    let mut reserved: HashSet<_> = groups.iter().map(|g| g.key.clone()).collect();
    let mut owners: HashMap<String, &BTreeSet<String>> = HashMap::new();
    for group in &mut groups {
        if let Some(known) = owners.get(&group.key) {
            if known.is_disjoint(&group.origins) {
                loop {
                    group.key = successor_connection_key(&group.key);
                    if reserved.insert(group.key.clone()) {
                        break;
                    }
                }
            }
        } else {
            owners.insert(group.key.clone(), &group.origins);
        }
    }

    let mut result = HashMap::new();
    for g in groups {
        let origins = serde_json::to_string(&g.origins)?;
        if let Some(l) = g.local
            && (l.key != g.key || l.origins != g.origins)
        {
            conn.execute(
                "UPDATE bank_connections SET sync_key = ?2, sync_origins = ?3 WHERE id = ?1",
                params![l.id, g.key, origins],
            )?;
        }
        if let Some(p) = g.peer {
            result.insert(
                p.id,
                Match {
                    local_id: g.local.map(|l| l.id),
                    key: g.key,
                    origins,
                },
            );
        }
    }
    Ok(result)
}
