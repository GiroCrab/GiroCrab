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
    label_only: bool,
    login_ms: i64,
    live: bool,
    origins: BTreeSet<String>,
}

fn read(conn: &Connection, schema: &str) -> CoreResult<Vec<Identity>> {
    // includes soft-deleted rows: their creation identities travel with them
    let mut st = conn.prepare(&format!(
        "SELECT id, connector, login_name, bank_code, sync_key, login_ms, deleted_ms, sync_origins, created_ms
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
        let origins = decode_origins(&row.get::<_, String>(7)?, &key, row.get(8)?)?;
        result.push(Identity {
            id: row.get(0)?,
            key,
            has_login: current != scope,
            label_only: connector == "dab",
            current,
            scope,
            login_ms: row.get(5)?,
            live: row.get::<_, Option<i64>>(6)?.is_none(),
            origins,
        });
    }
    Ok(result)
}

fn decode_origins(data: &str, key: &str, created: i64) -> CoreResult<BTreeSet<String>> {
    let mut origins: BTreeSet<String> = serde_json::from_str(data)?;
    if origins.is_empty() {
        origins.insert(format!("v65:{created}:{key}"));
    }
    Ok(origins)
}

/// When a local edit folds two equivalent logins, their old snapshots must
/// still recognize the surviving connection after another rename.
pub(crate) fn retain_origins(conn: &Connection, keep: i64, duplicate: i64) -> CoreResult<()> {
    let mut origins = BTreeSet::new();
    for id in [keep, duplicate] {
        let (data, created): (String, i64) = conn.query_row(
            "SELECT sync_origins, created_ms FROM bank_connections WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        origins.extend(decode_origins(
            &data,
            &super::connection_key(conn, id)?,
            created,
        )?);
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
    /// The peer folded the local row with an access this device does not know.
    pub folded_elsewhere: bool,
    pub partial_peer_deletion: bool,
    pub partial_local_deletion: bool,
}

struct Group<'a> {
    scope: &'a str,
    local: Option<&'a Identity>,
    peers: Vec<&'a Identity>,
    key: String,
    edited: bool,
    origins: BTreeSet<String>,
}

impl<'a> Group<'a> {
    fn new(local: Option<&'a Identity>, peers: Vec<&'a Identity>) -> Self {
        // Keep a key already disambiguated on another device. For a
        // previously matched setup, prefer the row with more known origins
        // over a stale snapshot. Otherwise prefer the renamed row's key.
        // Ties use synced content, never device-local row IDs.
        let rows = local.into_iter().chain(peers.iter().copied());
        let owner = rows
            .clone()
            .max_by_key(|r| {
                (
                    !r.key.contains('|'),
                    r.origins.len(),
                    r.login_ms > 0,
                    Reverse(&r.key),
                )
            })
            .expect("a connection group has a member");
        let key = owner.key.clone();
        let edited = rows.clone().any(|r| r.login_ms > 0);
        let origins = rows.flat_map(|r| r.origins.iter().cloned()).collect();
        Self {
            scope: &owner.scope,
            local,
            peers,
            key,
            edited,
            origins,
        }
    }
}

/// Fold only rows linked by explicit origin evidence. A peer can already
/// know that two connections were one access while this device still has both.
fn fold_shared_origins(
    conn: &Connection,
    local: &[Identity],
    peer: &[Identity],
) -> CoreResult<bool> {
    let mut by_origin = HashMap::new();
    for row in local {
        for origin in &row.origins {
            by_origin.entry((&row.scope, origin)).or_insert(row);
        }
    }
    for remote in peer {
        let mut matches: Vec<_> = remote
            .origins
            .iter()
            .filter_map(|origin| by_origin.get(&(&remote.scope, origin)).copied())
            .collect();
        matches.sort_by_key(|r| {
            (
                !r.live,
                Reverse(r.login_ms),
                Reverse(&r.current),
                &r.key,
                r.id,
            )
        });
        matches.dedup_by_key(|r| r.id);
        if matches.len() > 1 {
            let keep = matches[0];
            // The peer renames the kept row: the secrets of the duplicate that has this login
            // count. Without one, nothing tells which of several logins it was.
            let renames = remote.current != keep.current
                && (remote.login_ms, &remote.current) > (keep.login_ms, &keep.current);
            let mut others = matches[1..].iter();
            let owner = others.find(|r| renames && r.live && r.current == remote.current);
            if renames && matches.iter().any(|r| r.current != keep.current) {
                let owner = owner.map(|r| r.id);
                crate::vault::connections::forget_former_login(conn, keep.id, owner)?;
            }
            let current = owner.map_or(&keep.current, |r| &r.current);
            for duplicate in &matches[1..] {
                if !duplicate.live || duplicate.current != *current {
                    crate::vault::Vault::purge_connection_secrets(conn, duplicate.id)?;
                }
                crate::vault::connections::fold_duplicate_connection(conn, keep.id, duplicate.id)?;
            }
            return Ok(true);
        }
    }
    Ok(false)
}

