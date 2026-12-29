//! DAB Tradingcenter. WebKit owns login, cookies and TAN. Only one selected
//! product at a time crosses the bridge, with its bank-provided identifier.
use super::{FetchResult, RemoteAccount, RemoteHolding, RemoteTransaction, SyncSummary};
use crate::{
    error::{CoreError, CoreResult},
    i18n::tr,
    models::{AccountKind, ConnectorKind, Holding},
    sync_log::{SyncLogOutcome, SyncLogSource},
    vault::Vault,
};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::Deserialize;
use std::{collections::HashSet, sync::Arc};

// The browser UI is now included; expose DAB only on macOS.
// Shared vaults can still contain DAB data, but new browser captures require this flag.
pub(crate) const AVAILABLE: bool = cfg!(target_os = "macos");

pub(crate) fn unavailable() -> CoreError {
    CoreError::InvalidInput {
        message: tr("Der DAB-Abruf ist in dieser Version nicht verfügbar.").into(),
    }
}

pub(super) fn invalid() -> CoreError {
    CoreError::InvalidInput{message:tr("DAB: Konto, Datum oder Beträge nicht eindeutig. Bitte die vollständige aktuelle Übersicht öffnen.").into()}
}
#[derive(Deserialize)]
struct Capture {
    product: String,
    currency: Option<String>,
    number: String,
    balance: String,
    date: String,
    opening: String,
    rows: Vec<Vec<String>>,
}
fn decimal(raw: &str) -> CoreResult<Decimal> {
    let s = raw.trim().replace('−', "-");
    let s = s.strip_suffix(" EUR").unwrap_or(&s);
    let unsigned = s.strip_prefix(['+', '-']).unwrap_or(s).trim_start();
    let (whole, frac) = unsigned.split_once(',').unwrap_or((unsigned, ""));
    let parts: Vec<_> = whole.split('.').collect();
    if s.len() > 28
        || whole.is_empty()
        || frac.len() > 8
        || (s.contains(',') && frac.is_empty())
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || (parts.len() > 1 && parts[0].len() > 3)
        || parts.iter().enumerate().any(|(i, x)| {
            x.is_empty() || (i > 0 && x.len() != 3) || !x.bytes().all(|b| b.is_ascii_digit())
        })
    {
        return Err(invalid());
    }
    let mut value = Decimal::from_str_exact(&unsigned.replace('.', "").replace(',', "."))
        .map_err(|_| invalid())?;
    if s.starts_with('-') {
        value = -value;
    }
    Ok(value)
}
fn cents(s: &str) -> CoreResult<i64> {
    let d = decimal(s)?;
    if d.scale() != 2 || d.abs() >= Decimal::from(1_000_000_000_000_i64) {
        return Err(invalid());
    }
    (d * Decimal::from(100)).to_i64().ok_or_else(invalid)
}
fn iso(s: &str) -> CoreResult<String> {
    let date = jiff::civil::Date::strptime("%d.%m.%Y", s).map_err(|_| invalid())?;
    Ok(date.to_string())
}
fn snapshot(json: &str) -> CoreResult<FetchResult> {
    if json.len() > 16_000_000 {
        return Err(invalid());
    }
    let input: Capture = serde_json::from_str(json).map_err(|_| invalid())?;
    let depot = match input.product.as_str() {
        "depot" => true,
        "cash" => false,
        _ => return Err(invalid()),
    };
    if !(6..=16).contains(&input.number.len())
        || !input.number.bytes().all(|b| b.is_ascii_digit())
        || input.rows.len() > 5000
    {
        return Err(invalid());
    }
    let currency = match (depot, input.currency.as_deref()) {
        (true, None | Some("EUR")) => "EUR",
        (false, Some(c))
            if c.len() == 3
                && c.bytes().all(|b| b.is_ascii_uppercase())
                && !input.opening.contains("EUR")
                && !input.balance.contains("EUR") =>
        {
            c
        }
        _ => return Err(invalid()),
    };
    // Preserve existing EUR identities while separating currency subaccounts.
    let key = if currency == "EUR" {
        format!("{}:{}", input.product, input.number)
    } else {
        format!("cash:{currency}:{}", input.number)
    };
    let balance = cents(&input.balance)?;
    let date = if depot {
        crate::dates::today().to_string()
    } else {
        iso(&input.date)?
    };
    // The closing balance date becomes the stale-snapshot cutoff. Never
    // persist a future date, even if the arithmetic otherwise reconciles.
    if !depot && date > crate::dates::today_iso() {
        return Err(invalid());
    }
    let mut result = FetchResult {
        bank_name: Some("DAB BNP Paribas".into()),
        single_account: true,
        ..Default::default()
    };
    let mut sum = if depot { 0 } else { cents(&input.opening)? };
    let mut seen = HashSet::new();
    for row in &input.rows {
        if row.iter().any(|s| s.len() > 32768) {
            return Err(invalid());
        }
        if depot {
            if row.len() != 13
                || row[0].is_empty()
                || row[1].len() != 6
                || !row[1]
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                || !seen.insert(&row[1])
            {
                return Err(invalid());
            }
            let nominal = row[2].ends_with(" EUR");
            let units = row[2].strip_suffix(" EUR").unwrap_or(&row[2]);
            if units.contains(char::is_whitespace)
                || (nominal && (row[3] != "Anleihe" || row[9] != "EUR"))
            {
                return Err(invalid());
            }
            let qty = decimal(units)?;
            if qty <= Decimal::ZERO || qty >= Decimal::from(1_000_000_000_000_i64) {
                return Err(invalid());
            }
            let value = cents(&row[10])?;
            // Only positive positions are supported. A loss is not a negative market value.
            if value < 0 {
                return Err(invalid());
            }
            // Only a genuinely absent figure may fall back to another source.
            let blank = |raw: &str| matches!(raw.trim(), "" | "-" | "–" | "—");
            let profit = if blank(&row[11]) {
                None
            } else {
                Some(cents(&row[11])?)
            };
            let per_unit = |v: i64| {
                (Decimal::from(v) * Decimal::from(if nominal { 100 } else { 1 }))
                    .checked_div(qty)
                    .and_then(|n| n.round().to_i64())
                    .ok_or_else(invalid)
            };
            let native = |i: usize| -> CoreResult<Option<i64>> {
                if blank(&row[i]) {
                    return Ok(None);
                }
                Ok(Some(
                    decimal(&row[i])?
                        .checked_mul(Decimal::from(100))
                        .and_then(|n| n.round().to_i64())
                        .ok_or_else(invalid)?,
                ))
            };
            let fx = row[9] != "EUR";
            if row[9].len() != 3 || !row[9].bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(invalid());
            }
            let purchase = if row[7] == "EUR" { native(5)? } else { None };
            let purchase = match (purchase, profit) {
                (Some(p), _) => p,
                (None, Some(p)) => per_unit(value - p)?,
                _ => 0,
            };
            result.holdings.push(RemoteHolding {
                account_ref: key.clone(),
                direct_crypto: false,
                classification: crate::asset_classification::from_labels(
                    match row[3].as_str() {
                        "Anleihe" => "Anleihen",
                        "Aktie" => "Aktien",
                        label => label,
                    },
                    &row[3],
                ),
                holding: Holding {
                    wkn: row[1].clone(),
                    name: row[0].clone(),
                    quantity: qty.to_f64().ok_or_else(invalid)?,
                    value_cents: value,
                    // DAB reports the quote per 100 nominal. The bank value may
                    // reflect a redemption factor absent from the table.
                    current_price_cents: if nominal {
                        native(8)?.ok_or_else(invalid)?
                    } else {
                        per_unit(value)?
                    },
                    purchase_price_cents: purchase,
                    profit_loss_purchase_cents: profit,
                    currency: if fx { row[9].clone() } else { String::new() },
                    native_price_cents: if fx { native(8)? } else { None },
                    native_purchase_price_cents: if fx && row[7] == row[9] {
                        native(5)?
                    } else {
                        None
                    },
                    ..Default::default()
                },
            });
            sum = sum.checked_add(value).ok_or_else(invalid)?;
        } else {
            if row.len() != 6 || row[1].contains("EUR") || row[5].trim().is_empty() {
                return Err(invalid());
            }
            let value = cents(&row[1])?;
            sum = sum.checked_add(value).ok_or_else(invalid)?;
            let booking_date = iso(&row[0])?;
            // A value date may follow the closing date (weekend, settlement), but not by months.
            let value_date = iso(&row[3])?;
            let latest_value_date = date
                .parse::<jiff::civil::Date>()
                .ok()
                .and_then(|d| d.checked_add(jiff::Span::new().days(31)).ok())
                .ok_or_else(invalid)?
                .to_string();
            if booking_date > date || value_date > latest_value_date {
                return Err(invalid());
            }
            result.transactions.push(RemoteTransaction {
                account_ref: key.clone(),
                booking_date,
                value_date,
                amount_cents: value,
                currency: currency.into(),
                counterparty: row[4].clone(),
                purpose: row[2].clone(),
                booking_text: row[5].clone(),
                ..Default::default()
            });
        }
    }
    if sum != balance {
        return Err(invalid());
    }
    if depot {
        result.holdings_fetched.push(key.clone())
    }
    result.accounts.push(RemoteAccount {
        external_ref: key,
        name: if depot {
            "DAB Depot".into()
        } else if currency == "EUR" {
            "DAB Verrechnungskonto".into()
        } else {
            format!("DAB Verrechnungskonto {currency}")
        },
        owner: String::new(),
        iban: String::new(),
        account_number: input.number,
        currency: currency.into(),
        kind: if depot {
            AccountKind::Brokerage
        } else {
            AccountKind::Checking
        },
        balance_cents: balance,
        balance_date: date,
    });
    Ok(result)
}
/// DAB labels identify a local access, not a bank principal. Reject reuse in
/// public creation and edit operations, while leaving importer matching idempotent.
pub(crate) fn check_access_label(
    db: &rusqlite::Connection,
    label: &str,
    except: Option<i64>,
) -> CoreResult<()> {
    let normalized = label.trim().to_lowercase();
    if normalized.is_empty() {
        return Ok(());
    }
    let mut query = db.prepare("SELECT login_name FROM bank_connections WHERE connector='dab' AND deleted_ms IS NULL AND id IS NOT ?1")?;
    for existing in query.query_map([except], |r| r.get::<_, String>(0))? {
        if existing?.trim().to_lowercase() == normalized {
            return Err(CoreError::invalid(tr(
                "Diese Bezeichnung wird für diese Bank bereits verwendet. Bitte eine andere Bezeichnung eingeben.",
            )));
        }
    }
    Ok(())
}

/// Do not reactivate either side of an archived native/legacy DAB product pair
/// beside its active twin.
/// Only exact DAB adoption candidates are considered, not accounts deliberately
/// shared by two different bank logins or accounts in different currencies.
pub(crate) fn check_archived_restore(db: &rusqlite::Connection, account_id: i64) -> CoreResult<()> {
    let duplicate: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts a
          JOIN accounts b ON b.id <> a.id AND b.kind = a.kind AND upper(b.currency) = upper(a.currency)
          LEFT JOIN bank_connections ca ON ca.id = a.connection_id AND ca.connector = 'dab' AND ca.deleted_ms IS NULL
          LEFT JOIN bank_connections cb ON cb.id = b.connection_id AND cb.connector = 'dab' AND cb.deleted_ms IS NULL
          WHERE a.id = ?1 AND a.deleted_ms IS NULL AND a.archived_unix IS NOT NULL
            AND a.external_ref NOT LIKE 'retired-account:%'
            AND b.deleted_ms IS NULL AND b.archived_unix IS NULL
            AND b.external_ref NOT LIKE 'retired-account:%'
            AND ltrim(replace(a.account_number, ' ', ''), '0') <> ''
            AND ltrim(replace(a.account_number, ' ', ''), '0') = ltrim(replace(b.account_number, ' ', ''), '0')
            AND ((cb.id IS NOT NULL AND (b.external_ref LIKE 'cash:%' OR b.external_ref LIKE 'depot:%')
              AND ((a.connection_id = b.connection_id AND a.external_ref LIKE 'moneymoney-db:%')
                OR (a.connection_id IS NULL AND lower(trim(a.bank_name)) = 'dab bnp paribas')))
             OR (ca.id IS NOT NULL AND (a.external_ref LIKE 'cash:%' OR a.external_ref LIKE 'depot:%')
              AND ((b.connection_id = a.connection_id AND b.external_ref LIKE 'moneymoney-db:%')
                OR (b.connection_id IS NULL AND lower(trim(b.bank_name)) = 'dab bnp paribas')))))",
        [account_id], |r| r.get(0),
    )?;
    if duplicate {
        return Err(CoreError::invalid(tr(
            "Ein aktives DAB-Konto mit derselben Kontonummer und Währung ist bereits vorhanden.",
        )));
    }
    Ok(())
}

/// A DAB capture identifies only the selected product, not the entire login.
/// Never infer its identity from the number of products in this capture.
pub(super) fn adopt_exact(
    db: &rusqlite::Connection,
    connection_id: i64,
    bank_name: &str,
    account: &RemoteAccount,
    retired_after: Option<i64>,
) -> CoreResult<Option<i64>> {
    use rusqlite::{OptionalExtension, params};
    let number = account.account_number.trim_start_matches('0');
    if number.is_empty() {
        return Ok(None);
    }
    // A linked archived legacy account represents an explicit archive choice.
    // Return its ID without adopting or changing the reference: persistence skips it.
    let archived = |linked_only: bool| -> CoreResult<Option<i64>> {
        Ok(db
            .query_row(
                "SELECT id FROM accounts WHERE kind = ?2 AND upper(currency) = ?3
               AND ltrim(replace(account_number, ' ', ''), '0') = ?4
               AND deleted_ms IS NULL AND archived_unix IS NOT NULL
               AND external_ref NOT LIKE 'retired-account:%'
               AND ((connection_id = ?1 AND external_ref LIKE 'moneymoney-db:%')
                 OR (NOT ?6 AND connection_id IS NULL AND lower(trim(bank_name)) = lower(trim(?5))))
               ORDER BY id LIMIT 1",
                params![
                    connection_id,
                    account.kind.as_str(),
                    account.currency,
                    number,
                    bank_name,
                    linked_only
                ],
                |r| r.get(0),
            )
            .optional()?)
    };
    if let Some(id) = archived(true)? {
        return Ok(Some(id));
    }
    // Search active accounts separately from tombstones. A deleted legacy
    // duplicate must neither count toward ambiguity nor hide a live match.
    let candidates = |deleted: bool| -> CoreResult<Vec<i64>> {
        Ok(db
            .prepare(
                "SELECT id FROM accounts
             WHERE kind = ?2 AND upper(currency) = ?3
               AND ltrim(replace(account_number, ' ', ''), '0') = ?4
               AND external_ref NOT LIKE 'retired-account:%'
               AND ((NOT ?6 AND deleted_ms IS NULL AND archived_unix IS NULL)
                 OR (?6 AND deleted_ms IS NOT NULL))
               AND ((connection_id = ?1 AND external_ref LIKE 'moneymoney-db:%')
                 OR (connection_id IS NULL AND lower(trim(bank_name)) = lower(trim(?5))))
             ORDER BY deleted_ms DESC, id LIMIT 2",
            )?
            .query_map(
                params![
                    connection_id,
                    account.kind.as_str(),
                    account.currency,
                    number,
                    bank_name,
                    deleted
                ],
                |r| r.get::<_, i64>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?)
    };
    let id = match candidates(false)?.as_slice() {
        [id] => *id,
        [] => {
            // An archived account remains archived. Only if no live or archived
            // match exists does the newest deletion determine whether a later
            // access may create a fresh account (never revive deleted history).
            if let Some(id) = archived(false)? {
                return Ok(Some(id));
            }
            // The canonical deletion has already been processed when rechecking
            // after retirement. Do not select a second tombstone and bypass its guard.
            if retired_after.is_some() {
                return Ok(None);
            }
            let Some(id) = candidates(true)?.into_iter().next() else {
                return Ok(None);
            };
            id
        }
        _ => {
            // Ambiguity is not absence: never create an additional active account.
            return Err(CoreError::invalid(tr(
                "DAB: Mehrere bestehende Konten passen zum abgerufenen Konto. Bitte klären Sie die Zuordnung vor einem erneuten Abruf.",
            )));
        }
    };
    if !crate::sync_merge::fetch_keeps_account_deleted(db, connection_id, id)? {
        db.execute(
            "UPDATE accounts SET connection_id = ?1, external_ref = ?2 WHERE id = ?3",
            params![connection_id, account.external_ref, id],
        )?;
        if let Some(after) = retired_after {
            db.execute(
                "UPDATE accounts SET created_ms = max(created_ms, ?2) WHERE id = ?1",
                params![id, crate::dates::next_version_stamp(after)],
            )?;
        }
    }
    Ok(Some(id))
}

pub(super) fn live_incarnation(
    db: &rusqlite::Connection,
    connection_id: i64,
    incarnation: i64,
) -> CoreResult<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM bank_connections
          WHERE id = ?1 AND connector = 'dab' AND deleted_ms IS NULL AND created_ms = ?2)",
        rusqlite::params![connection_id, incarnation],
        |r| r.get(0),
    )?)
}

