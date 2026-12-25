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
            if booking_date > date {
                return Err(invalid());
            }
            result.transactions.push(RemoteTransaction {
                account_ref: key.clone(),
                booking_date,
                value_date: iso(&row[3])?,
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
/// A DAB capture identifies only the selected product, not the entire login.
/// Never infer its identity from the number of products in this capture.
pub(super) fn adopt_exact(
    db: &rusqlite::Connection,
    connection_id: i64,
    bank_name: &str,
    account: &RemoteAccount,
) -> CoreResult<Option<i64>> {
    use rusqlite::params;
    let number = account.account_number.trim_start_matches('0');
    if number.is_empty() {
        return Ok(None);
    }
    let ids = db
        .prepare(
            "SELECT id FROM accounts
         WHERE kind = ?2 AND upper(currency) = ?3
           AND ltrim(replace(account_number, ' ', ''), '0') = ?4
           AND external_ref NOT LIKE 'retired-account:%'
           AND (archived_unix IS NULL OR deleted_ms IS NOT NULL)
           AND ((connection_id = ?1 AND external_ref LIKE 'moneymoney-db:%')
             OR (connection_id IS NULL AND lower(trim(bank_name)) = lower(trim(?5))))
         LIMIT 2",
        )?
        .query_map(
            params![
                connection_id,
                account.kind.as_str(),
                account.currency,
                number,
                bank_name
            ],
            |r| r.get::<_, i64>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let [id] = ids.as_slice() else {
        return Ok(None);
    };
    if !crate::sync_merge::fetch_keeps_account_deleted(db, connection_id, *id)? {
        db.execute(
            "UPDATE accounts SET connection_id = ?1, external_ref = ?2 WHERE id = ?3",
            params![connection_id, account.external_ref, id],
        )?;
    }
    Ok(Some(*id))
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

    /// Pin the incarnation of the live login before starting a browser batch.
    pub fn dab_sync_incarnation(&self, connection_id: i64) -> CoreResult<i64> {
        if !AVAILABLE {
            return Err(unavailable());
        }
        self.dab_sync_incarnation_inner(connection_id)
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
        let profile = match Self::setting_inner(&tx, &key)? {
            Some(id) if uuid::Uuid::parse_str(&id).is_ok() => id,
            _ => {
                uuid::Uuid::parse_str(&candidate).map_err(|_| invalid())?;
                Self::set_setting_inner(&tx, &key, &candidate)?;
                candidate
            }
        };
        tx.commit()?;
        Ok(profile)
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

fn dab_document_account(
    db: &rusqlite::Connection,
    connection_id: i64,
    number: &str,
) -> CoreResult<Option<i64>> {
    if !(6..=16).contains(&number.len()) || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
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
    // The Postmanager supplies no currency. Keep the document unassigned
    // only for distinct cash currencies under the same login and number.
    if count > 1 && depots == 0 && currencies == count {
        return Ok(None);
    }
    if count != 1 {
        return Err(CoreError::InvalidInput {
            message: tr("DAB: Bitte das zugehörige Konto oder Depot zuerst synchronisieren.")
                .into(),
        });
    }
    if archived > 0 {
        return Err(invalid());
    }
    Ok(account)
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
    pub fn import_dab_pdf(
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
        let source = if let Some(document_id) = document_id {
            if dab_post_known(&tx, connection_id, &number, &document_id)? {
                return Ok(false);
            }
            dab_source(&tx, connection_id, &number, &document_id)?
        } else {
            format!(
                "{}:file:{}",
                dab_source_prefix(&tx, connection_id)?,
                hex::encode(Sha256::digest(&bytes))
            )
        };
        if crate::documents::source_known(&tx, &source)?
            || crate::documents::same_file(&tx, &bytes)?.is_some()
        {
            return Ok(false);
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
    fn dab_adopts_live_import_without_retired_or_archived_twins() {
        let dir = crate::test_support::TempDir::new("dab_adopt_twins");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = test_login(&v);
        let token = v.dab_sync_incarnation_inner(id).unwrap();
        let live = {
            let db = v.db().unwrap();
            db.execute(
                "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
                [],
            )
            .unwrap();
            for (reference, number, archived, deleted) in [
                ("retired-account:1:old", "1234567890", None, Some(1)),
                ("moneymoney-db:closed", "1234567890", Some(1), None),
                ("moneymoney-db:closed-only", "2345678901", Some(1), None),
                ("moneymoney-db:live", "1234567890", None, None),
            ] {
                db.execute("INSERT INTO accounts(group_id,external_ref,name,bank_name,account_number,kind,currency,archived_unix,deleted_ms,balance_cents)
                    VALUES ((SELECT MIN(id) FROM account_groups),?1,'Test','DAB BNP Paribas',?2,'checking','EUR',?3,?4,500)",
                    rusqlite::params![reference, number, archived, deleted]).unwrap();
            }
            db.last_insert_rowid()
        };
        for number in ["1234567890", "2345678901"] {
            let summary = v
                .clone()
                .import_dab_snapshot_inner(id, token, cash_capture(number, "10,00"))
                .unwrap();
            assert_eq!(summary.accounts_updated, 1);
        }
        let db = v.db().unwrap();
        let (actual, balance): (i64, i64) = db.query_row("SELECT id,balance_cents FROM accounts WHERE connection_id=?1 AND external_ref='cash:1234567890'", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((actual, balance), (live, 1000));
        let kept: i64 = db.query_row("SELECT COUNT(*) FROM accounts WHERE connection_id IS NULL AND (archived_unix IS NOT NULL OR deleted_ms IS NOT NULL) AND balance_cents=500", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 3);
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
        let result = v.add_bank_connection(ConnectorKind::Dab, "Other".into(), " TEST ".into());
        assert!(
            matches!(result, Err(CoreError::InvalidInput { message }) if message == tr("Diese Bezeichnung wird für diese Bank bereits verwendet. Bitte eine andere Bezeichnung eingeben."))
        );
        let connections = v.list_bank_connections().unwrap();
        assert_eq!(connections.len(), 1);
        assert_eq!(
            (connections[0].id, connections[0].display_name.as_str()),
            (id, "DAB")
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
    fn dab_rejects_future_balance_and_out_of_period_booking() {
        let mut c = json!({"product":"cash","currency":"EUR","number":"1234567890","opening":"0,00",
            "balance":"12,34","date":"03.02.2026","rows":[["01.02.2026","12,34","","01.02.2026","","Ertrag"]]});
        assert!(snapshot(&c.to_string()).is_ok());
        c["date"] = json!("31.12.9999");
        assert!(snapshot(&c.to_string()).is_err());
        c["date"] = json!("03.02.2026");
        c["rows"][0][0] = json!("04.02.2026");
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
            v.dab_post_needed(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                number.into(),
                "42".into()
            )
            .unwrap()
        );
        assert!(
            v.clone()
                .import_dab_post(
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
            !v.dab_post_needed(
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
    fn dab_documents_merge_across_local_connection_ids_and_capture_methods() {
        let number = "000000001234";
        // Same portable login, different local IDs, and both capture methods.
        for mode in ["post", "manual", "legacy", "deleted"] {
            let dir = crate::test_support::TempDir::new("dab_document_merge");
            let make = |name: &str, connection: i64| {
                let v = Vault::open(dir.join(name).to_string_lossy().into(), vec![7; 32]).unwrap();
                let db = v.db().unwrap();
                db.execute(
                    "INSERT INTO bank_connections(id, connector, display_name, login_name, sync_key)
                     VALUES (?1, 'dab', 'DAB', 'Test', 'dab|Test|70120400')",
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
            let bytes = b"%PDF-1.4\nTest\n%%EOF".to_vec();
            let post = |v: &Arc<Vault>, id| {
                v.clone()
                    .import_dab_post(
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
            assert!(post(&a, 7));
            if mode == "manual" {
                assert!(
                    b.clone()
                        .import_dab_pdf(
                            42,
                            b.dab_sync_incarnation_inner(42).unwrap(),
                            number.into(),
                            "Test".into(),
                            "03.02.2026".into(),
                            bytes.clone()
                        )
                        .unwrap()
                );
            } else {
                assert!(post(&b, 42));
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
            if mode == "legacy" || mode == "deleted" {
                b.db()
                    .unwrap()
                    .execute(
                        "UPDATE booking_documents SET source_url = ?1",
                        [format!("dab:42:post:{number}:42")],
                    )
                    .unwrap();
                assert!(
                    !b.dab_post_needed(
                        42,
                        b.dab_sync_incarnation_inner(42).unwrap(),
                        number.into(),
                        "42".into()
                    )
                    .unwrap()
                );
            }
            if mode == "deleted" {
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
            }
            a.checkpoint().unwrap();
            b.checkpoint().unwrap();
            a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
            a.checkpoint().unwrap();
            b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
            for v in [&a, &b] {
                let count: i64 = v
                    .db()
                    .unwrap()
                    .query_row("SELECT COUNT(*) FROM booking_documents", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(count, if mode == "deleted" { 0 } else { 1 }, "{mode}");
            }
        }
    }

    #[test]
    fn dab_document_resolver_counts_archived_matches_before_routing() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE accounts (id INTEGER, connection_id INTEGER, external_ref TEXT, currency TEXT, deleted_ms INTEGER, archived_unix INTEGER);
             INSERT INTO accounts VALUES (1, 7, 'cash:000000001234', 'EUR', NULL, NULL);",
        )
        .unwrap();
        let number = "000000001234";
        assert_eq!(dab_document_account(&db, 7, number).unwrap(), Some(1));
        db.execute("UPDATE accounts SET archived_unix = 1 WHERE id = 1", [])
            .unwrap();
        assert!(dab_document_account(&db, 7, number).is_err());
        db.execute_batch(
            "INSERT INTO accounts VALUES (2, 7, 'cash:USD:000000001234', 'USD', NULL, NULL);",
        )
        .unwrap();
        assert_eq!(dab_document_account(&db, 7, number).unwrap(), None);
        db.execute_batch(
            "INSERT INTO accounts VALUES (3, 7, 'depot:000000001234', 'EUR', NULL, NULL);",
        )
        .unwrap();
        assert!(dab_document_account(&db, 7, number).is_err());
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
        assert!(
            v.dab_post_needed(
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
        let bytes = b"%PDF-1.4\nTest\n%%EOF".to_vec();
        assert!(
            v.dab_post_needed(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                number.into(),
                "42".into()
            )
            .is_err()
        );
        assert!(
            v.clone()
                .import_dab_pdf(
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
                .import_dab_post(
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
            v.dab_post_needed(id, old, number.into(), "42".into())
                .is_err()
        );
        assert!(
            v.clone()
                .import_dab_post(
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
                .import_dab_pdf(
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
            v.dab_post_needed(id, current, number.into(), "42".into())
                .unwrap()
        );
        assert!(
            v.clone()
                .import_dab_post(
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
            v.clone().import_dab_pdf(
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
            v.dab_post_needed(
                id,
                v.dab_sync_incarnation_inner(id).unwrap(),
                n.into(),
                "12345".into(),
            )
        };
        assert!(needed("000000009999").is_err());
        assert!(needed("000000001234").unwrap());
        let post = || {
            v.clone().import_dab_post(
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
                .import_dab_pdf(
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