/// A remote login edit may only become a duplicate after its timestamp wins.
/// Translate every incoming account reference to the surviving local connection.
/// `renamed`: the local rows that got another login in this merge.
pub(super) fn fold_merged_logins(
    conn: &Connection,
    map: &mut HashMap<i64, i64>,
    renamed: &HashSet<i64>,
) -> CoreResult<()> {
    let mut rows = read(conn, "main")?;
    rows.retain(|r| r.live && r.has_login && !r.label_only);
    rows.sort_by(|a, b| {
        (Reverse(a.login_ms), &a.key, a.id).cmp(&(Reverse(b.login_ms), &b.key, b.id))
    });
    let touched: HashSet<_> = map.values().copied().collect();
    let mut groups = HashMap::<_, Vec<&Identity>>::new();
    for row in &rows {
        groups
            .entry((&row.scope, &row.current))
            .or_default()
            .push(row);
    }
    let mut replacements = HashMap::new();
    for group in groups.values() {
        let keep = group[0];
        if keep.login_ms == 0 || !group.iter().any(|row| touched.contains(&row.id)) {
            continue;
        }
        let owner = group.iter().find(|r| !renamed.contains(&r.id));
        let owner = owner.unwrap_or(&keep).id;
        for row in group {
            if row.id != owner && renamed.contains(&row.id) {
                crate::vault::connections::forget_former_login(conn, row.id, Some(owner))?;
            }
        }
        for duplicate in &group[1..] {
            crate::vault::connections::fold_duplicate_connection(conn, keep.id, duplicate.id)?;
            replacements.insert(duplicate.id, keep.id);
        }
    }
    for id in map.values_mut() {
        if let Some(keep) = replacements.get(id) {
            *id = *keep;
        }
    }
    Ok(())
}

