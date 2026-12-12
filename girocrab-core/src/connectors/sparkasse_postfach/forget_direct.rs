use super::*;
use crate::secret::SecretJson;

/// A Berliner Sparkasse login (BLZ with an e-Postfach) that remembers three mailbox rows; the
/// documents of the first two are stored. The login's state also holds a trust cookie.
///
/// (`tests.rs` holds the end-to-end proof through [`crate::documents::Vault::delete_document`],
/// which existed before the fix; these tests call [`forget_missing`] directly.)
fn vault_with_remembered_rows() -> (
    crate::test_support::TempDir,
    std::sync::Arc<crate::vault::Vault>,
    i64,
    [i64; 2],
) {
    let dir = crate::test_support::TempDir::new("girocrab-spk-merkliste");
    let path = dir.join("v.db");
    let v = crate::vault::Vault::open(path.to_string_lossy().to_string(), vec![6u8; 32]).unwrap();
    let login = v
        .add_fints_connection(
            "10050000".into(),
            "https://banking-be3.s-fints-pt-be.de/fints30".into(),
            "Berliner Sparkasse".into(),
            "login".into(),
            String::new(),
        )
        .unwrap();
    let db = v.db().unwrap();
    crate::vault::connections::store_state(
        &db,
        login,
        &SecretJson::from(serde_json::json!({
            "postfach": {
                "cookies": [["DeviceID", "trusted"]],
                "documents": [
                    "Kontoauszug 12/2026 zu Konto 1234 vom 31.12.2026|2026-12-31",
                    "Kontoeröffnungs-Unterlagen|2026-01-05",
                    "Rechnungsabschluss 12/2026 vom 31.12.2026|2026-12-31"
                ]
            }
        })),
    )
    .unwrap();
    let store = |title: &str, date: &str, bytes: &[u8]| {
        crate::documents::insert_doc(
            &db,
            None,
            None,
            title,
            "kontoauszug",
            "application/pdf",
            "k.pdf",
            bytes,
            &broker_documents::content_source_url("spk-postfach", "", bytes),
            date,
        )
        .unwrap()
        .unwrap()
    };
    let statement = store(
        "Kontoauszug 12/2026 zu Konto 1234 vom 31.12.2026",
        "2026-12-31",
        b"statement",
    );
    // a bundle row's file is titled after the file, which contains the row's title
    let bundle = store("Kontoeröffnungs-Unterlagen Giro", "2026-01-05", b"bundle");
    drop(db);
    (dir, v, login, [statement, bundle])
}

#[test]
fn a_remembered_row_without_a_document_is_forgotten() {
    let (_dir, v, login, _) = vault_with_remembered_rows();
    let db = v.db().unwrap();
    let state: SecretJson = db
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1",
            [login],
            |r| r.get(0),
        )
        .unwrap();
    // the third row never got a document (or it was deleted): only it goes
    let pruned = forget_missing(&db, login, &state).unwrap().unwrap();
    pruned.with_value(|s| {
        assert_eq!(
            s["postfach"]["documents"],
            serde_json::json!([
                "Kontoauszug 12/2026 zu Konto 1234 vom 31.12.2026|2026-12-31",
                "Kontoeröffnungs-Unterlagen|2026-01-05"
            ])
        );
        assert_eq!(
            s["postfach"]["cookies"],
            serde_json::json!([["DeviceID", "trusted"]])
        );
    });
    // nothing left to forget
    assert!(forget_missing(&db, login, &pruned).unwrap().is_none());
}

#[test]
fn row_ids_split_into_title_and_date() {
    assert_eq!(
        row_title_date("Kontoauszug | neu|2026-12-31#2"),
        Some(("Kontoauszug | neu", "2026-12-31"))
    );
    assert_eq!(row_title_date("Mitteilung|"), Some(("Mitteilung", "")));
    assert_eq!(row_title_date("ohne Datum"), None);
}
