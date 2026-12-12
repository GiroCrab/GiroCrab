use super::*;
use crate::secret::SecretJson;

/// (`tests.rs` holds the end-to-end proof through [`crate::documents::Vault::delete_document`],
/// which existed before the fix; this test calls [`forget_missing`] directly.)
fn vault_with_two_statements() -> (
    crate::test_support::TempDir,
    std::sync::Arc<crate::vault::Vault>,
    i64,
    [i64; 2],
) {
    let dir = crate::test_support::TempDir::new("girocrab-vw-statements");
    let path = dir.join("v.db");
    let v = crate::vault::Vault::open(path.to_string_lossy().to_string(), vec![6u8; 32]).unwrap();
    let login = v
        .add_bank_connection(
            crate::models::ConnectorKind::VolkswagenBank,
            String::new(),
            "login".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    crate::vault::connections::store_state(
        &db,
        login,
        &SecretJson::from(serde_json::json!({"documents": ["123:A", "123:B"], "other": 1})),
    )
    .unwrap();
    let ids = ["A", "B"].map(|id| {
        crate::documents::insert_doc(
            &db,
            None,
            None,
            "Kontoauszug",
            "kontoauszug",
            "application/pdf",
            "k.pdf",
            id.as_bytes(),
            &format!("volkswagenbank:archive:{id}"),
            "2026-10-31",
        )
        .unwrap()
        .unwrap()
    });
    drop(db);
    (dir, v, login, ids)
}

#[test]
fn a_remembered_statement_without_a_document_is_forgotten() {
    let (_dir, v, login, [a, _]) = vault_with_two_statements();
    let db = v.db().unwrap();
    let state: SecretJson = db
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1",
            [login],
            |r| r.get(0),
        )
        .unwrap();
    // everything is stored: nothing to forget
    assert!(forget_missing(&db, &state).unwrap().is_none());
    // the document of A disappears without a trace in the list
    db.execute("DELETE FROM booking_documents WHERE id = ?1", [a])
        .unwrap();
    let pruned = forget_missing(&db, &state).unwrap().unwrap();
    pruned.with_value(|s| {
        assert_eq!(s["documents"], serde_json::json!(["123:B"]));
        assert_eq!(s["other"], 1);
    });
}