pub(super) fn plan(conn: &Connection) -> CoreResult<HashMap<i64, Match>> {
    let mut local = read(conn, "main")?;
    let peer = read(conn, "other")?;
    // A key may change owners within one bank when a login is reused. It
    // must never join data across banks, including incoming tombstones.
    while fold_shared_origins(conn, &local, &peer)? {
        local = read(conn, "main")?;
    }
    let mut by_origin = HashMap::new();
    for (i, row) in local.iter().enumerate() {
        for origin in &row.origins {
            by_origin.entry((&row.scope, origin)).or_insert(i);
        }
    }

    // Reserve all known copies first. A stale copy's former login must not
    // claim a newly created access that now uses that login.
    let mut pairs = vec![None; peer.len()];
    let mut claimed = HashSet::new();
    for (i, row) in peer.iter().enumerate() {
        for origin in &row.origins {
            if let Some(&j) = by_origin.get(&(&row.scope, origin)) {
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
        // DAB's display label and legacy label-derived key cannot prove
        // bank identity. Only the shared creation origins above can match it.
        if pair.is_some() || row.label_only {
            continue;
        }
        let Some(candidates) = by_login.get(&row.current) else {
            continue;
        };
        if let Some(&j) = candidates.iter().find(|&&j| {
            let other = &local[j];
            !claimed.contains(&j)
                && !other.label_only
                && other.scope == row.scope
                && ((row.has_login && row.live && other.live) || row.key == other.key)
        }) {
            *pair = Some(j);
            claimed.insert(j);
        }
    }

    // All incoming aliases of one local row share its key and the full
    // union of origins, including origins first seen in different peer rows.
    let mut peers_by_local = vec![Vec::new(); local.len()];
    let mut groups = Vec::new();
    for (row, pair) in peer.iter().zip(pairs) {
        if let Some(j) = pair {
            peers_by_local[j].push(row);
        } else {
            groups.push(Group::new(None, vec![row]));
        }
    }
    groups.extend(
        local
            .iter()
            .zip(peers_by_local)
            .map(|(row, peers)| Group::new(Some(row), peers)),
    );

    // Two genuinely different accesses can have been assigned the very same
    // creation key offline. As on local reuse, the renamed one keeps it.
    groups.sort_by(|a, b| {
        (&a.key, !a.edited, a.scope, &a.origins).cmp(&(&b.key, !b.edited, b.scope, &b.origins))
    });
    let mut reserved: HashSet<_> = groups.iter().map(|g| g.key.clone()).collect();
    let mut owners: HashMap<String, (&str, &BTreeSet<String>)> = HashMap::new();
    for group in &mut groups {
        if let Some(&(scope, known)) = owners.get(&group.key) {
            if scope != group.scope || known.is_disjoint(&group.origins) {
                loop {
                    group.key = successor_connection_key(&group.key);
                    if reserved.insert(group.key.clone()) {
                        break;
                    }
                }
            }
        } else {
            owners.insert(group.key.clone(), (group.scope, &group.origins));
        }
    }

    let unchanged: HashSet<_> = groups
        .iter()
        .filter_map(|g| {
            g.local
                .filter(|l| l.live && l.key == g.key)
                .map(|l| l.key.as_str())
        })
        .collect();
    let moves = groups.iter().filter_map(|g| {
        g.local
            .filter(|l| l.live && l.key != g.key && !unchanged.contains(l.key.as_str()))
            .map(|l| (l.key.as_str(), g.key.as_str()))
    });
    crate::connectors::account_selection::move_keys(conn, moves)?;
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
        // Deleting just one former alias must not delete the whole folded
        // access. A deletion covering every known origin still propagates.
        let deleted_peer_origins: BTreeSet<_> = g
            .peers
            .iter()
            .filter(|p| !p.live)
            .flat_map(|p| p.origins.iter().cloned())
            .collect();
        for p in g.peers {
            result.insert(
                p.id,
                Match {
                    local_id: g.local.map(|l| l.id),
                    key: g.key.clone(),
                    origins: origins.clone(),
                    folded_elsewhere: g.local.is_some_and(|l| !p.origins.is_subset(&l.origins)),
                    partial_peer_deletion: !p.live
                        && g.local.is_some_and(|l| {
                            l.live
                                && p.origins.is_subset(&l.origins)
                                && !l.origins.is_subset(&deleted_peer_origins)
                        }),
                    partial_local_deletion: p.live
                        && g.local.is_some_and(|l| {
                            !l.live && l.origins != p.origins && l.origins.is_subset(&p.origins)
                        }),
                },
            );
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Vault;

    fn identity(id: i64, current: &str, live: bool, login_ms: i64, origins: &[&str]) -> Identity {
        Identity {
            id,
            key: "fints:12345678".into(),
            scope: "fints:12345678".into(),
            current: current.into(),
            has_login: true,
            label_only: false,
            login_ms,
            live,
            origins: origins.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// Another device knows two rows as one access, but here they still have different user
    /// names: the PIN, key file and TAN medium of the one must not reach the other.
    #[test]
    fn another_users_secrets_do_not_reach_the_kept_login() {
        let p = crate::test_support::thread_temp_path("fold-other-user.db");
        let v = Vault::open(p.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
        v.db()
            .unwrap()
            .execute_batch(
                "INSERT INTO bank_connections(id, connector, display_name, login_name) VALUES
               (1, 'fints:12345678', 'Bank', 'max'), (2, 'fints:12345678', 'Bank', 'erika');",
            )
            .unwrap();
        v.set_connection_pin(2, Some("erikas-pin".into())).unwrap();
        for (key, value) in [
            ("fints.rah10.private.2", "erikas-key"),
            ("fints.tan_medium.2", "Erikas Telefon"),
        ] {
            v.set_setting(key.into(), value.into()).unwrap();
        }
        let local = vec![
            identity(1, "max", true, 10, &["a"]),
            identity(2, "erika", true, 0, &["b"]),
        ];
        let peer = vec![identity(99, "max", true, 0, &["a", "b"])];
        assert!(fold_shared_origins(&v.db().unwrap(), &local, &peer).unwrap());
        for part in ["pin.conn", "fints.rah10.private", "fints.tan_medium"] {
            for id in [1, 2] {
                let key = format!("{part}.{id}");
                assert_eq!(v.get_setting(key.clone()).unwrap(), None, "{key}");
            }
        }
        let _ = std::fs::remove_file(p);
    }
}
