//! PayPal API credentials per bank login (#1846).
//!
//! REST app (`paypal.client_id` / `paypal.client_secret`) and API signature
//! (`paypal.api_username` / `paypal.api_password` / `paypal.api_signature`)
//! used to be one global set, so two PayPal logins (e.g. one account in EUR,
//! one in USD) both fetched the account of whichever credentials were stored
//! last. A login can now carry its own set (`paypal.<field>.conn.<id>`). The
//! global set stays the default for logins without one. The front end gives the
//! logins already set up their set before it stores the default for a new one.

use rusqlite::{Connection, params};
use std::collections::HashMap;
use zeroize::Zeroizing;

use crate::error::CoreResult;
use crate::secret::SecretString;
use crate::vault::Vault;

/// Global (default) credential keys; a login's own set adds `.conn.<id>`.
pub(crate) const KEYS: [&str; 5] = [
    "paypal.client_id",
    "paypal.client_secret",
    "paypal.api_username",
    "paypal.api_password",
    "paypal.api_signature",
];

/// Settings key of `key` in the login's own set.
pub(crate) fn own_key(key: &str, connection_id: i64) -> String {
    format!("{key}.conn.{connection_id}")
}

/// Non-empty values of the credential keys (named by `key_of`), by global key.
fn values(
    db: &Connection,
    key_of: impl Fn(&str) -> String,
) -> CoreResult<Vec<(&'static str, Zeroizing<String>)>> {
    let mut out = Vec::new();
    for key in KEYS {
        if let Some(v) = Vault::setting_inner(db, &key_of(key))?
            && !v.trim().is_empty()
        {
            out.push((key, Zeroizing::new(v)));
        }
    }
    Ok(out)
}

fn own_set(
    db: &Connection,
    connection_id: i64,
) -> CoreResult<Vec<(&'static str, Zeroizing<String>)>> {
    values(db, |k| own_key(k, connection_id))
}

/// Puts the login's own credentials under the global keys of a sync context.
/// An own set replaces the whole default set, so a REST app of the default
/// never mixes with the login's API signature or the other way round.
pub(crate) fn overlay(
    db: &Connection,
    connection_id: i64,
    settings: &mut HashMap<String, SecretString>,
) -> CoreResult<()> {
    let own = own_set(db, connection_id)?;
    if own.is_empty() {
        return Ok(());
    }
    for key in KEYS {
        settings.remove(key);
    }
    for (key, v) in own {
        settings.insert(key.to_string(), SecretString::new(v.to_string()));
    }
    Ok(())
}

/// Removes a deleted login's own credentials.
pub(crate) fn forget(db: &Connection, connection_id: i64) -> CoreResult<()> {
    for key in KEYS {
        db.execute(
            "DELETE FROM settings WHERE key = ?1",
            params![own_key(key, connection_id)],
        )?;
    }
    Ok(())
}

/// Duplicate login `from` is merged into `keep`: `keep` takes over `from`'s
/// own credentials unless it has some, then `from`'s are removed.
pub(crate) fn merge_into(db: &Connection, keep: i64, from: i64) -> CoreResult<()> {
    if own_set(db, keep)?.is_empty() {
        for (key, v) in own_set(db, from)? {
            Vault::set_setting_inner(db, &own_key(key, keep), &v)?;
        }
    }
    forget(db, from)
}

#[cfg(test)]
mod tests;
