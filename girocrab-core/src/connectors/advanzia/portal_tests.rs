//! Gebührenfrei logins as the first builds with that portal stored them (#4147): under the
//! plain Advanzia key. Uses only interfaces those builds had.
use super::tests::{body, setup};
use super::*;

const CARD: &str = "00000000-0000-4000-8000-000000000001";
const OTHER_CARD: &str = "00000000-0000-4000-8000-000000000002";

fn store_early_portal(v: &Vault, id: i64) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET state_json = json_set(state_json, '$.portal', 'gebuhrenfrei')
              WHERE id = ?1",
            [id],
        )
        .unwrap();
}
fn fetch(v: &Arc<Vault>, id: i64, card: &str) {
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    let bodies = vec![body("APPROVED", card, "-5", "TEST")];
    v.clone()
        .import_advanzia_capture(id, card.into(), profile, bodies, "-5".into(), None)
        .unwrap();
}

#[test]
fn the_same_user_name_at_another_portal_is_a_login_of_its_own() {
    let (v, early, dir) = setup();
    store_early_portal(&v, early);
    fetch(&v, early, OTHER_CARD);
    drop(v);
    let path = dir.join("fake.girocrab").to_string_lossy().into();
    let v = Vault::open(path, vec![7; 32]).unwrap();
    let card = v
        .add_bank_connection(
            ConnectorKind::Advanzia,
            String::new(),
            "fictional-login".into(),
        )
        .unwrap();
    assert_ne!(card, early);
    assert_eq!(v.advanzia_profile(card).unwrap().portal, "card");
    assert_eq!(v.advanzia_profile(early).unwrap().portal, "gebuhrenfrei");
}

#[test]
fn merged_devices_do_not_put_both_cards_on_one_login() {
    let (a, card, _a_dir) = setup();
    fetch(&a, card, CARD);
    let (b, early, b_dir) = setup();
    store_early_portal(&b, early);
    fetch(&b, early, OTHER_CARD);
    let path = b_dir.join("fake.girocrab").to_string_lossy().into();
    a.merge_other_vault(path, vec![7; 32]).unwrap();
    let mut logins: Vec<_> = a
        .list_accounts()
        .unwrap()
        .into_iter()
        .filter_map(|account| account.connection_id)
        .collect();
    logins.sort_unstable();
    logins.dedup();
    assert_eq!(logins.len(), 2);
}

/// Accounts the user has not decided about yet are stored under the login's sync key.
#[test]
fn an_early_login_keeps_its_open_account_choices() {
    use crate::connectors::account_selection::key;
    let (v, early, dir) = setup();
    store_early_portal(&v, early);
    {
        let db = v.db().unwrap();
        let choice = r#"[{"account_ref":"a","name":"Testkarte","number":"","owner":"","enabled":false,"pending":true,"existing_connection":""}]"#;
        db.execute(
            "INSERT INTO settings(key,value) VALUES (?1,?2)",
            params![key(&db, early).unwrap(), choice],
        )
        .unwrap();
    }
    drop(v);
    let path = dir.join("fake.girocrab").to_string_lossy().into();
    let v = Vault::open(path, vec![7; 32]).unwrap();
    let choices = v.connection_account_choices(early).unwrap();
    assert_eq!(choices.len(), 1);
    assert!(choices[0].pending);
}

/// A banking block counts for the key a login is stored under, not only for "advanzia".
#[test]
fn a_block_of_the_logins_own_key_stops_every_import() {
    let _serial = crate::banking_gate::tests::SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (v, id, _dir) = setup();
    // the block is global: a key no other test uses
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET connector = 'zz-test:portal' WHERE id = ?1",
            [id],
        )
        .unwrap();
    crate::banking_gate::set_banking_block(false, vec!["zz-test:portal".into()], "zu".into());
    let (card, profile) = (|| CARD.to_string(), || "p".to_string());
    let statement = statements::AdvanziaStatement {
        key: "0".repeat(64),
        date: "2026-11-30".into(),
        id: String::new(),
    };
    let results = [
        v.clone()
            .import_advanzia_capture(id, card(), profile(), vec![], "-5".into(), None)
            .err(),
        v.clone()
            .import_advanzia_tagesgeld_capture(
                id,
                card(),
                profile(),
                "{}".into(),
                "{}".into(),
                None,
            )
            .err(),
        v.advanzia_statements_enabled(id, card(), profile(), None)
            .err(),
        v.pending_advanzia_statements(id, card(), profile(), None, "[]".into(), 0)
            .err(),
        v.import_advanzia_statement(id, card(), profile(), None, statement, String::new())
            .err(),
    ];
    crate::banking_gate::set_banking_block(false, vec![], String::new());
    for (n, error) in results.iter().enumerate() {
        assert!(
            matches!(error, Some(CoreError::BankingBlocked { .. })),
            "{n}: {error:?}"
        );
    }
}
