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
        || (depot && input.rows.is_empty())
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
            let profit = cents(&row[11]).ok();
            let per_unit = |v: i64| {
                (Decimal::from(v) * Decimal::from(if nominal { 100 } else { 1 }))
                    .checked_div(qty)
                    .and_then(|n| n.round().to_i64())
                    .ok_or_else(invalid)
            };
            let native = |i: usize| {
                decimal(&row[i])
                    .ok()?
                    .checked_mul(Decimal::from(100))?
                    .round()
                    .to_i64()
            };
            let fx = row[9] != "EUR";
            if row[9].len() != 3 || !row[9].bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(invalid());
            }
            let purchase = if row[7] == "EUR" { native(5) } else { None };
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
                        native(8).ok_or_else(invalid)?
                    } else {
                        per_unit(value)?
                    },
                    purchase_price_cents: purchase,
                    profit_loss_purchase_cents: profit,
                    currency: if fx { row[9].clone() } else { String::new() },
                    native_price_cents: if fx { native(8) } else { None },
                    native_purchase_price_cents: if fx && row[7] == row[9] {
                        native(5)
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
            result.transactions.push(RemoteTransaction {
                account_ref: key.clone(),
                booking_date: iso(&row[0])?,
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

#[uniffi::export]
impl Vault {
    /// Called only after the browser confirms all requested account captures.
    pub fn complete_dab_account_sync(&self, connection_id: i64) -> CoreResult<()> {
        crate::banking_gate::check_connector("dab")?;
        let db = self.db()?;
        if db.execute(
            "UPDATE bank_connections SET last_sync_unix = strftime('%s','now')
             WHERE id = ?1 AND connector = 'dab' AND deleted_ms IS NULL",
            [connection_id],
        )? != 1
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn import_dab_snapshot(
        self: Arc<Self>,
        connection_id: i64,
        snapshot_json: String,
    ) -> CoreResult<SyncSummary> {
        let result = (|| {
            if self.portal_connection(connection_id)?.0 != ConnectorKind::Dab {
                return Err(invalid());
            }
            crate::banking_gate::check_connector("dab")?;
            super::store_fetch(
                &self,
                ConnectorKind::Dab,
                connection_id,
                snapshot(&snapshot_json)?,
            )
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
        let _ = self.log_sync(
            Some(connection_id),
            SyncLogSource::Manual,
            outcome,
            message,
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
        number: String,
        document_id: String,
    ) -> CoreResult<bool> {
        if self.portal_connection(connection_id)?.0 != ConnectorKind::Dab {
            return Err(invalid());
        }
        crate::banking_gate::check_connector("dab")?;
        let db = self.db()?;
        if !super::documents_fetch_on(&db, connection_id)? {
            return Err(invalid());
        }
        dab_document_account(&db, connection_id, &number)?;
        Ok(!dab_post_known(&db, connection_id, &number, &document_id)?)
    }

    pub fn import_dab_post(
        self: Arc<Self>,
        connection_id: i64,
        number: String,
        title: String,
        received: String,
        bytes: Vec<u8>,
        document_id: String,
    ) -> CoreResult<bool> {
        let result = self.save_dab_pdf(
            connection_id,
            number,
            title,
            received,
            bytes,
            Some(document_id),
        );
        self.log_dab_pdf(connection_id, result)
    }

    /// Require a known product number within this connection.
    pub fn import_dab_pdf(
        self: Arc<Self>,
        connection_id: i64,
        number: String,
        title: String,
        received: String,
        bytes: Vec<u8>,
    ) -> CoreResult<bool> {
        let result = self.save_dab_pdf(connection_id, number, title, received, bytes, None);
        self.log_dab_pdf(connection_id, result)
    }
}
impl Vault {
    fn log_dab_pdf(&self, connection_id: i64, result: CoreResult<bool>) -> CoreResult<bool> {
        let (outcome, message, imported) = match &result {
            Ok(true) => (SyncLogOutcome::Ok, String::new(), 1),
            Ok(false) => (SyncLogOutcome::Ok, tr("PDF bereits vorhanden.").into(), 0),
            Err(error) => (SyncLogOutcome::Error, error.to_string(), 0),
        };
        let _ = self.log_sync(
            Some(connection_id),
            SyncLogSource::Statements,
            outcome,
            message,
            imported,
        );
        let _ = self.checkpoint();
        result
    }

    fn save_dab_pdf(
        &self,
        connection_id: i64,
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
        if !super::documents_fetch_on(&db, connection_id)? {
            return Err(invalid());
        }
        let account = dab_document_account(&db, connection_id, &number)?;
        let source = if let Some(document_id) = document_id {
            if dab_post_known(&db, connection_id, &number, &document_id)? {
                return Ok(false);
            }
            dab_source(&db, connection_id, &number, &document_id)?
        } else {
            format!(
                "{}:file:{}",
                dab_source_prefix(&db, connection_id)?,
                hex::encode(Sha256::digest(&bytes))
            )
        };
        if crate::documents::source_known(&db, &source)?
            || crate::documents::same_file(&db, &bytes)?.is_some()
        {
            return Ok(false);
        }
        let inserted = crate::documents::insert_doc(
            &db,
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
        Ok(inserted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn dab_unavailable_for_new_connections() {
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
            super::super::store_fetch(&v, ConnectorKind::Dab, connection, first).unwrap();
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
            super::super::store_fetch(
                &v,
                ConnectorKind::Dab,
                connection,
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
            v.complete_dab_account_sync(connection).unwrap();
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

    #[cfg(target_os = "macos")]
    #[test]
    fn dab_empty_period_reconciles_and_keeps_history() {
        let dir = crate::test_support::TempDir::new("dab_empty");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = v
            .add_bank_connection(ConnectorKind::Dab, "DAB".into(), "Test".into())
            .unwrap();
        let mut c = json!({"product":"cash","currency":"CHF","number":"000000001234","opening":"0,00","balance":"12,34","date":"03.02.2026","rows":[["01.02.2026","12,34","","01.02.2026","","Ertrag"]]});
        v.clone().import_dab_snapshot(id, c.to_string()).unwrap();
        c["date"] = json!("04.04.2026");
        c["rows"] = json!([]);
        assert!(snapshot(&c.to_string()).is_err());
        c["opening"] = json!("12,34");
        let summary = v.clone().import_dab_snapshot(id, c.to_string()).unwrap();
        assert_eq!(summary.transactions_imported, 0);
        let state:(i64,String,i64)=v.db().unwrap().query_row("SELECT a.balance_cents,a.balance_date,COUNT(t.id) FROM accounts a LEFT JOIN transactions t ON t.account_id=a.id AND t.deleted_ms IS NULL WHERE a.connection_id=?1 GROUP BY a.id",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(state, (1234, "2026-04-04".into(), 1));
        let account = v.list_accounts().unwrap()[0].id;
        c["date"] = json!("01.04.2026");
        let stale = snapshot(&c.to_string()).unwrap();
        assert!(super::super::store_fetch(&v, ConnectorKind::Dab, id, stale).is_err());
        v.set_account_archived(account, true).unwrap();
        c["date"] = json!("05.04.2026");
        assert_eq!(
            v.clone()
                .import_dab_snapshot(id, c.to_string())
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
        assert!(v.clone().import_dab_snapshot(id, "{}".into()).is_err());
        let log = v.list_sync_log(Default::default()).unwrap();
        assert_eq!(log[0].outcome, SyncLogOutcome::Error);
        assert_eq!(log[1].outcome, SyncLogOutcome::Partial);
        assert_eq!(log[2].outcome, SyncLogOutcome::Ok);
        c["product"] = json!("depot");
        c["currency"] = json!("EUR");
        c["balance"] = json!("0,00");
        assert!(snapshot(&c.to_string()).is_err());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn dab_currency_subaccounts_keep_balances_and_bookings_separate() {
        let dir = crate::test_support::TempDir::new("dab_fx");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = v
            .add_bank_connection(ConnectorKind::Dab, "DAB".into(), "Test".into())
            .unwrap();
        let mut c = json!({"product":"cash","number":"000000001234","opening":"0,00","balance":"10,25","date":"03.02.2026","rows":[["01.02.2026","10,25","","01.02.2026","","Ertrag"]]});
        assert!(snapshot(&c.to_string()).is_err());
        for currency in ["EUR", "CHF", "USD"] {
            c["currency"] = json!(currency);
            for expected in [1, 0] {
                assert_eq!(
                    v.clone()
                        .import_dab_snapshot(id, c.to_string())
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
        assert!(v.dab_post_needed(id, number.into(), "42".into()).unwrap());
        assert!(
            v.clone()
                .import_dab_post(
                    id,
                    number.into(),
                    "Test".into(),
                    "03.02.2026".into(),
                    b"%PDF-1.4\n%%EOF".to_vec(),
                    "42".into()
                )
                .unwrap()
        );
        assert!(!v.dab_post_needed(id, number.into(), "42".into()).unwrap());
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
                assert!(!b.dab_post_needed(42, number.into(), "42".into()).unwrap());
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

    #[cfg(target_os = "macos")]
    #[test]
    fn dab_repeat_sync_preserves_cash_depot_and_pdf() {
        let dir = crate::test_support::TempDir::new("dab");
        let v = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let id = v
            .add_bank_connection(ConnectorKind::Dab, "DAB".into(), "Beispiel".into())
            .unwrap();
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
            v.clone().import_dab_snapshot(id, d.to_string()).unwrap();
            let summary = v.clone().import_dab_snapshot(id, c.to_string()).unwrap();
            assert_eq!(summary.transactions_imported, expected);
        }
        let mut old = c.clone();
        old["date"] = json!("01.01.2026");
        assert!(v.clone().import_dab_snapshot(id, old.to_string()).is_err());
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
                n.into(),
                "Test".into(),
                "01.02.2026".into(),
                b"%PDF-1.4\n%%EOF".to_vec(),
            )
        };
        assert!(pdf("000000009999").is_err());
        assert!(pdf("000000001234").unwrap());
        assert!(!pdf("000000001234").unwrap());
        let needed = |n: &str| v.dab_post_needed(id, n.into(), "12345".into());
        assert!(needed("000000009999").is_err());
        assert!(needed("000000001234").unwrap());
        let post = || {
            v.clone().import_dab_post(
                id,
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
        assert!(v.clone().import_dab_snapshot(id, bad.to_string()).is_err());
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
            v.clone().import_dab_snapshot(id, d2.to_string()).unwrap();
            assert_eq!(
                v.clone()
                    .import_dab_snapshot(id, c2.to_string())
                    .unwrap()
                    .transactions_imported,
                expected
            );
            v.clone().import_dab_snapshot(id, d.to_string()).unwrap();
            assert_eq!(
                v.clone()
                    .import_dab_snapshot(id, c.to_string())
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
            .import_dab_snapshot(id, ambiguous.to_string())
            .unwrap();
        assert!(pdf("000000001234").is_err());
    }
}
