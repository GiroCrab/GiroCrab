//! What a restore would replace, and the check that the user confirmed exactly that (#4049).
//! A vault without accounts is not an empty vault: it may hold categories, rules, tags,
//! documents and more.

use rusqlite::Connection;

use super::DEVICE_SETTINGS_WHERE;
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::vault::{KNOWN_SETTINGS, Vault};

/// The user's own data in this vault, all of which a restore replaces (#4049). Deleted rows,
/// the untouched starter categories and rules, caches and display settings do not count.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RestorePreview {
    /// Whether there is anything to lose: ask before restoring.
    pub needs_confirmation: bool,
    pub accounts: u32,
    pub bookings: u32,
    /// 0 while the categories and rules are still the untouched starter set.
    pub categories: u32,
    pub rules: u32,
    pub tags: u32,
    /// Stored documents and linked receipts.
    pub documents: u32,
    /// Anything else, for example bank connections without accounts, subscriptions, templates,
    /// own merchants or the user's own API credentials.
    pub other: bool,
    /// The state these figures belong to, for `restore_confirmed_backup`.
    pub state: String,
}

/// Rows of the user's that need no account, with the condition for a live one. What hangs on
/// an account or a booking goes with it and is not listed.
const OTHER: [(&str, &str); 14] = [
    ("account_groups", "builtin_role IS NULL"),
    ("asset_prices", "source = 'manual'"),
    ("bank_connections", "deleted_ms IS NULL"),
    ("custom_merchants", "deleted_ms IS NULL"),
    ("hidden_recipients", "hidden = 1"),
    ("merchant_domain_overrides", "1"),
    ("merchant_switches", "enabled = 0"),
    ("recurring_series", "1"),
    ("security_classifications", "1"),
    ("security_prices", "price_micros > 0"), // `preview` looks at what a removal left
    ("security_symbols", "symbol <> ''"),
    // subscriptions entered by hand and contract details of the apps, unless emptied again
    // (v1 counts only without v2, as in the apps)
    (
        "settings",
        "(key = 'subscriptions.v2' OR key = 'subscriptions.v1'
                AND NOT EXISTS (SELECT 1 FROM settings WHERE key = 'subscriptions.v2'))
            AND value NOT IN ('', '{}', '{\"entries\":{},\"manual\":[]}')",
    ),
    ("transfer_templates", "1"),
    ("user_groups", "deleted_ms IS NULL"),
];

/// Groups of [`KNOWN_SETTINGS`] that only say how the app shows or fetches things.
const PREFERENCE_GROUPS: [&str; 2] = ["Händler-Logos", "Allgemein"];

/// Whether the user entered access data for a bank or service, such as an API key. What
/// a restore keeps on this device (`DEVICE_SETTINGS_WHERE`) is not lost and does not count.
fn has_own_access_data(conn: &Connection) -> CoreResult<bool> {
    let mut stmt = conn.prepare(&format!(
        "SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1 AND value NOT IN ('', ?2)
            AND NOT ({DEVICE_SETTINGS_WHERE}))"
    ))?;
    for (key, _, _, group, _, default) in KNOWN_SETTINGS {
        if !PREFERENCE_GROUPS.contains(group) && stmt.query_row([key, default], |r| r.get(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn preview(conn: &Connection) -> CoreResult<RestorePreview> {
    let count = |table: &str, live: &str| -> CoreResult<u32> {
        Ok(conn.query_row(
            &format!("SELECT count(*) FROM {table} WHERE {live}"),
            [],
            |r| r.get(0),
        )?)
    };
    let live = "deleted_ms IS NULL";
    // the import from another app may replace a changed financial role, a restore asks
    let starter = crate::demo::is_untouched_starter(conn)?
        && count("categories", "role_ms > 0 AND deleted_ms IS NULL")? == 0;
    let own = |table| if starter { Ok(0) } else { count(table, live) };
    let mut p = RestorePreview {
        accounts: count("accounts", live)?,
        bookings: count("transactions", live)?,
        categories: own("categories")?,
        rules: own("rules")?,
        tags: count("tags", live)?,
        documents: count("booking_documents", "1")? + count("document_links", live)?,
        other: has_own_access_data(conn)?,
        ..Default::default()
    };
    for (table, live) in OTHER {
        let found = conn.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE {live})"),
            [],
            |r| r.get(0),
        )?;
        p.other = p.other
            || found && (table != "security_prices" || crate::security_prices::any_stored(conn)?);
    }
    p.needs_confirmation = p.other
        || [
            p.accounts,
            p.bookings,
            p.categories,
            p.rules,
            p.tags,
            p.documents,
        ]
        .iter()
        .any(|n| *n > 0);
    Ok(p)
}

impl Vault {
    /// Refuses a restore that would replace data the user was not shown: nothing or another
    /// state than `confirmed` was confirmed. `conn` is this vault's connection, held until the
    /// data is replaced, so nothing changes after the check.
    pub(super) fn check_restore(&self, conn: &Connection, confirmed: &str) -> CoreResult<()> {
        if self.data_stamp(conn).token() == confirmed || !preview(conn)?.needs_confirmation {
            return Ok(());
        }
        Err(CoreError::invalid(tr(
            "Die Daten in diesem Tresor haben sich inzwischen geändert. Es wurde nichts ersetzt. Bitte prüfen Sie die Angaben und bestätigen Sie erneut.",
        )))
    }
}

#[uniffi::export]
impl Vault {
    /// What a restore would replace here. Show it before restoring when `needs_confirmation`
    /// is set, and pass its `state` to `restore_confirmed_backup`.
    pub fn restore_preview(&self) -> Result<RestorePreview, CoreError> {
        let conn = self.db()?;
        let state = self.data_stamp(&conn).token();
        Ok(RestorePreview {
            state,
            ..preview(&conn)?
        })
    }
}

#[cfg(test)]
mod tests;
