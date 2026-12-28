//! norisbank: documents of the online-banking Postfach next to a FinTS login (#2379).
//!
//! The bank offers no statements over FinTS (`HKEKA`/`HKEKP` missing, #2280); they lie only
//! in the Postfach of `meine.norisbank.de`. That Postfach (`postfach.norisbank.de`,
//! `POST /api/gateway/wemo/file/v1/getFiles|getContent`) encrypts its list and PDFs on top of
//! HTTPS and decrypts them in the page, so the core never calls it. The app opens the online
//! banking in its browser window; the user signs in (BestSign) and downloads statements as
//! usual, and every download is handed to [`Vault::import_postbox_download`].
//!
//! The bank names a statement `Kontoauszug_<account>EUR_<YYYY-MM-DD>_KK_<…>.pdf`. The account
//! part (IBAN or account number) picks the account of the login; without one there, the IBAN
//! in the PDF text does; failing both, the login's only Girokonto. Otherwise the document is
//! stored without an account rather than on an arbitrary one. Downloading the same file again
//! stores nothing: the key is a hash of the bank's file name and the login.

use std::sync::Arc;

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::fints_directory;
use crate::{
    error::{CoreError, CoreResult},
    i18n::{tr, trf},
    models::ConnectorKind,
    vault::Vault,
};

/// Online banking whose Postfach holds the documents of a norisbank FinTS login.
const NORISBANK_WEB: &str = "https://meine.norisbank.de/";
const NORISBANK_FINTS_HOST: &str = "fints.norisbank.de";

/// Parts of the bank's file name: document kind ("Kontoauszug"), account, statement date.
#[derive(Debug, PartialEq)]
struct FileName {
    kind: String,
    account: Option<String>,
    date: Option<String>,
}

fn parse_file_name(name: &str) -> FileName {
    let stem = name
        .strip_suffix(".pdf")
        .or_else(|| name.strip_suffix(".PDF"))
        .unwrap_or(name);
    let mut parts = stem.split('_');
    let kind = parts.next().unwrap_or_default().trim().to_string();
    let rest: Vec<&str> = parts.collect();
    let date = rest
        .iter()
        .find_map(|p| crate::dates::parse_iso(p).map(crate::dates::iso));
    // `<account>EUR`: letters and digits, the currency at its end
    let account = rest.first().and_then(|p| {
        let a = p.strip_suffix("EUR").unwrap_or(p).to_ascii_uppercase();
        (a.len() >= 6
            && a.chars().all(|c| c.is_ascii_alphanumeric())
            && a.chars().any(|c| c.is_ascii_digit()))
        .then_some(a)
    });
    FileName {
        kind,
        account,
        date,
    }
}

struct LoginAccount {
    id: i64,
    iban: String,
    number: String,
    checking: bool,
}