#[uniffi::export]
impl Vault {
    /// Atomically allocate the local Keychain profile for the original live login.
    pub fn dab_credential_profile(
        &self,
        connection_id: i64,
        incarnation: i64,
        candidate: String,
    ) -> CoreResult<String> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.dab_credential_profile_inner(connection_id, incarnation, candidate)
    }

    /// Revoke the current local credential profile before attempting Keychain
    /// removal. The abandoned profile is queued even if the operating system
    /// cannot remove its secret immediately.
    pub fn dab_rotate_credential_profile(
        &self,
        connection_id: i64,
        incarnation: i64,
        previous: String,
        candidate: String,
    ) -> CoreResult<()> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.dab_rotate_credential_profile_inner(connection_id, incarnation, previous, candidate)
    }

    /// Pin the incarnation of the live login before starting a browser batch.
    pub fn dab_sync_incarnation(&self, connection_id: i64) -> CoreResult<i64> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.dab_sync_incarnation_inner(connection_id)
    }

    /// Confirm that an entirely excluded bank inventory hides no active known
    /// account. This is a deliberate skip, not a successful data refresh.
    pub fn dab_has_no_active_accounts(
        &self,
        connection_id: i64,
        incarnation: i64,
    ) -> CoreResult<bool> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.dab_has_no_active_accounts_inner(connection_id, incarnation)
    }

    /// Called only after a full bank inventory was captured successfully.
    /// Every active known account must be covered by the successful captures.
    pub fn complete_dab_account_sync(
        &self,
        connection_id: i64,
        incarnation: i64,
        captured_refs: Vec<String>,
    ) -> CoreResult<()> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.complete_dab_account_sync_inner(connection_id, incarnation, captured_refs)
    }

    pub fn import_dab_snapshot(
        self: Arc<Self>,
        connection_id: i64,
        incarnation: i64,
        snapshot_json: String,
    ) -> CoreResult<SyncSummary> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.import_dab_snapshot_inner(connection_id, incarnation, snapshot_json)
    }
}

impl Vault {
    fn dab_credential_profile_inner(
        &self,
        connection_id: i64,
        incarnation: i64,
        candidate: String,
    ) -> CoreResult<String> {
        crate::banking_gate::check_connector("dab")?;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        if !live_incarnation(&tx, connection_id, incarnation)? {
            return Err(invalid());
        }
        let key = format!("web.portal_store.{connection_id}");
        let removed = Self::setting_inner(&tx, crate::vault::accounts::DAB_KEYCHAINS_REMOVED)?
            .unwrap_or_default();
        let available = |id: &str| {
            uuid::Uuid::parse_str(id).ok().is_some_and(|uuid| {
                !removed
                    .lines()
                    .any(|entry| uuid::Uuid::parse_str(entry).ok() == Some(uuid))
            })
        };
        let profile = match Self::setting_inner(&tx, &key)? {
            Some(id) if available(&id) => id,
            _ => {
                if !available(&candidate) {
                    return Err(invalid());
                }
                Self::set_setting_inner(&tx, &key, &candidate)?;
                candidate
            }
        };
        tx.commit()?;
        Ok(profile)
    }

    fn dab_rotate_credential_profile_inner(
        &self,
        connection_id: i64,
        incarnation: i64,
        previous: String,
        candidate: String,
    ) -> CoreResult<()> {
        let previous = uuid::Uuid::parse_str(&previous).map_err(|_| invalid())?;
        let next = uuid::Uuid::parse_str(&candidate).map_err(|_| invalid())?;
        if previous == next {
            return Err(invalid());
        }
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let key = format!("web.portal_store.{connection_id}");
        if !live_incarnation(&tx, connection_id, incarnation)? {
            return Err(invalid());
        }
        let stored = Self::setting_inner(&tx, &key)?.ok_or_else(invalid)?;
        if uuid::Uuid::parse_str(&stored).ok() != Some(previous) {
            return Err(invalid());
        }
        let queue = crate::vault::accounts::DAB_KEYCHAINS_REMOVED;
        let mut removed = Self::setting_inner(&tx, queue)?.unwrap_or_default();
        if removed
            .lines()
            .any(|id| uuid::Uuid::parse_str(id).ok() == Some(next))
        {
            return Err(invalid());
        }
        if !removed.lines().any(|id| id == stored) {
            if !removed.is_empty() {
                removed.push('\n');
            }
            removed.push_str(&stored);
            Self::set_setting_inner(&tx, queue, &removed)?;
        }
        Self::set_setting_inner(&tx, &key, &candidate)?;
        tx.commit()?;
        Ok(())
    }

    fn dab_sync_incarnation_inner(&self, connection_id: i64) -> CoreResult<i64> {
        use rusqlite::OptionalExtension;
        crate::banking_gate::check_connector("dab")?;
        let db = self.db()?;
        db.query_row(
            "SELECT created_ms FROM bank_connections
             WHERE id = ?1 AND connector = 'dab' AND deleted_ms IS NULL",
            [connection_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(invalid)
    }

    fn dab_has_no_active_accounts_inner(
        &self,
        connection_id: i64,
        incarnation: i64,
    ) -> CoreResult<bool> {
        crate::banking_gate::check_connector("dab")?;
        let db = self.db()?;
        if !live_incarnation(&db, connection_id, incarnation)? {
            return Err(invalid());
        }
        Ok(!db.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE connection_id=?1
                AND deleted_ms IS NULL AND archived_unix IS NULL AND access_revoked=0)",
            [connection_id],
            |r| r.get::<_, bool>(0),
        )?)
    }

    /// Called only after a full bank inventory was captured successfully.
    /// Every active known account must be covered by the successful captures.
    /// Selected imports must not call this method.
    /// A deleted and re-added login has a new creation stamp, even if it
    /// reuses its numeric ID.
    fn complete_dab_account_sync_inner(
        &self,
        connection_id: i64,
        incarnation: i64,
        captured_refs: Vec<String>,
    ) -> CoreResult<()> {
        crate::banking_gate::check_connector("dab")?;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        if captured_refs.is_empty() || !live_incarnation(&tx, connection_id, incarnation)? {
            return Err(invalid());
        }
        let known = tx
            .prepare(
                "SELECT external_ref FROM accounts WHERE connection_id = ?1
              AND deleted_ms IS NULL AND archived_unix IS NULL AND access_revoked = 0",
            )?
            .query_map([connection_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        if known.is_empty() || !known.iter().all(|r| captured_refs.contains(r)) {
            return Err(invalid());
        }
        if tx.execute(
            "UPDATE bank_connections SET last_sync_unix = strftime('%s','now')
             WHERE id = ?1 AND connector = 'dab' AND deleted_ms IS NULL AND created_ms = ?2",
            rusqlite::params![connection_id, incarnation],
        )? != 1
        {
            return Err(invalid());
        }
        tx.commit()?;
        Ok(())
    }

    fn import_dab_snapshot_inner(
        self: Arc<Self>,
        connection_id: i64,
        incarnation: i64,
        snapshot_json: String,
    ) -> CoreResult<SyncSummary> {
        let result = (|| {
            if self.portal_connection(connection_id)?.0 != ConnectorKind::Dab {
                return Err(invalid());
            }
            crate::banking_gate::check_connector("dab")?;
            super::store_dab_fetch(&self, connection_id, incarnation, snapshot(&snapshot_json)?)
        })();
        let (outcome, message, imported) = match &result {
            Ok(summary) if summary.accounts_updated == 0 => (
                SyncLogOutcome::Partial,
                tr("DAB: Konto oder Depot übersprungen.").into(),
                0,
            ),
            Ok(summary)
                if !summary.warnings.is_empty()
                    || summary.history_incomplete
                    || summary.approval_skipped =>
            {
                (
                    SyncLogOutcome::Partial,
                    summary.warnings.join(" / "),
                    summary.transactions_imported,
                )
            }
            Ok(summary) => (
                SyncLogOutcome::Ok,
                String::new(),
                summary.transactions_imported,
            ),
            Err(error) => (SyncLogOutcome::Error, error.to_string(), 0),
        };
        let _ = self.log_dab_sync(
            connection_id,
            incarnation,
            SyncLogSource::Manual,
            outcome,
            &message,
            imported,
        );
        let _ = self.checkpoint();
        result
    }
}
pub struct WebOnlyConnector;

#[async_trait::async_trait]
impl super::BankConnector for WebOnlyConnector {
    async fn begin(&mut self, _ctx: &super::ConnectContext) -> CoreResult<super::Phase> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte bei DAB im Browserfenster anmelden und die Daten abrufen.").into(),
        })
    }
    async fn respond(
        &mut self,
        ctx: &super::ConnectContext,
        _response: super::ChallengeResponse,
    ) -> CoreResult<super::Phase> {
        self.begin(ctx).await
    }
    async fn fetch(&mut self, _ctx: &super::ConnectContext) -> CoreResult<FetchResult> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte bei DAB im Browserfenster abrufen.").into(),
        })
    }
}

enum DabDocumentAccount {
    Active(Option<i64>),
    Excluded,
}

fn dab_document_account_resolution(
    db: &rusqlite::Connection,
    connection_id: i64,
    number: &str,
) -> CoreResult<DabDocumentAccount> {
    if !(6..=16).contains(&number.len()) || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    // A held-back or declined product can have a selection entry before
    // it has an account row. Its currency-free document is ambiguous too.
    if super::account_selection::skipped_refs(db, connection_id)?
        .iter()
        .any(|reference| {
            let parts: Vec<_> = reference.split(':').collect();
            matches!(parts.as_slice(), ["cash" | "depot", n] if *n == number)
                || matches!(parts.as_slice(), ["cash", currency, n]
                    if currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase())
                        && *n == number)
        })
    {
        return Ok(DabDocumentAccount::Excluded);
    }
    use rusqlite::params;
    let (count, account, depots, currencies, archived): (i64, Option<i64>, i64, i64, i64) = db
        .query_row(
            "SELECT COUNT(*), MIN(id), COUNT(CASE WHEN external_ref = ?3 THEN 1 END),
                COUNT(DISTINCT currency), COUNT(CASE WHEN archived_unix IS NOT NULL THEN 1 END)
         FROM accounts WHERE connection_id = ?1 AND deleted_ms IS NULL
         AND (external_ref IN (?2, ?3) OR external_ref GLOB ?4)",
            params![
                connection_id,
                format!("cash:{number}"),
                format!("depot:{number}"),
                format!("cash:[A-Z][A-Z][A-Z]:{number}")
            ],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
    // The Postmanager supplies no currency. An excluded sibling might be
    // the actual owner of the PDF, so accept only entirely active numbers.
    if archived > 0 {
        return Ok(DabDocumentAccount::Excluded);
    }
    // Keep distinct active cash currencies under the same login unassigned.
    if count > 1 && depots == 0 && currencies == count {
        return Ok(DabDocumentAccount::Active(None));
    }
    if count != 1 {
        return Err(CoreError::InvalidInput {
            message: tr("DAB: Bitte das zugehörige Konto oder Depot zuerst synchronisieren.")
                .into(),
        });
    }
    Ok(DabDocumentAccount::Active(account))
}

fn dab_document_account(
    db: &rusqlite::Connection,
    connection_id: i64,
    number: &str,
) -> CoreResult<Option<i64>> {
    match dab_document_account_resolution(db, connection_id, number)? {
        DabDocumentAccount::Active(account) => Ok(account),
        DabDocumentAccount::Excluded => Err(invalid()),
    }
}

// A vault's numeric connection ID is local. Hash the portable connection
// identity, so the document source also survives remapping without exposing
// the login name in document metadata.
fn dab_source_prefix(db: &rusqlite::Connection, connection_id: i64) -> CoreResult<String> {
    use sha2::{Digest, Sha256};
    let identity = crate::sync_merge::connection_key(db, connection_id)?;
    Ok(format!(
        "dab:v2:{}",
        hex::encode(Sha256::digest(identity.as_bytes()))
    ))
}

fn dab_source(
    db: &rusqlite::Connection,
    connection_id: i64,
    number: &str,
    document_id: &str,
) -> CoreResult<String> {
    if !(1..=32).contains(&document_id.len()) || !document_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    Ok(format!(
        "{}:post:{number}:{document_id}",
        dab_source_prefix(db, connection_id)?
    ))
}

fn dab_post_known(
    db: &rusqlite::Connection,
    connection_id: i64,
    number: &str,
    document_id: &str,
) -> CoreResult<bool> {
    Ok(
        crate::documents::source_known(db, &dab_source(db, connection_id, number, document_id)?)?
        // The pre-release connector used a local ID. Keep recognizing its
        // existing documents; the merge also pairs DAB copies by content.
        || crate::documents::source_known(db, &format!("dab:{connection_id}:post:{number}:{document_id}"))?,
    )
}

