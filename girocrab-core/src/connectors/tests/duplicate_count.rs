//! The fetch log counts documents whose content was already stored (#4111).

use crate::connectors::*;
use crate::documents::RemoteDocument;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

const PDF: &[u8] = b"%PDF-1.4 Kontoauszug 11/2026";

fn fetch(sources: &[&str]) -> FetchResult {
    FetchResult {
        accounts: vec![RemoteAccount {
            external_ref: "giro".into(),
            name: "Giro".into(),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Checking,
            balance_cents: 0,
            balance_date: "2026-12-01".into(),
        }],
        documents: sources
            .iter()
            .map(|source| RemoteDocument {
                account_ref: "giro".into(),
                booking_external_id: None,
                title: "Kontoauszug".into(),
                doc_type: "kontoauszug".into(),
                mime_type: "application/pdf".into(),
                file_name: "auszug.pdf".into(),
                bytes: PDF.to_vec(),
                source_url: (*source).into(),
                date: "2026-11-30".into(),
                delivered: String::new(),
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn content_stored_under_another_name_counts_as_a_duplicate() {
    let dir = crate::test_support::TempDir::new("girocrab-duplicate-count");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![6u8; 32],
    )
    .unwrap();
    let conn = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name) VALUES ('fints:12345678', 'Testbank', 'x')",
            [],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let first = store_fetch(
        &v,
        ConnectorKind::FinTsGeneric,
        conn,
        fetch(&["fints:hkkaa:g:1"]),
    )
    .unwrap();
    assert_eq!(
        (first.documents_imported, first.documents_duplicate),
        (1, 0)
    );
    // the same statement again from the mailbox under its own name: known, no duplicate;
    // under another name of the bank: a duplicate, not stored
    let again = store_fetch(
        &v,
        ConnectorKind::FinTsGeneric,
        conn,
        fetch(&["fints:hkkaa:g:1", "fints:hkekp:g:2"]),
    )
    .unwrap();
    assert_eq!(
        (again.documents_imported, again.documents_duplicate),
        (0, 1)
    );
}