fn login_accounts(db: &Connection, connection_id: i64) -> CoreResult<Vec<LoginAccount>> {
    let mut q = db.prepare(
        "SELECT id, iban, account_number, kind FROM accounts
         WHERE connection_id = ?1 AND deleted_ms IS NULL ORDER BY id",
    )?;
    let rows = q.query_map([connection_id], |r| {
        Ok(LoginAccount {
            id: r.get(0)?,
            iban: compact(&r.get::<_, String>(1)?),
            number: r
                .get::<_, String>(2)?
                .trim()
                .trim_start_matches('0')
                .to_string(),
            checking: r.get::<_, String>(3)? == "checking",
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn compact(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase()
}

/// What a rule decides: None when it matches no account (the next rule decides), else the one
/// account it matches, or Some(None) when it matches several (the document stays unassigned).
fn decide(
    accounts: &[LoginAccount],
    matches: impl Fn(&LoginAccount) -> bool,
) -> Option<Option<i64>> {
    let mut hits = accounts.iter().filter(|a| matches(a));
    match (hits.next(), hits.next()) {
        (None, _) => None,
        (Some(a), None) => Some(Some(a.id)),
        _ => Some(None),
    }
}

/// Account of a downloaded document, see the module doc.
fn document_account(accounts: &[LoginAccount], file: &FileName, pdf_text: &str) -> Option<i64> {
    let by_name = file.account.as_ref().and_then(|account| {
        let number = account.trim_start_matches('0');
        decide(accounts, |a| {
            (!a.iban.is_empty() && a.iban == *account)
                || (!a.number.is_empty() && a.number == number)
                // a German IBAN ends with the account number (10 digits, zero-padded)
                || (number.len() >= 6
                    && a.iban.get(12..).is_some_and(|tail| tail.trim_start_matches('0') == number))
        })
    });
    let text = compact(pdf_text);
    by_name
        .or_else(|| decide(accounts, |a| a.iban.len() >= 15 && text.contains(&a.iban)))
        .or_else(|| decide(accounts, |a| a.checking))
        .flatten()
}

/// `30.11.2026` of an ISO date.
fn german(iso: &str) -> String {
    format!("{}.{}.{}", &iso[8..10], &iso[5..7], &iso[0..4])
}

fn source_url(connection_id: i64, file_name: &str) -> String {
    let digest = hex::encode(Sha256::digest(file_name.as_bytes()));
    format!("norisbank-postbox:{connection_id}:{digest}")
}

fn invalid() -> CoreError {
    CoreError::invalid(tr(
        "Die heruntergeladene Datei ist kein PDF-Dokument der norisbank.",
    ))
}

impl Vault {
    /// Online banking of a norisbank FinTS login, None for any other connection.
    fn norisbank_postbox_web(&self, connection_id: i64) -> CoreResult<Option<&'static str>> {
        let (connector, bank_code): (String, String) = self.db()?.query_row(
            "SELECT connector, bank_code FROM bank_connections WHERE id = ?1 AND deleted_ms IS NULL",
            [connection_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let norisbank = ConnectorKind::from_str(&connector) == Some(ConnectorKind::FinTsGeneric)
            && fints_directory::url_for_blz(&bank_code)
                .is_some_and(|u| u.contains(NORISBANK_FINTS_HOST));
        Ok(norisbank.then_some(NORISBANK_WEB))
    }
}

#[uniffi::export]
impl Vault {
    /// Online-banking address whose Postfach holds this login's documents (the app opens it
    /// in its browser window and hands downloads to [`Vault::import_postbox_download`]);
    /// None when the bank has no such Postfach.
    pub fn postbox_web_url(self: Arc<Self>, connection_id: i64) -> CoreResult<Option<String>> {
        Ok(self.norisbank_postbox_web(connection_id)?.map(String::from))
    }

    /// Stores one PDF the user downloaded from the login's Postfach. Returns false if the
    /// same file (bank's file name) was stored before.
    pub fn import_postbox_download(
        self: Arc<Self>,
        connection_id: i64,
        file_name: String,
        bytes: Vec<u8>,
    ) -> CoreResult<bool> {
        if self.norisbank_postbox_web(connection_id)?.is_none() {
            return Err(CoreError::invalid(tr(
                "Dieser Bankzugang hat kein Postfach, aus dem GiroCrab Dokumente übernehmen kann.",
            )));
        }
        if bytes.len() > super::MAX_DOC_BYTES || !bytes.starts_with(b"%PDF-") {
            return Err(invalid());
        }
        let file = parse_file_name(&file_name);
        let db = self.db()?;
        let account_id = document_account(
            &login_accounts(&db, connection_id)?,
            &file,
            &crate::documents::extract_pdf_text(&bytes),
        );
        let kind = Some(file.kind.as_str()).filter(|k| !k.is_empty() && k.len() <= 40);
        let title = match (kind, &file.date) {
            (Some("Kontoauszug") | None, Some(d)) => trf("Kontoauszug {0}", &[&german(d)]),
            (Some(k), Some(d)) => format!("{k} {}", german(d)),
            (Some(k), None) => k.to_string(),
            (None, None) => tr("norisbank Dokument").into(),
        };
        let doc_type = if kind == Some("Kontoauszug") {
            "kontoauszug"
        } else {
            "postbox"
        };
        let stored = crate::documents::insert_doc(
            &db,
            None,
            account_id,
            &title,
            doc_type,
            "application/pdf",
            &file_name,
            &bytes,
            &source_url(connection_id, &file_name),
            // no date in the name: left empty rather than the day of the download
            file.date.as_deref().unwrap_or_default(),
        )?
        .is_some();
        drop(db);
        let _ = self.checkpoint();
        Ok(stored)
    }
}

#[cfg(test)]
mod tests;