#[uniffi::export]
impl Vault {
    pub fn dab_post_needed(
        &self,
        connection_id: i64,
        incarnation: i64,
        number: String,
        document_id: String,
    ) -> CoreResult<bool> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.dab_post_needed_inner(connection_id, incarnation, number, document_id)
    }

    /// Check account-local availability before opening another document.
    pub fn dab_post_account_available(
        &self,
        connection_id: i64,
        incarnation: i64,
        number: String,
    ) -> CoreResult<bool> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.dab_post_account_available_inner(connection_id, incarnation, number)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn import_dab_post(
        self: Arc<Self>,
        connection_id: i64,
        incarnation: i64,
        number: String,
        title: String,
        received: String,
        bytes: Vec<u8>,
        document_id: String,
    ) -> CoreResult<bool> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.import_dab_post_inner(
            connection_id,
            incarnation,
            number,
            title,
            received,
            bytes,
            document_id,
        )
    }

    /// Require a known product number within this connection.
    pub fn import_dab_pdf(
        self: Arc<Self>,
        connection_id: i64,
        incarnation: i64,
        number: String,
        title: String,
        received: String,
        bytes: Vec<u8>,
    ) -> CoreResult<bool> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.import_dab_pdf_inner(connection_id, incarnation, number, title, received, bytes)
    }
}

impl Vault {
    fn dab_post_needed_inner(
        &self,
        connection_id: i64,
        incarnation: i64,
        number: String,
        document_id: String,
    ) -> CoreResult<bool> {
        if self.portal_connection(connection_id)?.0 != ConnectorKind::Dab {
            return Err(invalid());
        }
        crate::banking_gate::check_connector("dab")?;
        let db = self.db()?;
        if !live_incarnation(&db, connection_id, incarnation)?
            || !super::documents_fetch_on(&db, connection_id)?
        {
            return Err(invalid());
        }
        dab_document_account(&db, connection_id, &number)?;
        Ok(!dab_post_known(&db, connection_id, &number, &document_id)?)
    }

    /// After a received PDF fails to save, distinguish a now-excluded or
    /// unknown account from a connection-wide failure. The latter must stop
    /// a browser batch before any further unread documents are opened.
    fn dab_post_account_available_inner(
        &self,
        connection_id: i64,
        incarnation: i64,
        number: String,
    ) -> CoreResult<bool> {
        crate::banking_gate::check_connector("dab")?;
        let db = self.db()?;
        if !live_incarnation(&db, connection_id, incarnation)?
            || !super::documents_fetch_on(&db, connection_id)?
        {
            return Err(invalid());
        }
        // False is reserved for a deliberate exclusion. Unknown, invalid
        // or ambiguous numbers remain errors, never a successful skip.
        match dab_document_account_resolution(&db, connection_id, &number)? {
            DabDocumentAccount::Active(_) => Ok(true),
            DabDocumentAccount::Excluded => Ok(false),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn import_dab_post_inner(
        self: Arc<Self>,
        connection_id: i64,
        incarnation: i64,
        number: String,
        title: String,
        received: String,
        bytes: Vec<u8>,
        document_id: String,
    ) -> CoreResult<bool> {
        let result = self.save_dab_pdf(
            connection_id,
            incarnation,
            number,
            title,
            received,
            bytes,
            Some(document_id),
        );
        self.log_dab_pdf(connection_id, incarnation, result)
    }

    /// Require a known product number within this connection.
    fn import_dab_pdf_inner(
        self: Arc<Self>,
        connection_id: i64,
        incarnation: i64,
        number: String,
        title: String,
        received: String,
        bytes: Vec<u8>,
    ) -> CoreResult<bool> {
        let result = self.save_dab_pdf(
            connection_id,
            incarnation,
            number,
            title,
            received,
            bytes,
            None,
        );
        self.log_dab_pdf(connection_id, incarnation, result)
    }
}
impl Vault {
    fn log_dab_pdf(
        &self,
        connection_id: i64,
        incarnation: i64,
        result: CoreResult<bool>,
    ) -> CoreResult<bool> {
        let (outcome, message, imported) = match &result {
            Ok(true) => (SyncLogOutcome::Ok, String::new(), 1),
            Ok(false) => (SyncLogOutcome::Ok, tr("PDF bereits vorhanden.").into(), 0),
            Err(error) => (SyncLogOutcome::Error, error.to_string(), 0),
        };
        let _ = self.log_dab_sync(
            connection_id,
            incarnation,
            SyncLogSource::Statements,
            outcome,
            &message,
            imported,
        );
        let _ = self.checkpoint();
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn save_dab_pdf(
        &self,
        connection_id: i64,
        incarnation: i64,
        number: String,
        title: String,
        received: String,
        bytes: Vec<u8>,
        document_id: Option<String>,
    ) -> CoreResult<bool> {
        use rusqlite::OptionalExtension;
        use sha2::{Digest, Sha256};
        if self.portal_connection(connection_id)?.0 != ConnectorKind::Dab
            || !bytes.starts_with(b"%PDF-")
            || bytes.len() > 32_000_000
            || title.trim().is_empty()
            || title.len() > 4096
            || !(6..=16).contains(&number.len())
            || !number.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(invalid());
        }
        crate::banking_gate::check_connector("dab")?;
        let date = iso(&received)?;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        if !live_incarnation(&tx, connection_id, incarnation)?
            || !super::documents_fetch_on(&tx, connection_id)?
        {
            return Err(invalid());
        }
        let account = dab_document_account(&tx, connection_id, &number)?;
        let hash = hex::encode(Sha256::digest(&bytes));
        let manual_source = format!("{}:file:{hash}", dab_source_prefix(&tx, connection_id)?);
        let post = document_id.is_some();
        let source = if let Some(document_id) = document_id {
            if dab_post_known(&tx, connection_id, &number, &document_id)? {
                return Ok(false);
            }
            dab_source(&tx, connection_id, &number, &document_id)?
        } else {
            manual_source.clone()
        };
        if crate::documents::source_known(&tx, &source)? {
            return Ok(false);
        }
        if crate::documents::same_file(&tx, &bytes)?.is_some() {
            if post {
                // The portable login and exact bytes prove the manual capture
                // belongs here; retain its existing account assignment even if
                // another currency now makes the bank number ambiguous.
                let manual_uuid: Option<String> = tx
                    .query_row(
                        "SELECT uuid FROM booking_documents WHERE source_url=?1 AND pdf_bytes=?2",
                        rusqlite::params![manual_source, bytes],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(manual_uuid) = manual_uuid {
                    let created_at = crate::dates::now_ms() / 1000;
                    if crate::documents::merge::dab_recapture_conflict(
                        &tx, &source, &hash, created_at,
                    )? {
                        return Err(CoreError::InvalidInput {
                            message: tr("DAB: Das Dokument wurde gerade gelöscht. Bitte in einer späteren Sekunde erneut speichern.").into(),
                        });
                    }
                    // A shared manual PDF may be promoted to different bank IDs
                    // on two devices. Keep the local row and metadata, but bind
                    // its new portable UUID deterministically to this bank ID.
                    let key = format!("girocrab-dab-promoted-post-v1\0{manual_uuid}\0{source}");
                    let uuid =
                        uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, key.as_bytes()).to_string();
                    tx.execute(
                        "UPDATE booking_documents SET source_url=?1,uuid=?2,created_at=?3
                         WHERE source_url=?4 AND pdf_bytes=?5",
                        rusqlite::params![source, uuid, created_at, manual_source, bytes],
                    )?;
                }
                tx.commit()?;
            }
            return Ok(false);
        }
        if crate::documents::merge::dab_recapture_conflict(
            &tx,
            &source,
            &hash,
            crate::dates::now_ms() / 1000,
        )? {
            return Err(CoreError::InvalidInput {
                message: tr("DAB: Das Dokument wurde gerade gelöscht. Bitte in einer späteren Sekunde erneut speichern.").into(),
            });
        }
        let inserted = crate::documents::insert_doc(
            &tx,
            None,
            account,
            &title,
            crate::documents::account_document_type(&title),
            "application/pdf",
            "DAB.pdf",
            &bytes,
            &source,
            &date,
        )?
        .is_some();
        tx.commit()?;
        Ok(inserted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn dab_post_exports_are_unavailable_without_webkit() {
        if AVAILABLE {
            return;
        }
        let dir = crate::test_support::TempDir::new("dab_post_platform");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let number = "000000001234".to_string();
        let expected = unavailable().to_string();
        assert_eq!(
            v.dab_post_needed(id, token, number.clone(), "42".into())
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(
            v.dab_post_account_available(id, token, number.clone())
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(
            v.clone()
                .import_dab_pdf(
                    id,
                    token,
                    number.clone(),
                    "Test".into(),
                    "01.03.2026".into(),
                    b"%PDF-".to_vec()
                )
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(
            v.clone()
                .import_dab_post(
                    id,
                    token,
                    number,
                    "Test".into(),
                    "01.03.2026".into(),
                    b"%PDF-".to_vec(),
                    "42".into()
                )
                .unwrap_err()
                .to_string(),
            expected
        );
    }

    #[test]
    fn dab_unavailable_for_new_connections() {
        if AVAILABLE {
            return;
        }
        let dir = crate::test_support::TempDir::new("dab_platform");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        assert!(
            v.add_bank_connection(ConnectorKind::Dab, "DAB".into(), "Test".into())
                .is_err()
        );
        assert!(
            v.add_bank_connection_with_bank_code(
                ConnectorKind::Dab,
                "70120400".into(),
                "DAB".into(),
                "Test".into()
            )
            .is_err()
        );
        assert!(v.list_bank_connections().unwrap().is_empty());
        // A shared vault may already contain DAB even on an unsupported client.
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        assert!(v.dab_sync_incarnation(id).is_err());
        let cash = json!({"product":"cash","currency":"EUR","number":"1234567890","opening":"0,00",
            "balance":"0,00","date":"03.02.2026","rows":[]});
        assert!(
            v.clone()
                .import_dab_snapshot(id, token, cash.to_string())
                .is_err()
        );
        assert!(
            v.complete_dab_account_sync(id, token, vec!["cash:1234567890".into()])
                .is_err()
        );
        assert!(v.list_accounts().unwrap().is_empty());
    }
    fn test_login(v: &Vault) -> i64 {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name)
             VALUES ('dab', 'DAB', 'Test')",
            [],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    fn cash_capture(number: &str, balance: &str) -> String {
        json!({"product":"cash","currency":"EUR","number":number,"opening":balance,
            "balance":balance,"date":"03.02.2026","rows":[]})
        .to_string()
    }

    #[test]
    fn dab_adopts_live_import_without_deleted_retired_or_archived_twins() {
        let dir = crate::test_support::TempDir::new("dab_adopt_twins");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let (live, closed_twin, closed_only, linked_closed) = {
            let db = v.db().unwrap();
            db.execute(
                "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
                [],
            )
            .unwrap();
            let mut ids = Vec::new();
            for (reference, number, archived, deleted, connection) in [
                ("retired-account:1:old", "1234567890", None, Some(1), None),
                ("moneymoney-db:closed", "1234567890", Some(1), None, None),
                (
                    "moneymoney-db:closed-only",
                    "2345678901",
                    Some(1),
                    None,
                    None,
                ),
                ("moneymoney-db:live", "1234567890", None, None, None),
                (
                    "moneymoney-db:linked-closed",
                    "3456789012",
                    Some(1),
                    None,
                    Some(id),
                ),
                ("moneymoney-db:deleted", "1234567890", None, Some(1), None),
                (
                    "moneymoney-db:closed-deleted",
                    "2345678901",
                    None,
                    Some(1),
                    None,
                ),
            ] {
                db.execute("INSERT INTO accounts(group_id,external_ref,name,bank_name,account_number,kind,currency,archived_unix,deleted_ms,balance_cents,connection_id)
                    VALUES ((SELECT MIN(id) FROM account_groups),?1,'Test','DAB BNP Paribas',?2,'checking','EUR',?3,?4,500,?5)",
                    rusqlite::params![reference, number, archived, deleted, connection]).unwrap();
                ids.push(db.last_insert_rowid());
            }
            (ids[3], ids[1], ids[2], ids[4])
        };
        for (number, updated) in [("1234567890", 1), ("2345678901", 0), ("3456789012", 0)] {
            let summary = v
                .clone()
                .import_dab_snapshot_inner(id, token, cash_capture(number, "10,00"))
                .unwrap();
            assert_eq!(summary.accounts_updated, updated);
        }
        {
            let db = v.db().unwrap();
            let (actual, balance): (i64, i64) = db.query_row("SELECT id,balance_cents FROM accounts WHERE connection_id=?1 AND external_ref='cash:1234567890'", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            assert_eq!((actual, balance), (live, 1000));
            let kept: i64 = db.query_row("SELECT COUNT(*) FROM accounts WHERE (archived_unix IS NOT NULL OR deleted_ms IS NOT NULL) AND balance_cents=500", [], |r| r.get(0)).unwrap();
            assert_eq!(kept, 6);
        }
        // An existing active twin cannot be double-counted by restoring its archived copy.
        assert!(v.set_account_archived(closed_twin, false).is_err());
        // A unique archived account, linked or unlinked, can be restored and adopted.
        for (account_id, number) in [(closed_only, "2345678901"), (linked_closed, "3456789012")] {
            v.set_account_archived(account_id, false).unwrap();
            let summary = v
                .clone()
                .import_dab_snapshot_inner(id, token, cash_capture(number, "11,00"))
                .unwrap();
            assert_eq!(summary.accounts_updated, 1);
            let db = v.db().unwrap();
            let actual: (i64, i64) = db.query_row("SELECT id,balance_cents FROM accounts WHERE connection_id=?1 AND external_ref=?2", rusqlite::params![id,format!("cash:{number}")], |r| Ok((r.get(0)?,r.get(1)?))).unwrap();
            assert_eq!(actual, (account_id, 1100));
        }
    }

    #[test]
    fn dab_adopts_live_import_after_deletion_without_reviving_old_rows() {
        let dir = crate::test_support::TempDir::new("dab_multiple_deleted");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let deleted_ids = {
            let db = v.db().unwrap();
            db.execute(
                "UPDATE bank_connections SET created_ms=20 WHERE id=?1",
                [id],
            )
            .unwrap();
            db.execute(
                "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
                [],
            )
            .unwrap();
            let mut ids = Vec::new();
            // The newer deletion must win, even if the older tombstone's ID is larger.
            for (reference, deleted) in [
                ("moneymoney-db:newer-deletion", 30),
                ("moneymoney-db:older-deletion", 10),
            ] {
                db.execute("INSERT INTO accounts(group_id,external_ref,name,bank_name,account_number,kind,currency,deleted_ms,balance_cents)
                    VALUES ((SELECT MIN(id) FROM account_groups),?1,'Test','DAB BNP Paribas','1234567890','checking','EUR',?2,500)", rusqlite::params![reference,deleted]).unwrap();
                ids.push(db.last_insert_rowid());
            }
            ids
        };
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let capture = cash_capture("1234567890", "10,00");
        // A deletion after the current login was created keeps the product deleted.
        assert_eq!(
            v.clone()
                .import_dab_snapshot_inner(id, token, capture.clone())
                .unwrap()
                .accounts_updated,
            0
        );
        assert!(v.list_accounts().unwrap().is_empty());
        {
            let db = v.db().unwrap();
            let preserved: i64 = db.query_row("SELECT COUNT(*) FROM accounts WHERE id IN (?1,?2) AND deleted_ms IS NOT NULL AND balance_cents=500 AND external_ref LIKE 'moneymoney-db:%'", rusqlite::params![deleted_ids[0],deleted_ids[1]], |r| r.get(0)).unwrap();
            assert_eq!(preserved, 2);
        }
        // Explicitly re-adding the access after both deletions allows a new
        // account, but must not revive the deleted rows or their history.
        v.delete_bank_connection(id).unwrap();
        crate::sync_merge::revive_connection(&v.db().unwrap(), id).unwrap();
        let current = v.dab_sync_incarnation_inner(id).unwrap();
        assert!(current > 30);
        assert_eq!(
            v.clone()
                .import_dab_snapshot_inner(id, current, capture)
                .unwrap()
                .accounts_updated,
            1
        );
        let accounts = v.list_accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        assert!(!deleted_ids.contains(&accounts[0].id));
        assert_eq!(accounts[0].balance_cents, 1000);
        let db = v.db().unwrap();
        let kept: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM accounts WHERE id IN (?1,?2) AND deleted_ms IS NOT NULL",
                rusqlite::params![deleted_ids[0], deleted_ids[1]],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 2);
    }

    #[test]
    fn dab_review_rejects_ambiguous_import_without_creating_third_account() {
        let dir = crate::test_support::TempDir::new("dab_ambiguous_import");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let ids = {
            let db = v.db().unwrap();
            db.execute(
                "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
                [],
            )
            .unwrap();
            // The deleted row exists before both active candidates. It must not
            // consume a slot in the active-only ambiguity check.
            db.execute("INSERT INTO accounts(group_id,external_ref,name,bank_name,account_number,kind,currency,deleted_ms,balance_cents)
                    VALUES ((SELECT MIN(id) FROM account_groups),'moneymoney-db:deleted-first','Test','DAB BNP Paribas','1234567890','checking','EUR',1,500)", []).unwrap();
            let mut ids = Vec::new();
            for reference in ["moneymoney-db:one", "moneymoney-db:two"] {
                db.execute("INSERT INTO accounts(group_id,external_ref,name,bank_name,account_number,kind,currency,balance_cents)
                    VALUES ((SELECT MIN(id) FROM account_groups),?1,'Test','DAB BNP Paribas','1234567890','checking','EUR',500)", [reference]).unwrap();
                ids.push(db.last_insert_rowid());
            }
            ids
        };
        let capture = cash_capture("1234567890", "10,00");
        assert!(
            v.clone()
                .import_dab_snapshot_inner(id, token, capture.clone())
                .is_err()
        );
        let accounts = v.list_accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        assert!(
            accounts
                .iter()
                .all(|a| a.connection_id.is_none() && a.balance_cents == 500)
        );
        // Once the user resolves the ambiguity, the unique live account can be adopted.
        v.set_account_archived(ids[0], true).unwrap();
        assert_eq!(
            v.clone()
                .import_dab_snapshot_inner(id, token, capture)
                .unwrap()
                .accounts_updated,
            1
        );
        let db = v.db().unwrap();
        let actual: (i64, i64) = db.query_row("SELECT id,balance_cents FROM accounts WHERE connection_id=?1 AND external_ref='cash:1234567890'", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(actual, (ids[1], 1000));
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM accounts WHERE deleted_ms IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn dab_review_native_restore_rejects_live_offline_twin() {
        let dir = crate::test_support::TempDir::new("dab_native_restore");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        v.clone()
            .import_dab_snapshot_inner(id, token, cash_capture("1234567890", "10,00"))
            .unwrap();
        let native = v.list_accounts().unwrap()[0].id;
        v.set_account_archived(native, true).unwrap();
        let twin = {
            let db = v.db().unwrap();
            db.execute("INSERT INTO accounts(group_id,external_ref,name,bank_name,account_number,kind,currency,balance_cents)
                VALUES ((SELECT MIN(id) FROM account_groups),'moneymoney-db:offline','Offline','DAB BNP Paribas','1234567890','checking','EUR',500)", []).unwrap();
            db.last_insert_rowid()
        };
        assert!(v.set_account_archived(native, false).is_err());
        v.set_account_archived(twin, true).unwrap();
        // A different currency must not be treated as the same DAB product.
        v.db().unwrap().execute(
            "INSERT INTO accounts(group_id,external_ref,name,bank_name,account_number,kind,currency,balance_cents)
             VALUES ((SELECT MIN(id) FROM account_groups),'moneymoney-db:other-currency','Offline USD','DAB BNP Paribas','1234567890','checking','USD',500)",
            [],
        ).unwrap();
        v.set_account_archived(native, false).unwrap();
        assert_eq!(
            v.list_accounts()
                .unwrap()
                .iter()
                .filter(|a| a.archived_unix.is_none())
                .count(),
            2
        );
    }

    #[test]
    fn dab_capture_distinguishes_excluded_products_from_pending_and_stored() {
        let dir = crate::test_support::TempDir::new("dab_excluded");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let capture = cash_capture("1234567890", "10,00");
        let first = v
            .clone()
            .import_dab_snapshot_inner(id, token, capture.clone())
            .unwrap();
        assert_eq!((first.accounts_updated, first.accounts_excluded), (1, 0));
        assert!(!v.dab_has_no_active_accounts_inner(id, token).unwrap());
        let account = v.list_accounts().unwrap()[0].id;
        v.set_account_archived(account, true).unwrap();
        let archived = v
            .clone()
            .import_dab_snapshot_inner(id, token, capture.clone())
            .unwrap();
        assert_eq!(
            (archived.accounts_updated, archived.accounts_excluded),
            (0, 1)
        );
        assert!(v.dab_has_no_active_accounts_inner(id, token).unwrap());
        assert!(
            v.complete_dab_account_sync_inner(id, token, vec![])
                .is_err()
        );
        let last: Option<i64> = v
            .db()
            .unwrap()
            .query_row(
                "SELECT last_sync_unix FROM bank_connections WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(last, None);
        v.set_account_archived(account, false).unwrap();
        let second = {
            let db = v.db().unwrap();
            db.execute("INSERT INTO bank_connections(connector,display_name,login_name) VALUES ('dab','Second','Second')", []).unwrap();
            db.last_insert_rowid()
        };
        let second_token = v.dab_sync_incarnation_inner(second).unwrap();
        let pending = v
            .clone()
            .import_dab_snapshot_inner(second, second_token, capture.clone())
            .unwrap();
        assert_eq!(
            (pending.accounts_updated, pending.accounts_excluded),
            (0, 0)
        );
        assert!(v.connection_account_choices(second).unwrap()[0].pending);
        v.clone()
            .set_connection_account_choices(second, vec![])
            .unwrap();
        let disabled = v
            .clone()
            .import_dab_snapshot_inner(second, second_token, capture)
            .unwrap();
        assert_eq!(
            (disabled.accounts_updated, disabled.accounts_excluded),
            (0, 1)
        );
    }

    #[test]
    fn dab_review_stale_selection_keeps_unseen_product_live() {
        let dir = crate::test_support::TempDir::new("dab_stale_selection");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        v.clone()
            .import_dab_snapshot_inner(id, token, cash_capture("1234567890", "10,00"))
            .unwrap();
        let draft = v.connection_account_selection_snapshot(id).unwrap();
        assert_eq!(draft.choices.len(), 1);
        v.clone()
            .import_dab_snapshot_inner(id, token, cash_capture("2345678901", "20,00"))
            .unwrap();
        let save = v
            .clone()
            .set_connection_account_choices_from_snapshot(id, draft, vec![]);
        assert!(save.is_err());
        assert!(
            v.connection_account_choices(id)
                .unwrap()
                .iter()
                .all(|c| c.enabled)
        );
        let current = v.connection_account_selection_snapshot(id).unwrap();
        v.clone()
            .set_connection_account_choices_from_snapshot(
                id,
                current,
                vec!["cash:2345678901".into()],
            )
            .unwrap();
        let rows = v.connection_account_choices(id).unwrap();
        assert!(
            !rows
                .iter()
                .find(|c| c.account_ref == "cash:1234567890")
                .unwrap()
                .enabled
        );
        assert!(
            rows.iter()
                .find(|c| c.account_ref == "cash:2345678901")
                .unwrap()
                .enabled
        );
    }

    #[test]
    fn dab_review_stale_selection_preserves_newer_archive_decision() {
        let dir = crate::test_support::TempDir::new("dab_stale_archive");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        for number in ["1234567890", "2345678901"] {
            v.clone()
                .import_dab_snapshot_inner(id, token, cash_capture(number, "10,00"))
                .unwrap();
        }
        let draft = v.connection_account_selection_snapshot(id).unwrap();
        assert_eq!(draft.choices.len(), 2);
        assert!(draft.choices.iter().all(|c| c.enabled));
        let accounts = v.list_accounts().unwrap();
        let a = accounts
            .iter()
            .find(|a| a.account_number == "1234567890")
            .unwrap()
            .id;
        let b = accounts
            .iter()
            .find(|a| a.account_number == "2345678901")
            .unwrap()
            .id;
        // A separate action archives A while the draft is open. The user
        // changes only B in that draft; its old enabled value of A is stale.
        v.set_account_archived(a, true).unwrap();
        let stale_save = v.clone().set_connection_account_choices_from_snapshot(
            id,
            draft,
            vec!["cash:1234567890".into()],
        );
        assert!(stale_save.is_err());
        let accounts = v.list_accounts().unwrap();
        assert!(
            accounts
                .iter()
                .find(|row| row.id == a)
                .unwrap()
                .archived_unix
                .is_some()
        );
        assert!(
            accounts
                .iter()
                .find(|row| row.id == b)
                .unwrap()
                .archived_unix
                .is_none()
        );

        // Restoring an account elsewhere makes a draft stale as well. A is stored as
        // switched off first, so restoring it leaves the stored choice unchanged.
        v.clone()
            .set_connection_account_choices(id, vec!["cash:2345678901".into()])
            .unwrap();
        let before_restore = v.connection_account_selection_snapshot(id).unwrap();
        v.set_account_archived(a, false).unwrap();
        assert!(
            !v.connection_account_choices(id)
                .unwrap()
                .iter()
                .find(|c| c.account_ref == "cash:1234567890")
                .unwrap()
                .enabled
        );
        assert!(
            v.clone()
                .set_connection_account_choices_from_snapshot(
                    id,
                    before_restore,
                    vec!["cash:2345678901".into()],
                )
                .is_err()
        );
        assert!(
            v.list_accounts()
                .unwrap()
                .iter()
                .any(|row| row.id == a && row.archived_unix.is_none())
        );
        v.set_account_archived(a, true).unwrap();

        // A fresh draft may intentionally restore A and archive B.
        let fresh = v.connection_account_selection_snapshot(id).unwrap();
        v.clone()
            .set_connection_account_choices_from_snapshot(id, fresh, vec!["cash:1234567890".into()])
            .unwrap();
        let accounts = v.list_accounts().unwrap();
        assert!(
            accounts
                .iter()
                .find(|row| row.id == a)
                .unwrap()
                .archived_unix
                .is_none()
        );
        assert!(
            accounts
                .iter()
                .find(|row| row.id == b)
                .unwrap()
                .archived_unix
                .is_some()
        );
    }

    #[test]
    fn dab_review_snapshot_rejects_replaced_login_with_same_refs() {
        let dir = crate::test_support::TempDir::new("dab_snapshot_replaced");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let capture = cash_capture("1234567890", "10,00");
        v.clone()
            .import_dab_snapshot_inner(id, token, capture.clone())
            .unwrap();
        let old = v.connection_account_selection_snapshot(id).unwrap();
        v.delete_bank_connection(id).unwrap();
        crate::sync_merge::revive_connection(&v.db().unwrap(), id).unwrap();
        let new_token = v.dab_sync_incarnation_inner(id).unwrap();
        assert_ne!(token, new_token);
        v.clone()
            .import_dab_snapshot_inner(id, new_token, capture)
            .unwrap();
        let current = v.connection_account_selection_snapshot(id).unwrap();
        assert_eq!(
            old.choices
                .iter()
                .map(|c| &c.account_ref)
                .collect::<Vec<_>>(),
            current
                .choices
                .iter()
                .map(|c| &c.account_ref)
                .collect::<Vec<_>>()
        );
        assert!(
            v.clone()
                .set_connection_account_choices_from_snapshot(id, old, vec![])
                .is_err()
        );
        assert!(v.connection_account_choices(id).unwrap()[0].enabled);
    }

    #[test]
    fn dab_race_review_deleted_login_cannot_save_account_choices() {
        let dir = crate::test_support::TempDir::new("dab_deleted_choice");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let key = crate::connectors::account_selection::key(&v.db().unwrap(), id).unwrap();
        v.delete_bank_connection(id).unwrap();
        // A late save, even an empty choice, must not recreate settings under
        // the key the deleted access and its successor can share.
        assert!(
            v.clone()
                .set_connection_account_choices(id, vec![])
                .is_err()
        );
        assert_eq!(Vault::setting_inner(&v.db().unwrap(), &key).unwrap(), None);
        crate::sync_merge::revive_connection(&v.db().unwrap(), id).unwrap();
        assert!(v.connection_account_choices(id).unwrap().is_empty());
    }

    #[test]
    fn dab_race_review_rejected_restore_does_not_commit_choices() {
        let dir = crate::test_support::TempDir::new("dab_choice_atomic");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        v.clone()
            .import_dab_snapshot_inner(id, token, cash_capture("1234567890", "10,00"))
            .unwrap();
        let (key, before) = {
            let db = v.db().unwrap();
            // An archived legacy twin cannot be restored beside the native active row.
            db.execute("INSERT INTO accounts(connection_id,group_id,external_ref,name,bank_name,account_number,kind,currency,archived_unix,balance_cents)
                VALUES (?1,(SELECT MIN(id) FROM account_groups),'moneymoney-db:archived','Old','DAB BNP Paribas','1234567890','checking','EUR',1,500)", [id]).unwrap();
            let key = crate::connectors::account_selection::key(&db, id).unwrap();
            let before = Vault::setting_inner(&db, &key).unwrap();
            (key, before)
        };
        let refs = v
            .connection_account_choices(id)
            .unwrap()
            .into_iter()
            .map(|c| c.account_ref)
            .collect();
        assert!(v.clone().set_connection_account_choices(id, refs).is_err());
        let db = v.db().unwrap();
        assert_eq!(Vault::setting_inner(&db, &key).unwrap(), before);
        let still_archived: bool = db.query_row("SELECT archived_unix IS NOT NULL FROM accounts WHERE external_ref='moneymoney-db:archived'", [], |r| r.get(0)).unwrap();
        assert!(still_archived);
    }

    #[test]
    fn dab_race_review_readded_access_adopts_offline_import_after_native_deletion() {
        for ambiguous in [false, true] {
            let dir = crate::test_support::TempDir::new("dab_readd_offline");
            let v =
                Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
            let id = test_login(&v);
            let token = v.dab_sync_incarnation_inner(id).unwrap();
            let capture = cash_capture("1234567890", "10,00");
            v.clone()
                .import_dab_snapshot_inner(id, token, capture.clone())
                .unwrap();
            let native = v.list_accounts().unwrap()[0].id;
            v.delete_bank_connection(id).unwrap();
            let (imported, twin, stamp) = {
                let db = v.db().unwrap();
                let insert = |reference: &str| {
                    db.execute("INSERT INTO accounts(group_id,external_ref,name,bank_name,account_number,kind,currency,balance_cents,note,created_ms)
                        VALUES ((SELECT MIN(id) FROM account_groups),?1,'Offline','DAB BNP Paribas','1234567890','checking','EUR',500,'Keep imported notes',1)", [reference]).unwrap();
                    db.last_insert_rowid()
                };
                let imported = insert("moneymoney-db:offline");
                let twin = ambiguous.then(|| insert("moneymoney-db:offline-twin"));
                let stamp: i64 = db
                    .query_row(
                        "SELECT deleted_ms FROM accounts WHERE id=?1",
                        [native],
                        |r| r.get(0),
                    )
                    .unwrap();
                (imported, twin, stamp)
            };
            crate::sync_merge::revive_connection(&v.db().unwrap(), id).unwrap();
            let current = v.dab_sync_incarnation_inner(id).unwrap();
            assert_ne!(token, current);
            if let Some(twin) = twin {
                // Ambiguity must fail closed even after the canonical tombstone
                // would be retired; retirement belongs to the same transaction.
                assert!(
                    v.clone()
                        .import_dab_snapshot_inner(id, current, capture.clone())
                        .is_err()
                );
                let reference: String = v
                    .db()
                    .unwrap()
                    .query_row(
                        "SELECT external_ref FROM accounts WHERE id=?1",
                        [native],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(reference, "cash:1234567890");
                v.set_account_archived(twin, true).unwrap();
            }
            v.clone()
                .import_dab_snapshot_inner(id, current, capture)
                .unwrap();
            let db = v.db().unwrap();
            let active: i64 = db.query_row("SELECT COUNT(*) FROM accounts WHERE deleted_ms IS NULL AND archived_unix IS NULL", [], |r| r.get(0)).unwrap();
            assert_eq!(active, 1);
            let (actual,balance,note,created): (i64,i64,String,i64) = db.query_row("SELECT id,balance_cents,note,created_ms FROM accounts WHERE connection_id=?1 AND external_ref='cash:1234567890' AND deleted_ms IS NULL", [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
            assert_eq!(
                (actual, balance, note),
                (imported, 1000, "Keep imported notes".into())
            );
            // A peer merging the old retirement must recognize this as the new generation.
            assert!(created > stamp);
            let (deleted, reference): (bool, String) = db
                .query_row(
                    "SELECT deleted_ms IS NOT NULL, external_ref FROM accounts WHERE id=?1",
                    [native],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert!(deleted && reference.starts_with("retired-account:"));
        }
    }

    #[test]
    fn dab_pending_products_survive_partial_captures_and_replay() {
        let dir = crate::test_support::TempDir::new("dab_pending_products");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let first = test_login(&v);
        let second = {
            let db = v.db().unwrap();
            db.execute("INSERT INTO bank_connections(connector,display_name,login_name) VALUES ('dab','Second','Second')", []).unwrap();
            db.last_insert_rowid()
        };
        let first_token = v.dab_sync_incarnation_inner(first).unwrap();
        let second_token = v.dab_sync_incarnation_inner(second).unwrap();
        for number in ["1234567890", "2345678901"] {
            v.clone()
                .import_dab_snapshot_inner(first, first_token, cash_capture(number, "10,00"))
                .unwrap();
            let summary = v
                .clone()
                .import_dab_snapshot_inner(second, second_token, cash_capture(number, "20,00"))
                .unwrap();
            assert_eq!(summary.accounts_updated, 0);
        }
        let own = v
            .clone()
            .import_dab_snapshot_inner(second, second_token, cash_capture("3456789012", "30,00"))
            .unwrap();
        assert_eq!(own.accounts_updated, 1);
        // A later capture for one pending product supersedes only that product.
        v.clone()
            .import_dab_snapshot_inner(second, second_token, cash_capture("1234567890", "21,00"))
            .unwrap();
        let choices = v.connection_account_choices(second).unwrap();
        assert_eq!(choices.iter().filter(|c| c.pending).count(), 2);
        v.clone()
            .set_connection_account_choices(
                second,
                choices.into_iter().map(|c| c.account_ref).collect(),
            )
            .unwrap();
        let accounts: Vec<_> = v
            .list_accounts()
            .unwrap()
            .into_iter()
            .filter(|a| a.connection_id == Some(second))
            .collect();
        assert_eq!(accounts.len(), 3);
        assert_eq!(
            accounts
                .iter()
                .find(|a| a.account_number == "1234567890")
                .unwrap()
                .balance_cents,
            2100
        );
        assert_eq!(
            accounts
                .iter()
                .find(|a| a.account_number == "2345678901")
                .unwrap()
                .balance_cents,
            2000
        );
        assert!(
            v.pending_account_selection_connections()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn dab_replay_preserves_failed_and_unattempted_products() {
        let dir = crate::test_support::TempDir::new("dab_replay_retry");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let numbers = ["1234567890", "2345678901", "3456789012"];
        for number in numbers {
            let mut data = snapshot(&cash_capture(number, "10,00")).unwrap();
            data.confirm_new_accounts = true;
            assert_eq!(
                super::super::store_dab_fetch(&v, id, token, data)
                    .unwrap()
                    .accounts_updated,
                0
            );
        }
        // A deterministic, vault-local transient DB failure, not the global banking gate.
        v.db().unwrap().execute_batch("CREATE TEMP TRIGGER fail_second_dab BEFORE INSERT ON accounts
            WHEN NEW.external_ref='cash:2345678901' BEGIN SELECT RAISE(ABORT, 'test transient failure'); END;").unwrap();
        let refs: Vec<_> = numbers.iter().map(|n| format!("cash:{n}")).collect();
        let draft = v.connection_account_selection_snapshot(id).unwrap();
        assert!(
            v.clone()
                .set_connection_account_choices_from_snapshot(id, draft.clone(), refs.clone())
                .is_err()
        );
        assert_eq!(v.list_accounts().unwrap().len(), 1);
        {
            let cache = v.pending_account_fetches.lock().unwrap();
            assert_eq!(cache.get(&id).unwrap().len(), 2);
        }
        v.db()
            .unwrap()
            .execute_batch("DROP TRIGGER fail_second_dab")
            .unwrap();
        // A new capture supersedes the earlier failing capture; it must not be replayed again.
        v.clone()
            .import_dab_snapshot_inner(id, token, cash_capture(numbers[1], "12,00"))
            .unwrap();
        // The pre-commit draft is stale. Refreshing after the committed choice
        // allows retrying just the remaining capture, not the completed one.
        assert!(
            v.clone()
                .set_connection_account_choices_from_snapshot(id, draft, refs.clone())
                .is_err()
        );
        let current = v.connection_account_selection_snapshot(id).unwrap();
        v.clone()
            .set_connection_account_choices_from_snapshot(id, current, refs)
            .unwrap();
        let accounts = v.list_accounts().unwrap();
        assert_eq!(accounts.len(), 3);
        assert_eq!(
            accounts
                .iter()
                .find(|a| a.account_number == numbers[1])
                .unwrap()
                .balance_cents,
            1200
        );
        assert!(!v.pending_account_fetches.lock().unwrap().contains_key(&id));
    }

    #[test]
    fn dab_delete_discards_old_queue_but_recreated_login_can_replay() {
        let dir = crate::test_support::TempDir::new("dab_delete_pending");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let old_token = v.dab_sync_incarnation_inner(id).unwrap();
        let mut data = snapshot(&cash_capture("1234567890", "10,00")).unwrap();
        data.confirm_new_accounts = true;
        super::super::store_dab_fetch(&v, id, old_token, data).unwrap();
        assert_eq!(v.pending_account_fetches.lock().unwrap()[&id].len(), 1);
        v.delete_bank_connection(id).unwrap();
        assert!(!v.pending_account_fetches.lock().unwrap().contains_key(&id));
        crate::sync_merge::revive_connection(&v.db().unwrap(), id).unwrap();
        let new_token = v.dab_sync_incarnation_inner(id).unwrap();
        assert_ne!(old_token, new_token);
        let mut data = snapshot(&cash_capture("2345678901", "20,00")).unwrap();
        data.confirm_new_accounts = true;
        super::super::store_dab_fetch(&v, id, new_token, data).unwrap();
        assert_eq!(
            v.pending_account_fetches.lock().unwrap()[&id][0].incarnation,
            Some(new_token)
        );
        v.clone()
            .set_connection_account_choices(id, vec!["cash:2345678901".into()])
            .unwrap();
        let accounts = v.list_accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].account_number, "2345678901");
        assert_eq!(accounts[0].balance_cents, 2000);
        assert!(!v.pending_account_fetches.lock().unwrap().contains_key(&id));
    }

    #[test]
    fn dab_replay_rejects_recreated_login() {
        let dir = crate::test_support::TempDir::new("dab_replay_incarnation");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let old = v.dab_sync_incarnation_inner(id).unwrap();
        let mut data = snapshot(&cash_capture("1234567890", "10,00")).unwrap();
        data.confirm_new_accounts = true;
        super::super::store_dab_fetch(&v, id, old, data).unwrap();
        assert_eq!(v.connection_account_choices(id).unwrap().len(), 1);
        {
            let db = v.db().unwrap();
            db.execute("UPDATE bank_connections SET deleted_ms=1 WHERE id=?1", [id])
                .unwrap();
            crate::sync_merge::revive_connection(&db, id).unwrap();
        }
        assert_ne!(old, v.dab_sync_incarnation_inner(id).unwrap());
        assert!(
            v.clone()
                .set_connection_account_choices(id, vec!["cash:1234567890".into()])
                .is_err()
        );
        assert!(v.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn dab_new_access_rejects_an_existing_live_label() {
        let dir = crate::test_support::TempDir::new("dab_duplicate_label");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        v.update_bank_connection(id, "DAB".into(), "Übung".into())
            .unwrap();
        let duplicate = tr(
            "Diese Bezeichnung wird für diese Bank bereits verwendet. Bitte eine andere Bezeichnung eingeben.",
        );
        for result in [
            v.add_bank_connection(ConnectorKind::Dab, "Other".into(), " üBUNG ".into()),
            v.add_bank_connection_with_bank_code(
                ConnectorKind::Dab,
                "".into(),
                "Other".into(),
                "Übung".into(),
            ),
            v.add_bank_connection_with_bank_code(
                ConnectorKind::Dab,
                "70120400".into(),
                "Other".into(),
                "Übung".into(),
            ),
        ] {
            assert!(
                matches!(result, Err(CoreError::InvalidInput { message }) if message == duplicate)
            );
        }
        let second = {
            let db = v.db().unwrap();
            db.execute("INSERT INTO bank_connections(connector,display_name,login_name) VALUES ('dab','Second','Second')", []).unwrap();
            db.last_insert_rowid()
        };
        assert!(
            matches!(v.update_bank_connection(second, "Other".into(), "übung".into()), Err(CoreError::InvalidInput { message }) if message == duplicate)
        );
        // A rename of the same access remains allowed.
        v.update_bank_connection(id, "DAB renamed".into(), " Übung ".into())
            .unwrap();
        let connections = v.list_bank_connections().unwrap();
        assert_eq!(connections.len(), 2);
        assert_eq!(
            connections
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .display_name,
            "DAB renamed"
        );
        assert_eq!(
            connections
                .iter()
                .find(|c| c.id == second)
                .unwrap()
                .display_name,
            "Second"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn dab_demo_login_allowed_without_browser_support() {
        let dir = crate::test_support::TempDir::new("dab_demo_login");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = v
            .add_bank_connection(ConnectorKind::Dab, "DAB".into(), "demo".into())
            .unwrap();
        assert_eq!(v.list_bank_connections().unwrap()[0].id, id);
        // The magic label still reuses the simulated login on this vault.
        assert_eq!(
            v.add_bank_connection(ConnectorKind::Dab, "DAB".into(), " Demo ".into())
                .unwrap(),
            id
        );
        assert_eq!(v.list_bank_connections().unwrap().len(), 1);
        if !AVAILABLE {
            assert!(v.dab_sync_incarnation(id).is_err());
        }
        let session = v.clone().begin_sync(id, String::new(), false).unwrap();
        assert!(matches!(
            session.start().await.unwrap(),
            super::super::SyncStep::NeedsChallenge { .. }
        ));
        assert!(matches!(
            session
                .submit_code("https://localhost/cb?code=demo".into())
                .await
                .unwrap(),
            super::super::SyncStep::Finished { .. }
        ));
        assert!(
            v.list_accounts()
                .unwrap()
                .iter()
                .any(|a| a.connection_id == Some(id))
        );
    }

    #[test]
    fn dab_mixed_nominal_bonds_and_shares() {
        let mut d = json!({"product":"depot","number":"000000001234","opening":"","balance":"540,00 EUR","date":"","rows":[
            ["Test bond","BOND01","1.000 EUR","Anleihe","","90,00","900,00","EUR","80,00","EUR","400,00","-500,00","-55,56%"],
            ["Test share","TEST01","10","Aktie","","12,00","120,00","EUR","14,00","EUR","140,00","+20,00","+16,67%"]
        ]});
        let data = snapshot(&d.to_string()).unwrap();
        let bond = &data.holdings[0];
        assert!(bond.classification.asset_class.is_some());
        assert_eq!(bond.holding.quantity, 1000.0);
        assert_eq!(bond.holding.current_price_cents, 8000);
        assert_eq!(bond.holding.purchase_price_cents, 9000);
        assert_eq!(bond.holding.value_cents, 40000);
        assert_eq!(bond.holding.profit_loss_purchase_cents, Some(-50000));
        assert_eq!(data.holdings[1].holding.current_price_cents, 1400);
        d["balance"] = json!("540,01 EUR");
        assert!(snapshot(&d.to_string()).is_err());
        d["balance"] = json!("540,00 EUR");
        for bad in ["1.000 USD", "10.00 EUR", "1.000 EUR EUR", "0 EUR"] {
            d["rows"][0][2] = json!(bad);
            assert!(snapshot(&d.to_string()).is_err());
        }
        d["rows"][0][2] = json!("1.000 EUR");
        d["rows"][0][3] = json!("Aktie");
        assert!(snapshot(&d.to_string()).is_err());
    }
    #[test]
    fn dab_review_rejects_negative_holding_even_when_total_reconciles() {
        let dir = crate::test_support::TempDir::new("dab_negative_value");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let mut d = json!({"product":"depot","number":"1234567890","opening":"","balance":"100,00 EUR","date":"","rows":[
            ["Zero value","TEST01","10","Aktie","","12,00","120,00","EUR","0,00","EUR","0,00","-120,00","-100%"],
            ["Positive value","TEST02","10","Aktie","","12,00","120,00","EUR","10,00","EUR","100,00","-20,00","-16,67%"]
        ]});
        // Zero market value and negative profit/loss are valid.
        v.clone()
            .import_dab_snapshot_inner(id, token, d.to_string())
            .unwrap();
        let account = v.list_accounts().unwrap()[0].id;
        // A corrupt negative market value can be offset by another row, leaving
        // the total unchanged. The entire capture must be refused.
        d["rows"][0][10] = json!("-20,00");
        d["rows"][1][10] = json!("120,00");
        assert!(
            v.clone()
                .import_dab_snapshot_inner(id, token, d.to_string())
                .is_err()
        );
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, 10000);
        let holdings = v.list_holdings(account).unwrap();
        assert_eq!(holdings.len(), 2);
        assert_eq!(
            holdings
                .iter()
                .find(|h| h.wkn == "TEST01")
                .unwrap()
                .value_cents,
            0
        );
        assert_eq!(
            holdings
                .iter()
                .find(|h| h.wkn == "TEST02")
                .unwrap()
                .value_cents,
            10000
        );
    }

    #[test]
    fn dab_rejects_malformed_depot_prices_but_accepts_missing_figures() {
        let mut d = json!({"product":"depot","number":"1234567890","opening":"","balance":"100,00 EUR","date":"","rows":[
            ["Demo","TEST01","10","Aktie","","12,00","120,00","EUR","14,00","EUR","100,00","+10,00","+11,11%"]
        ]});
        d["rows"][0][11] = json!("broken");
        assert!(snapshot(&d.to_string()).is_err());
        d["rows"][0][11] = json!("-");
        assert_eq!(
            snapshot(&d.to_string()).unwrap().holdings[0]
                .holding
                .profit_loss_purchase_cents,
            None
        );
        d["rows"][0][5] = json!("broken");
        assert!(snapshot(&d.to_string()).is_err());
        d["rows"][0][5] = json!("");
        assert!(snapshot(&d.to_string()).is_ok());
    }

    #[test]
    fn dab_partial_depot_capture_requires_exact_identity_and_keeps_login_stale() {
        for linked in [false, true] {
            let dir = crate::test_support::TempDir::new("dab_partial");
            let v =
                Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
            let connection = {
                let db = v.db().unwrap();
                // Simulate an existing Mac vault on any platform.
                db.execute(
                    "INSERT INTO bank_connections(connector, display_name, login_name, last_sync_unix)
                     VALUES ('dab', 'DAB BNP Paribas', 'Test', 1)",
                    [],
                ).unwrap();
                let id = db.last_insert_rowid();
                db.execute(
                    "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
                    [],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name,
                         account_number, kind, currency, balance_cents)
                     VALUES (?1, (SELECT MIN(id) FROM account_groups), 'moneymoney-db:other',
                         'Test Depot', 'DAB BNP Paribas', '9876543210', 'brokerage', 'EUR', 7500)",
                    [linked.then_some(id)],
                )
                .unwrap();
                id
            };
            let mut d = json!({"product":"depot","number":"1234567890","opening":"","balance":"100,00 EUR","date":"","rows":[
                ["Demo","TEST01","10","Aktie","","12,00","120,00","EUR","14,00","EUR","100,00","+10,00","+11,11%"]
            ]});
            let first = snapshot(&d.to_string()).unwrap();
            assert!(first.single_account);
            super::super::store_dab_fetch(
                &v,
                connection,
                v.dab_sync_incarnation_inner(connection).unwrap(),
                first,
            )
            .unwrap();
            {
                let db = v.db().unwrap();
                let old: (Option<i64>, i64) = db.query_row(
                    "SELECT connection_id, balance_cents FROM accounts WHERE external_ref = 'moneymoney-db:other'",
                    [], |r| Ok((r.get(0)?, r.get(1)?)),
                ).unwrap();
                assert_eq!(old, (linked.then_some(connection), 7500));
                let (last_sync, last_fetch): (i64, Option<i64>) = db
                    .query_row(
                        "SELECT c.last_sync_unix, a.last_fetch_unix FROM bank_connections c
                     JOIN accounts a ON c.id = a.connection_id
                     WHERE a.external_ref = 'depot:1234567890'",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .unwrap();
                assert_eq!(last_sync, 1);
                assert!(last_fetch.is_some_and(|t| t > 1));
            }
            d["number"] = json!("9876543210");
            super::super::store_dab_fetch(
                &v,
                connection,
                v.dab_sync_incarnation_inner(connection).unwrap(),
                snapshot(&d.to_string()).unwrap(),
            )
            .unwrap();
            let db = v.db().unwrap();
            let (count, stale): (i64, i64) = db
                .query_row(
                    "SELECT COUNT(*), (SELECT last_sync_unix FROM bank_connections WHERE id = ?1)
                 FROM accounts WHERE connection_id = ?1",
                    [connection],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!((count, stale), (2, 1));
            drop(db);
            let incarnation = v.dab_sync_incarnation_inner(connection).unwrap();
            assert!(
                v.complete_dab_account_sync_inner(
                    connection,
                    incarnation,
                    vec!["depot:1234567890".into()]
                )
                .is_err()
            );
            v.complete_dab_account_sync_inner(
                connection,
                incarnation,
                vec!["depot:1234567890".into(), "depot:9876543210".into()],
            )
            .unwrap();
            let fresh: i64 = v
                .db()
                .unwrap()
                .query_row(
                    "SELECT last_sync_unix FROM bank_connections WHERE id = ?1",
                    [connection],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(fresh > 1);
        }
    }

    #[test]
    fn dab_complete_sync_requires_currency_qualified_refs() {
        let dir = crate::test_support::TempDir::new("dab_complete_fx");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let number = "000000001234";
        for currency in ["EUR", "USD"] {
            let capture = json!({"product":"cash","currency":currency,"number":number,
                "opening":"0,00","balance":"0,00","date":"03.02.2026","rows":[]});
            assert_eq!(
                v.clone()
                    .import_dab_snapshot_inner(id, token, capture.to_string())
                    .unwrap()
                    .accounts_updated,
                1
            );
        }
        assert!(
            v.complete_dab_account_sync_inner(id, token, vec![format!("cash:{number}")])
                .is_err()
        );
        v.complete_dab_account_sync_inner(
            id,
            token,
            vec![format!("cash:{number}"), format!("cash:USD:{number}")],
        )
        .unwrap();
    }

    #[test]
    fn dab_rejects_future_balance_and_out_of_period_booking() {
        let mut c = json!({"product":"cash","currency":"EUR","number":"1234567890","opening":"0,00",
            "balance":"12,34","date":"03.02.2026","rows":[["01.02.2026","12,34","","01.02.2026","","Ertrag"]]});
        assert!(snapshot(&c.to_string()).is_ok());
        c["date"] = json!("31.12.9999");
        assert!(snapshot(&c.to_string()).is_err());
        c["date"] = json!("03.02.2026");
        c["rows"][0][0] = json!("04.02.2026");
        assert!(snapshot(&c.to_string()).is_err());
        c["rows"][0][0] = json!("01.02.2026");
        c["rows"][0][3] = json!("06.03.2026");
        assert!(snapshot(&c.to_string()).is_ok());
        c["rows"][0][3] = json!("31.12.9999");
        assert!(snapshot(&c.to_string()).is_err());
    }

    #[test]
    fn dab_zero_total_empty_depot_clears_previous_holdings() {
        let dir = crate::test_support::TempDir::new("dab_empty_depot");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let mut d = json!({"product":"depot","number":"1234567890","opening":"","balance":"100,00 EUR","date":"","rows":[
            ["Demo","TEST01","10","Aktie","","12,00","120,00","EUR","14,00","EUR","100,00","+10,00","+11,11%"]
        ]});
        v.clone()
            .import_dab_snapshot_inner(id, v.dab_sync_incarnation_inner(id).unwrap(), d.to_string())
            .unwrap();
        let account = v.list_accounts().unwrap()[0].id;
        assert_eq!(v.list_holdings(account).unwrap().len(), 1);
        d["rows"] = json!([]);
        assert!(
            v.clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    d.to_string()
                )
                .is_err()
        );
        assert_eq!(v.list_holdings(account).unwrap().len(), 1);
        d["balance"] = json!("0,00 EUR");
        v.clone()
            .import_dab_snapshot_inner(id, v.dab_sync_incarnation_inner(id).unwrap(), d.to_string())
            .unwrap();
        assert!(v.list_holdings(account).unwrap().is_empty());
    }

    #[test]
    fn dab_old_incarnation_cannot_recreate_keychain_mapping() {
        let dir = crate::test_support::TempDir::new("dab_profile_incarnation");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let old = v.dab_sync_incarnation_inner(id).unwrap();
        let first = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            v.dab_credential_profile_inner(id, old, first.clone())
                .unwrap(),
            first
        );
        v.delete_bank_connection(id).unwrap();
        let next = uuid::Uuid::new_v4().to_string();
        assert!(
            v.dab_credential_profile_inner(id, old, next.clone())
                .is_err()
        );
        crate::sync_merge::revive_connection(&v.db().unwrap(), id).unwrap();
        let current = v.dab_sync_incarnation_inner(id).unwrap();
        assert!(
            v.dab_credential_profile_inner(id, old, next.clone())
                .is_err()
        );
        assert_eq!(
            v.dab_credential_profile_inner(id, current, next.clone())
                .unwrap(),
            next
        );
        assert!(
            v.get_setting("web.dab_keychain.removed".into())
                .unwrap()
                .unwrap()
                .contains(&first)
        );
    }

    #[test]
    fn dab_profile_allocation_never_reuses_queued_keychain_uuid() {
        let dir = crate::test_support::TempDir::new("dab_profile_queued");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let incarnation = v.dab_sync_incarnation_inner(id).unwrap();
        let old = uuid::Uuid::new_v4().to_string();
        let fresh = uuid::Uuid::new_v4().to_string();
        v.set_setting(
            crate::vault::accounts::DAB_KEYCHAINS_REMOVED.into(),
            old.to_uppercase(),
        )
        .unwrap();
        assert!(
            v.dab_credential_profile_inner(id, incarnation, old.clone())
                .is_err()
        );
        let key = format!("web.portal_store.{id}");
        v.set_setting(key.clone(), old.clone()).unwrap();
        assert!(
            v.dab_credential_profile_inner(id, incarnation, old.clone())
                .is_err()
        );
        assert_eq!(
            v.dab_credential_profile_inner(id, incarnation, fresh.clone())
                .unwrap(),
            fresh
        );
        assert_eq!(v.get_setting(key).unwrap().as_deref(), Some(fresh.as_str()));
        assert_eq!(
            v.get_setting(crate::vault::accounts::DAB_KEYCHAINS_REMOVED.into())
                .unwrap()
                .as_deref(),
            Some(old.to_uppercase().as_str())
        );
    }

    #[test]
    fn dab_forgetting_credentials_revokes_mapping_before_cleanup() {
        let dir = crate::test_support::TempDir::new("dab_profile_forget");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let incarnation = v.dab_sync_incarnation_inner(id).unwrap();
        let old = uuid::Uuid::new_v4().to_string();
        let next = uuid::Uuid::new_v4().to_string();
        v.dab_credential_profile_inner(id, incarnation, old.clone())
            .unwrap();
        v.dab_rotate_credential_profile_inner(id, incarnation, old.clone(), next.clone())
            .unwrap();
        assert_eq!(
            v.dab_credential_profile_inner(id, incarnation, old.clone())
                .unwrap(),
            next
        );
        assert!(
            v.dab_rotate_credential_profile_inner(
                id,
                incarnation,
                old.clone(),
                uuid::Uuid::new_v4().to_string()
            )
            .is_err()
        );
        assert!(
            v.dab_rotate_credential_profile_inner(id, incarnation, next.clone(), old.clone())
                .is_err()
        );
        assert_eq!(
            v.get_setting("web.dab_keychain.removed".into())
                .unwrap()
                .as_deref(),
            Some(old.as_str())
        );
        v.acknowledge_removed_portal_stores(true, vec![old])
            .unwrap();
        assert!(
            v.get_setting("web.dab_keychain.removed".into())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn dab_completion_rejects_recreated_login() {
        let dir = crate::test_support::TempDir::new("dab_incarnation");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let old = v.dab_sync_incarnation_inner(id).unwrap();
        {
            let db = v.db().unwrap();
            db.execute(
                "UPDATE bank_connections SET deleted_ms = 1 WHERE id = ?1",
                [id],
            )
            .unwrap();
        }
        assert!(v.dab_sync_incarnation_inner(id).is_err());
        crate::sync_merge::revive_connection(&v.db().unwrap(), id).unwrap();
        let current = v.dab_sync_incarnation_inner(id).unwrap();
        assert_ne!(old, current);
        let cash = json!({"product":"cash","currency":"EUR","number":"1234567890","opening":"0,00",
            "balance":"0,00","date":"03.02.2026","rows":[]});
        let refs = vec!["cash:1234567890".into()];
        assert!(
            v.clone()
                .import_dab_snapshot_inner(id, old, cash.to_string())
                .is_err()
        );
        assert!(v.list_accounts().unwrap().is_empty());
        assert!(
            v.complete_dab_account_sync_inner(id, old, refs.clone())
                .is_err()
        );
        v.clone()
            .import_dab_snapshot_inner(id, current, cash.to_string())
            .unwrap();
        v.complete_dab_account_sync_inner(id, current, refs)
            .unwrap();
        let mut old_cash = cash;
        old_cash["opening"] = json!("99,99");
        old_cash["balance"] = json!("99,99");
        assert!(
            v.clone()
                .import_dab_snapshot_inner(id, old, old_cash.to_string())
                .is_err()
        );
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, 0);
        let scoped = v
            .list_sync_log(crate::sync_log::SyncLogFilter {
                connection_id: Some(id),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].outcome, SyncLogOutcome::Ok);
        let all = v.list_sync_log(Default::default()).unwrap();
        assert_eq!(
            all.iter()
                .filter(|e| e.connection_id.is_none() && e.outcome == SyncLogOutcome::Error)
                .count(),
            2
        );
    }

    #[test]
    fn dab_empty_period_reconciles_and_keeps_history() {
        let dir = crate::test_support::TempDir::new("dab_empty");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let mut c = json!({"product":"cash","currency":"CHF","number":"000000001234","opening":"0,00","balance":"12,34","date":"03.02.2026","rows":[["01.02.2026","12,34","","01.02.2026","","Ertrag"]]});
        v.clone()
            .import_dab_snapshot_inner(id, v.dab_sync_incarnation_inner(id).unwrap(), c.to_string())
            .unwrap();
        c["date"] = json!("04.04.2026");
        c["rows"] = json!([]);
        assert!(snapshot(&c.to_string()).is_err());
        c["opening"] = json!("12,34");
        let summary = v
            .clone()
            .import_dab_snapshot_inner(id, v.dab_sync_incarnation_inner(id).unwrap(), c.to_string())
            .unwrap();
        assert_eq!(summary.transactions_imported, 0);
        let state:(i64,String,i64)=v.db().unwrap().query_row("SELECT a.balance_cents,a.balance_date,COUNT(t.id) FROM accounts a LEFT JOIN transactions t ON t.account_id=a.id AND t.deleted_ms IS NULL WHERE a.connection_id=?1 GROUP BY a.id",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(state, (1234, "2026-04-04".into(), 1));
        let account = v.list_accounts().unwrap()[0].id;
        // An older build could persist a future balance date. A confirmed
        // current capture must be able to repair that invalid cutoff.
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET balance_date = '9999-12-31' WHERE id = ?1",
                [account],
            )
            .unwrap();
        v.clone()
            .import_dab_snapshot_inner(id, v.dab_sync_incarnation_inner(id).unwrap(), c.to_string())
            .unwrap();
        c["date"] = json!("01.04.2026");
        let stale = snapshot(&c.to_string()).unwrap();
        assert!(
            super::super::store_dab_fetch(&v, id, v.dab_sync_incarnation_inner(id).unwrap(), stale)
                .is_err()
        );
        v.set_account_archived(account, true).unwrap();
        c["date"] = json!("05.04.2026");
        assert_eq!(
            v.clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    c.to_string()
                )
                .unwrap()
                .accounts_updated,
            0
        );
        let date: String = v
            .db()
            .unwrap()
            .query_row(
                "SELECT balance_date FROM accounts WHERE id=?1",
                [account],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(date, "2026-04-04");
        assert!(
            v.clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    "{}".into()
                )
                .is_err()
        );
        let log = v.list_sync_log(Default::default()).unwrap();
        assert_eq!(log[0].outcome, SyncLogOutcome::Error);
        assert_eq!(log[1].outcome, SyncLogOutcome::Partial);
        assert_eq!(log[2].outcome, SyncLogOutcome::Ok);
        c["product"] = json!("depot");
        c["currency"] = json!("EUR");
        c["balance"] = json!("0,00");
        assert!(snapshot(&c.to_string()).is_ok());
        c["balance"] = json!("1,00");
        assert!(snapshot(&c.to_string()).is_err());
    }
    #[test]
    fn dab_currency_subaccounts_keep_balances_and_bookings_separate() {
        let dir = crate::test_support::TempDir::new("dab_fx");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let mut c = json!({"product":"cash","number":"000000001234","opening":"0,00","balance":"10,25","date":"03.02.2026","rows":[["01.02.2026","10,25","","01.02.2026","","Ertrag"]]});
        assert!(snapshot(&c.to_string()).is_err());
        for currency in ["EUR", "CHF", "USD"] {
            c["currency"] = json!(currency);
            for expected in [1, 0] {
                assert_eq!(
                    v.clone()
                        .import_dab_snapshot_inner(
                            id,
                            v.dab_sync_incarnation_inner(id).unwrap(),
                            c.to_string()
                        )
                        .unwrap()
                        .transactions_imported,
                    expected
                );
            }
            let count:i64=v.db().unwrap().query_row("SELECT COUNT(*) FROM accounts a JOIN transactions t ON t.account_id=a.id WHERE a.currency=?1 AND t.currency=?1 AND a.balance_cents=1025 AND t.amount_cents=1025",[currency],|r|r.get(0)).unwrap();
            assert_eq!(count, 1);
        }
        assert_eq!(v.list_accounts().unwrap().len(), 3);
        let number = "000000001234";
        assert!(
            v.dab_post_needed_inner(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                number.into(),
                "42".into()
            )
            .unwrap()
        );
        assert!(
            v.clone()
                .import_dab_post_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    b"%PDF-1.4\n%%EOF".to_vec(),
                    "42".into()
                )
                .unwrap()
        );
        assert!(
            !v.dab_post_needed_inner(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                number.into(),
                "42".into()
            )
            .unwrap()
        );
        let target: Option<i64> = v
            .db()
            .unwrap()
            .query_row(
                "SELECT account_id FROM booking_documents WHERE title='Test'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(target, None);
        c["currency"] = json!("chf");
        assert!(snapshot(&c.to_string()).is_err());
    }
    #[test]
    fn dab_promotes_manual_pdf_without_changing_original_account_after_fx_discovery() {
        let dir = crate::test_support::TempDir::new("dab_pdf_promotion_fx");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let incarnation = v.dab_sync_incarnation_inner(id).unwrap();
        let number = "000000001234";
        let bytes = b"%PDF-1.4\n%%EOF".to_vec();
        let mut c = json!({"product":"cash","number":number,"currency":"EUR","opening":"0,00","balance":"0,00","date":"03.02.2026","rows":[]});
        v.clone()
            .import_dab_snapshot_inner(id, incarnation, c.to_string())
            .unwrap();
        assert!(
            v.clone()
                .import_dab_pdf_inner(
                    id,
                    incarnation,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes.clone()
                )
                .unwrap()
        );
        let original: (i64, Option<i64>, String) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT id, account_id, uuid FROM booking_documents",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert!(original.1.is_some());
        c["currency"] = json!("USD");
        v.clone()
            .import_dab_snapshot_inner(id, incarnation, c.to_string())
            .unwrap();
        assert_eq!(
            dab_document_account(&v.db().unwrap(), id, number).unwrap(),
            None
        );
        assert!(
            v.dab_post_needed_inner(id, incarnation, number.into(), "42".into())
                .unwrap()
        );
        assert!(
            !v.clone()
                .import_dab_post_inner(
                    id,
                    incarnation,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes,
                    "42".into()
                )
                .unwrap()
        );
        assert!(
            !v.dab_post_needed_inner(id, incarnation, number.into(), "42".into())
                .unwrap()
        );
        let still: (i64, Option<i64>, String) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT id, account_id, uuid FROM booking_documents",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((still.0, still.1), (original.0, original.1));
        assert_ne!(
            still.2, original.2,
            "promoted UUID distinguishes bank identities across vaults"
        );
    }

    #[test]
    fn dab_recapture_cannot_report_success_before_known_deletion_second() {
        let dir = crate::test_support::TempDir::new("dab_recapture_guard");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let incarnation = v.dab_sync_incarnation_inner(id).unwrap();
        let number = "000000001234";
        let capture = json!({"product":"cash","number":number,"currency":"EUR","opening":"0,00","balance":"0,00","date":"03.02.2026","rows":[]});
        v.clone()
            .import_dab_snapshot_inner(id, incarnation, capture.to_string())
            .unwrap();
        let save = || {
            v.clone().import_dab_post_inner(
                id,
                incarnation,
                number.into(),
                "Test".into(),
                "03.02.2026".into(),
                b"%PDF-1.4\n%%EOF".to_vec(),
                "42".into(),
            )
        };
        assert!(save().unwrap());
        let doc = v
            .db()
            .unwrap()
            .query_row("SELECT id FROM booking_documents", [], |r| r.get(0))
            .unwrap();
        v.delete_document(doc).unwrap();
        // Fix a known future/equal-second timestamp, so the test cannot race the clock.
        v.db()
            .unwrap()
            .execute(
                "UPDATE document_tombstones SET deleted_ms=?1",
                [crate::dates::now_ms() + 60_000],
            )
            .unwrap();
        assert!(save().is_err());
        let count: i64 = v
            .db()
            .unwrap()
            .query_row("SELECT count(*) FROM booking_documents", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        v.db()
            .unwrap()
            .execute("UPDATE document_tombstones SET deleted_ms=1", [])
            .unwrap();
        assert!(save().unwrap());
    }

    #[test]
    fn dab_local_promotion_uses_bank_capture_time_and_checks_deletion() {
        let dir = crate::test_support::TempDir::new("dab_local_promotion_time");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let incarnation = v.dab_sync_incarnation_inner(id).unwrap();
        let number = "000000001234";
        let capture = json!({"product":"cash","number":number,"currency":"EUR","opening":"0,00","balance":"0,00","date":"03.02.2026","rows":[]});
        v.clone()
            .import_dab_snapshot_inner(id, incarnation, capture.to_string())
            .unwrap();
        let bytes = b"%PDF-1.4\n%%EOF".to_vec();
        assert!(
            v.clone()
                .import_dab_pdf_inner(
                    id,
                    incarnation,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes.clone()
                )
                .unwrap()
        );
        let identity = || {
            v.db()
                .unwrap()
                .query_row(
                    "SELECT id,uuid,source_url,created_at FROM booking_documents",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)?,
                        ))
                    },
                )
                .unwrap()
        };
        let db = v.db().unwrap();
        db.execute("UPDATE booking_documents SET created_at=1", [])
            .unwrap();
        let source = dab_source(&db, id, number, "42").unwrap();
        db.execute("INSERT INTO document_tombstones(uuid,content_sha256,source_url,deleted_ms) SELECT 'previous-bank-capture',content_sha256,?1,?2 FROM booking_documents", rusqlite::params![source, crate::dates::now_ms() + 60_000]).unwrap();
        drop(db);
        let before = identity();
        let save = || {
            v.clone().import_dab_post_inner(
                id,
                incarnation,
                number.into(),
                "Test".into(),
                "03.02.2026".into(),
                bytes.clone(),
                "42".into(),
            )
        };
        assert!(save().is_err());
        assert_eq!(identity(), before);
        v.db()
            .unwrap()
            .execute("UPDATE document_tombstones SET deleted_ms=2000", [])
            .unwrap();
        let captured = crate::dates::now_ms() / 1000;
        assert!(!save().unwrap());
        let after = identity();
        assert_eq!(after.0, before.0);
        assert_ne!(after.1, before.1);
        assert_eq!(after.2, source);
        assert!(after.3 >= captured);
        assert!(after.3 > before.3);
    }

    #[test]
    fn dab_documents_merge_across_local_connection_ids_and_capture_methods() {
        let number = "000000001234";
        // Same portable login, different local IDs, and both capture methods.
        for mode in [
            "post",
            "manual",
            "promoted",
            "shared_promoted",
            "shared_promoted_deleted",
            "legacy",
            "deleted",
            "deleted_same_second",
            "distinct_access",
            "distinct_bank_id",
            "distinct_deleted",
        ] {
            let dir = crate::test_support::TempDir::new("dab_document_merge");
            let make = |name: &str, connection: i64| {
                let v = Vault::open(dir.join(name).to_string_lossy().into(), vec![7; 32]).unwrap();
                let db = v.db().unwrap();
                db.execute(
                    "INSERT INTO bank_connections(id, connector, display_name, login_name, sync_key, sync_origins)
                     VALUES (?1, 'dab', 'DAB', 'Test', 'synthetic-shared-dab-key', json_array('synthetic-shared-dab-origin'))",
                    [connection],
                ).unwrap();
                db.execute(
                    "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
                    [],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number)
                     VALUES (?1, (SELECT id FROM account_groups WHERE name = 'Test'), ?2, 'Test', ?3)",
                    rusqlite::params![connection, format!("cash:{number}"), number],
                ).unwrap();
                drop(db);
                v
            };
            let a = make("a.db", 7);
            let b = make("b.db", 42);
            if mode == "distinct_access" || mode == "distinct_deleted" {
                b.db().unwrap().execute(
                    "UPDATE bank_connections SET login_name='Other', sync_key='other-key', sync_origins=json_array('other-origin')", []
                ).unwrap();
            }
            let bytes = b"%PDF-1.4\nTest\n%%EOF".to_vec();
            let post = |v: &Arc<Vault>, id| {
                v.clone()
                    .import_dab_post_inner(
                        id,
                        v.dab_sync_incarnation_inner(id).unwrap(),
                        number.into(),
                        "Test".into(),
                        "03.02.2026".into(),
                        bytes.clone(),
                        "42".into(),
                    )
                    .unwrap()
            };
            let manual = |v: &Arc<Vault>, id| {
                v.clone()
                    .import_dab_pdf_inner(
                        id,
                        v.dab_sync_incarnation_inner(id).unwrap(),
                        number.into(),
                        "Test".into(),
                        "03.02.2026".into(),
                        bytes.clone(),
                    )
                    .unwrap()
            };
            if mode == "shared_promoted" || mode == "shared_promoted_deleted" {
                assert!(manual(&a, 7));
                assert!(manual(&b, 42));
                let shared: String = a
                    .db()
                    .unwrap()
                    .query_row("SELECT uuid FROM booking_documents", [], |r| r.get(0))
                    .unwrap();
                b.db()
                    .unwrap()
                    .execute("UPDATE booking_documents SET uuid=?1", [&shared])
                    .unwrap();
                assert!(!post(&a, 7));
                assert!(
                    !b.clone()
                        .import_dab_post_inner(
                            42,
                            b.dab_sync_incarnation_inner(42).unwrap(),
                            number.into(),
                            "Test".into(),
                            "03.02.2026".into(),
                            bytes.clone(),
                            "43".into()
                        )
                        .unwrap()
                );
                let uuid = |v: &Vault| -> String {
                    v.db()
                        .unwrap()
                        .query_row("SELECT uuid FROM booking_documents", [], |r| r.get(0))
                        .unwrap()
                };
                assert_ne!(uuid(&a), uuid(&b));
                assert_ne!(uuid(&a), shared);
                assert_ne!(uuid(&b), shared);
                if mode == "shared_promoted_deleted" {
                    let id = a
                        .db()
                        .unwrap()
                        .query_row("SELECT id FROM booking_documents", [], |r| r.get(0))
                        .unwrap();
                    a.delete_document(id).unwrap();
                }
            } else if mode == "promoted" {
                assert!(manual(&a, 7));
                assert!(manual(&b, 42));
                assert!(!post(&a, 7));
                assert!(
                    b.dab_post_needed_inner(
                        42,
                        b.dab_sync_incarnation_inner(42).unwrap(),
                        number.into(),
                        "42".into()
                    )
                    .unwrap()
                );
            } else {
                assert!(post(&a, 7));
                if mode == "manual" {
                    assert!(manual(&b, 42));
                } else {
                    assert!(post(&b, 42));
                }
            }
            if mode == "post" {
                let source = |v: &Vault| -> String {
                    v.db()
                        .unwrap()
                        .query_row("SELECT source_url FROM booking_documents", [], |r| r.get(0))
                        .unwrap()
                };
                assert_eq!(source(&a), source(&b));
                assert!(!source(&a).contains("Test"));
            }
            if mode == "distinct_bank_id" {
                b.db().unwrap().execute(
                    "UPDATE booking_documents SET source_url=replace(source_url, ':post:000000001234:42', ':post:000000001234:43')", []
                ).unwrap();
            }
            if mode == "legacy" || mode == "deleted" || mode == "deleted_same_second" {
                b.db()
                    .unwrap()
                    .execute(
                        "UPDATE booking_documents SET source_url = ?1",
                        [format!("dab:42:post:{number}:42")],
                    )
                    .unwrap();
                assert!(
                    !b.dab_post_needed_inner(
                        42,
                        b.dab_sync_incarnation_inner(42).unwrap(),
                        number.into(),
                        "42".into()
                    )
                    .unwrap()
                );
            }
            if ["deleted", "deleted_same_second", "distinct_deleted"].contains(&mode) {
                a.db()
                    .unwrap()
                    .execute("UPDATE booking_documents SET created_at = 1", [])
                    .unwrap();
                b.db()
                    .unwrap()
                    .execute("UPDATE booking_documents SET created_at = 1", [])
                    .unwrap();
                let id = a
                    .db()
                    .unwrap()
                    .query_row("SELECT id FROM booking_documents", [], |r| r.get(0))
                    .unwrap();
                a.delete_document(id).unwrap();
                if mode == "deleted_same_second" {
                    let seconds: i64 = a
                        .db()
                        .unwrap()
                        .query_row("SELECT deleted_ms/1000 FROM document_tombstones", [], |r| {
                            r.get(0)
                        })
                        .unwrap();
                    b.db()
                        .unwrap()
                        .execute("UPDATE booking_documents SET created_at=?1", [seconds])
                        .unwrap();
                }
            }
            a.checkpoint().unwrap();
            b.checkpoint().unwrap();
            a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
            a.checkpoint().unwrap();
            b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
            for v in [&a, &b] {
                assert_eq!(
                    v.list_bank_connections().unwrap().len(),
                    if mode == "distinct_access" || mode == "distinct_deleted" {
                        2
                    } else {
                        1
                    }
                );
                let count: i64 = v
                    .db()
                    .unwrap()
                    .query_row("SELECT COUNT(*) FROM booking_documents", [], |r| r.get(0))
                    .unwrap();
                let expected = match mode {
                    "deleted" | "deleted_same_second" => 0,
                    "distinct_access" | "distinct_bank_id" | "shared_promoted" => 2,
                    _ => 1,
                };
                assert_eq!(count, expected, "{mode}");
                if mode == "manual" || mode == "promoted" {
                    let id = v.list_bank_connections().unwrap()[0].id;
                    assert!(
                        !v.dab_post_needed_inner(
                            id,
                            v.dab_sync_incarnation_inner(id).unwrap(),
                            number.into(),
                            "42".into()
                        )
                        .unwrap(),
                        "{mode}"
                    );
                }
            }
        }
    }

    #[test]
    fn dab_document_resolver_counts_archived_matches_before_routing() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE accounts (id INTEGER, connection_id INTEGER, external_ref TEXT, currency TEXT, deleted_ms INTEGER, archived_unix INTEGER);
             CREATE TABLE bank_connections (id INTEGER, sync_key TEXT);
             INSERT INTO bank_connections VALUES (7, 'dab-test-key');
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);
             INSERT INTO accounts VALUES (1, 7, 'cash:000000001234', 'EUR', NULL, NULL);",
        )
        .unwrap();
        let number = "000000001234";
        assert_eq!(dab_document_account(&db, 7, number).unwrap(), Some(1));
        // A pending/declined USD product has no row yet, but must block
        // the currency-free PDF just like an archived sibling.
        for (reference, enabled, pending, accepted) in [
            ("cash:USD:000000001234", false, false, false),
            ("cash:USD:000000001234", false, true, false),
            ("cash:USD:000000001235", false, false, true),
            ("cash:USD:000000001234", true, false, true),
        ] {
            let choice = json!([{
                "account_ref": reference, "name": "", "number": "", "owner": "",
                "enabled": enabled, "pending": pending, "existing_connection": ""
            }])
            .to_string();
            db.execute(
                "INSERT OR REPLACE INTO settings VALUES ('account_selection:dab-test-key', ?1)",
                [choice],
            )
            .unwrap();
            assert_eq!(dab_document_account(&db, 7, number).is_ok(), accepted);
            assert_eq!(
                matches!(
                    dab_document_account_resolution(&db, 7, number).unwrap(),
                    DabDocumentAccount::Active(_)
                ),
                accepted
            );
        }
        db.execute("DELETE FROM settings", []).unwrap();
        db.execute("UPDATE accounts SET archived_unix = 1 WHERE id = 1", [])
            .unwrap();
        assert!(dab_document_account(&db, 7, number).is_err());
        db.execute_batch(
            "INSERT INTO accounts VALUES (2, 7, 'cash:USD:000000001234', 'USD', NULL, NULL);",
        )
        .unwrap();
        assert!(dab_document_account(&db, 7, number).is_err());
        db.execute("UPDATE accounts SET archived_unix=NULL WHERE id=1", [])
            .unwrap();
        assert_eq!(dab_document_account(&db, 7, number).unwrap(), None);
        // The entire ambiguous number remains excluded if any currency is archived.
        db.execute("UPDATE accounts SET archived_unix=1 WHERE id IN (1, 2)", [])
            .unwrap();
        assert!(dab_document_account(&db, 7, number).is_err());
        db.execute(
            "UPDATE accounts SET archived_unix=NULL WHERE id IN (1, 2)",
            [],
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO accounts VALUES (3, 7, 'depot:000000001234', 'EUR', NULL, NULL);",
        )
        .unwrap();
        assert!(dab_document_account(&db, 7, number).is_err());
        assert!(dab_document_account_resolution(&db, 7, number).is_err());
    }

    #[test]
    fn archived_dab_account_is_rejected_by_post_and_pdf_import() {
        let dir = crate::test_support::TempDir::new("dab_archived_documents");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = 7;
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(id, connector, display_name, login_name)
             VALUES (7, 'dab', 'DAB', 'Test')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
            [],
        )
        .unwrap();
        let number = "000000001234";
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number)
             VALUES (?1, (SELECT id FROM account_groups WHERE name = 'Test'), ?2, 'Test', ?3)",
            rusqlite::params![id, format!("cash:{number}"), number],
        )
        .unwrap();
        drop(db);
        // Verify that the fixture is accepted before archiving.
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        assert!(
            v.dab_post_account_available_inner(id, token, number.into())
                .unwrap()
        );
        assert!(
            v.dab_post_account_available_inner(id, token, "000000009999".into())
                .is_err()
        );
        assert!(
            v.dab_post_account_available_inner(id, token, "invalid".into())
                .is_err()
        );
        assert!(
            v.dab_post_needed_inner(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                number.into(),
                "42".into()
            )
            .unwrap()
        );
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET archived_unix=1 WHERE connection_id=?1",
                [id],
            )
            .unwrap();
        assert!(
            !v.dab_post_account_available_inner(id, token, number.into())
                .unwrap()
        );
        assert!(
            v.dab_post_account_available_inner(id, token + 1, number.into())
                .is_err()
        );
        let bytes = b"%PDF-1.4\nTest\n%%EOF".to_vec();
        assert!(
            v.dab_post_needed_inner(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                number.into(),
                "42".into()
            )
            .is_err()
        );
        assert!(
            v.clone()
                .import_dab_pdf_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes.clone()
                )
                .is_err()
        );
        assert!(
            v.clone()
                .import_dab_post_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes,
                    "42".into(),
                )
                .is_err()
        );
        let count: i64 = v
            .db()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM booking_documents", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET archived_unix=NULL WHERE connection_id=?1",
                [id],
            )
            .unwrap();
        let bytes = b"%PDF-1.4\nTest\n%%EOF".to_vec();
        assert!(
            v.clone()
                .import_dab_pdf_inner(
                    id,
                    token,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes.clone()
                )
                .unwrap()
        );
        let identity = || {
            v.db()
                .unwrap()
                .query_row("SELECT id, uuid FROM booking_documents", [], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })
                .unwrap()
        };
        let before = identity();
        assert!(
            v.dab_post_needed_inner(id, token, number.into(), "42".into())
                .unwrap()
        );
        assert!(
            !v.clone()
                .import_dab_post_inner(
                    id,
                    token,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes.clone(),
                    "42".into()
                )
                .unwrap()
        );
        assert!(
            !v.dab_post_needed_inner(id, token, number.into(), "42".into())
                .unwrap()
        );
        let promoted = identity();
        assert_eq!(promoted.0, before.0, "promotion keeps the local stored row");
        assert_ne!(
            promoted.1, before.1,
            "bank document has its own portable UUID"
        );
        // A disabled connection is not an account-local exclusion.
        v.set_documents_fetch(id, false).unwrap();
        assert!(
            v.dab_post_account_available_inner(id, token, number.into())
                .is_err()
        );
        v.set_documents_fetch(id, true).unwrap();
        // Another ID for the same bytes must not erase the first known ID.
        assert!(
            !v.clone()
                .import_dab_post_inner(
                    id,
                    token,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes,
                    "43".into()
                )
                .unwrap()
        );
        assert!(
            !v.dab_post_needed_inner(id, token, number.into(), "42".into())
                .unwrap()
        );
        let count: i64 = v
            .db()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM booking_documents", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(identity(), promoted);
    }

    #[test]
    fn dab_documents_reject_stale_login_incarnation() {
        let dir = crate::test_support::TempDir::new("dab_document_incarnation");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let old = v.dab_sync_incarnation_inner(id).unwrap();
        v.db()
            .unwrap()
            .execute("UPDATE bank_connections SET deleted_ms=1 WHERE id=?1", [id])
            .unwrap();
        crate::sync_merge::revive_connection(&v.db().unwrap(), id).unwrap();
        let current = v.dab_sync_incarnation_inner(id).unwrap();
        assert_ne!(old, current);
        let cash = json!({"product":"cash","currency":"EUR","number":"1234567890","opening":"0,00","balance":"0,00","date":"03.02.2026","rows":[]});
        v.clone()
            .import_dab_snapshot_inner(id, current, cash.to_string())
            .unwrap();
        let number = "1234567890";
        let bytes = b"%PDF-1.4\n%%EOF".to_vec();
        assert!(
            v.dab_post_needed_inner(id, old, number.into(), "42".into())
                .is_err()
        );
        assert!(
            v.clone()
                .import_dab_post_inner(
                    id,
                    old,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes.clone(),
                    "42".into()
                )
                .is_err()
        );
        assert!(
            v.clone()
                .import_dab_pdf_inner(
                    id,
                    old,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes.clone()
                )
                .is_err()
        );
        assert!(
            v.dab_post_needed_inner(id, current, number.into(), "42".into())
                .unwrap()
        );
        assert!(
            v.clone()
                .import_dab_post_inner(
                    id,
                    current,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    bytes,
                    "42".into()
                )
                .unwrap()
        );
        let logs = v
            .list_sync_log(crate::sync_log::SyncLogFilter {
                connection_id: Some(id),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            logs.iter()
                .filter(|e| e.source == SyncLogSource::Statements)
                .count(),
            1
        );
    }

    #[test]
    fn dab_repeat_sync_preserves_cash_depot_and_pdf() {
        let dir = crate::test_support::TempDir::new("dab");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let d = json!({"product":"depot","number":"000000001234","opening":"","balance":"100,00 EUR","date":"","rows":[["Demo","TEST01","10","Aktie","","12,00","120,00","CAD","14,00","CAD","100,00","+10,00","+11,11%"]]});
        let t = json!([
            "01.02.2026",
            "-5,00",
            "Beispiel",
            "02.02.2026",
            "Demo",
            "Test"
        ]);
        let c = json!({"product":"cash","currency":"EUR","number":"000000005678","opening":"20,00","balance":"10,00","date":"03.02.2026","rows":[t,t]});
        for expected in [2, 0] {
            v.clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    d.to_string(),
                )
                .unwrap();
            let summary = v
                .clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    c.to_string(),
                )
                .unwrap();
            assert_eq!(summary.transactions_imported, expected);
        }
        let mut old = c.clone();
        old["date"] = json!("01.01.2026");
        assert!(
            v.clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    old.to_string()
                )
                .is_err()
        );
        let accounts = v.list_accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        let depot = accounts
            .iter()
            .find(|a| a.kind == AccountKind::Brokerage)
            .unwrap();
        let h = v.list_holdings(depot.id).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].wkn, "TEST01");
        assert_eq!(h[0].current_price_cents, 1000);
        assert_eq!(h[0].native_price_cents, Some(1400));
        let pdf = |n: &str| {
            v.clone().import_dab_pdf_inner(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                n.into(),
                "Test".into(),
                "01.02.2026".into(),
                b"%PDF-1.4\n%%EOF".to_vec(),
            )
        };
        assert!(pdf("000000009999").is_err());
        assert!(pdf("000000001234").unwrap());
        assert!(!pdf("000000001234").unwrap());
        let needed = |n: &str| {
            v.dab_post_needed_inner(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                n.into(),
                "12345".into(),
            )
        };
        assert!(needed("000000009999").is_err());
        assert!(needed("000000001234").unwrap());
        let post = || {
            v.clone().import_dab_post_inner(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                "000000001234".into(),
                "Example".into(),
                "01.02.2026".into(),
                b"%PDF-1.4\nTest\n%%EOF".to_vec(),
                "12345".into(),
            )
        };
        assert!(post().unwrap());
        assert!(!needed("000000001234").unwrap());
        assert!(!post().unwrap());
        let entries = v.list_sync_log(Default::default()).unwrap();
        let pdfs: Vec<_> = entries
            .iter()
            .filter(|e| e.source == SyncLogSource::Statements)
            .map(|e| (e.outcome, e.imported))
            .collect();
        assert_eq!(
            pdfs,
            [
                (SyncLogOutcome::Ok, 0),
                (SyncLogOutcome::Ok, 1),
                (SyncLogOutcome::Ok, 0),
                (SyncLogOutcome::Ok, 1),
                (SyncLogOutcome::Error, 0)
            ]
        );
        let mut bad = d.clone();
        bad["balance"] = json!("99,99 EUR");
        assert!(
            v.clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    bad.to_string()
                )
                .is_err()
        );
        assert_eq!(v.list_holdings(depot.id).unwrap().len(), 1);

        // Distinct product numbers under one login, even with equal last four digits.
        let mut d2 = d.clone();
        d2["number"] = json!("000000011234");
        d2["rows"][0][2] = json!("20");
        d2["rows"][0][10] = json!("200,00");
        d2["balance"] = json!("200,00 EUR");
        let mut c2 = c.clone();
        c2["number"] = json!("000000015678");
        for expected in [2, 0] {
            v.clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    d2.to_string(),
                )
                .unwrap();
            assert_eq!(
                v.clone()
                    .import_dab_snapshot_inner(
                        id,
                        v.dab_sync_incarnation_inner(id).unwrap(),
                        c2.to_string()
                    )
                    .unwrap()
                    .transactions_imported,
                expected
            );
            v.clone()
                .import_dab_snapshot_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    d.to_string(),
                )
                .unwrap();
            assert_eq!(
                v.clone()
                    .import_dab_snapshot_inner(
                        id,
                        v.dab_sync_incarnation_inner(id).unwrap(),
                        c.to_string()
                    )
                    .unwrap()
                    .transactions_imported,
                0
            );
        }
        let accounts = v.list_accounts().unwrap();
        assert_eq!(accounts.len(), 4);
        let other = accounts
            .iter()
            .find(|a| a.kind == AccountKind::Brokerage && a.id != depot.id)
            .unwrap();
        assert_eq!(v.list_holdings(other.id).unwrap()[0].quantity, 20.0);
        assert_eq!(v.list_holdings(depot.id).unwrap()[0].quantity, 10.0);
        assert!(
            v.clone()
                .import_dab_pdf_inner(
                    id,
                    v.dab_sync_incarnation_inner(id).unwrap(),
                    "000000011234".into(),
                    "Test B".into(),
                    "02.02.2026".into(),
                    b"%PDF-1.4\nB\n%%EOF".to_vec()
                )
                .unwrap()
        );
        let target: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT account_id FROM booking_documents WHERE title='Test B'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(target, other.id);
        let mut ambiguous = c.clone();
        ambiguous["number"] = d["number"].clone();
        v.clone()
            .import_dab_snapshot_inner(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                ambiguous.to_string(),
            )
            .unwrap();
        assert!(pdf("000000001234").is_err());
    }
}
