use std::collections::HashMap;

use rsa::PrivateKey;
use rsa::pkcs8::{EncodePrivateKey, LineEnding};

use super::*;
use crate::connectors::enable_banking::EnableBankingConnector;

fn vault(name: &str) -> (crate::test_support::TempDir, std::sync::Arc<Vault>) {
    let dir = crate::test_support::TempDir::new(name);
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    (dir, v)
}

fn pem() -> String {
    let key = PrivateKey::new(&mut getrandom::SysRng, 1024).unwrap();
    key.to_pkcs8_pem(LineEnding::LF).unwrap().to_string()
}

fn login(v: &Vault, connector: &str, name: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name) VALUES (?1, ?2, ?2)",
        params![connector, name],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn set_default(v: &Vault, id: &str, pem: &str) {
    v.set_setting(APP_ID_KEY.into(), id.into()).unwrap();
    v.set_setting(PEM_KEY.into(), pem.into()).unwrap();
}

/// `kid` of the JWT the login's sync would sign: the context settings as
/// `begin_sync` builds them (global keys + the login's own overlay).
fn kid_for(v: &Vault, connection_id: i64) -> String {
    let db = v.db().unwrap();
    let mut settings = HashMap::new();
    for k in [APP_ID_KEY, PEM_KEY] {
        if let Some(val) = Vault::setting_inner(&db, k).unwrap() {
            settings.insert(k.to_string(), SecretString::new(val));
        }
    }
    overlay(&db, connection_id, &mut settings).unwrap();
    let jwt = EnableBankingConnector::make_jwt_for(
        settings[APP_ID_KEY].expose(),
        settings[PEM_KEY].expose(),
    )
    .unwrap();
    jsonwebtoken::decode_header(&jwt).unwrap().kid.unwrap()
}

fn set_session(v: &Vault, connection_id: i64) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET state_json = '{\"session_id\":\"s-1\",\"valid_until\":\"2027-01-01\"}' WHERE id = ?1",
            [connection_id],
        )
        .unwrap();
}

fn has_session(v: &Vault, connection_id: i64) -> bool {
    let state: String = v
        .db()
        .unwrap()
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1",
            [connection_id],
            |r| r.get(0),
        )
        .unwrap();
    state.contains("session_id")
}

/// The scenario of #824: bank 1 runs with application A, bank 2 is set up
/// with application B. Bank 1 must keep signing with A.
#[test]
fn second_application_does_not_move_existing_logins() {
    let (_d, v) = vault("girocrab-eb-apps-824");
    let (pem_a, pem_b) = (pem(), pem());
    set_default(&v, "app-a", &pem_a);
    let bank1 = login(&v, "enablebanking:DE:C24", "Bank 1");
    assert_eq!(kid_for(&v, bank1), "app-a");

    let bank2 = login(&v, "enablebanking:DE:N26", "Bank 2");
    assert!(
        v.set_connection_enable_banking_app(bank2, "app-b".into(), pem_b.clone())
            .unwrap()
    );
    assert_eq!(kid_for(&v, bank1), "app-a");
    assert_eq!(kid_for(&v, bank2), "app-b");

    // even when B is written over the default (settings form, keychain)
    set_default(&v, "app-b", &pem_b);
    assert_eq!(kid_for(&v, bank1), "app-a");
    assert_eq!(kid_for(&v, bank2), "app-b");
    let app1 = v.connection_enable_banking_app(bank1).unwrap().unwrap();
    assert!(app1.own, "bank 1 was pinned to the old default");
    assert_eq!(app1.application_id, "app-a");
    assert_eq!(
        v.connection_enable_banking_key(bank1).unwrap().as_deref(),
        Some(pem_a.trim())
    );
}

#[test]
fn default_change_pins_only_enable_banking_logins() {
    let (_d, v) = vault("girocrab-eb-apps-pin");
    let pem_a = pem();
    let fints = login(&v, "fints:52090000", "VB");
    let amex_portal = login(&v, "enablebanking:amex", "Amex");
    let generic = login(&v, "enablebanking:DE:C24", "C24");

    // no complete default yet: nothing to pin
    v.set_setting(APP_ID_KEY.into(), "app-a".into()).unwrap();
    v.set_setting(PEM_KEY.into(), pem_a.clone()).unwrap();
    assert!(v.list_connection_enable_banking_apps().unwrap().is_empty());

    // same value again: no change, nothing pinned
    v.set_setting(APP_ID_KEY.into(), "app-a".into()).unwrap();
    assert!(v.list_connection_enable_banking_apps().unwrap().is_empty());

    v.set_setting(APP_ID_KEY.into(), "app-b".into()).unwrap();
    let own: Vec<i64> = v
        .list_connection_enable_banking_apps()
        .unwrap()
        .into_iter()
        .map(|a| a.connection_id)
        .collect();
    assert_eq!(own, vec![generic]);
    for id in [fints, amex_portal] {
        assert!(!v.connection_enable_banking_app(id).unwrap().unwrap().own);
    }
}

#[test]
fn card_switched_to_psd2_is_pinned() {
    let (_d, v) = vault("girocrab-eb-apps-card");
    set_default(&v, "app-a", &pem());
    let visa = login(&v, "enablebanking:amazonvisa", "Visa");
    v.set_setting("enablebanking.use.amazonvisa".into(), "1".into())
        .unwrap();
    v.set_setting(APP_ID_KEY.into(), String::new()).unwrap();
    assert_eq!(kid_for_own(&v, visa).as_deref(), Some("app-a"));
}

fn kid_for_own(v: &Vault, connection_id: i64) -> Option<String> {
    let db = v.db().unwrap();
    own_pair(&db, connection_id).unwrap().map(|(id, _)| id)
}

#[test]
fn changing_a_logins_application_drops_only_its_session() {
    let (_d, v) = vault("girocrab-eb-apps-session");
    let pem_a = pem();
    set_default(&v, "app-a", &pem_a);
    let bank1 = login(&v, "enablebanking:DE:C24", "Bank 1");
    let bank2 = login(&v, "enablebanking:DE:N26", "Bank 2");
    set_session(&v, bank1);
    set_session(&v, bank2);

    // the same application as before: nothing changes
    assert!(
        !v.set_connection_enable_banking_app(bank1, " app-a ".into(), pem_a.clone())
            .unwrap()
    );
    assert!(has_session(&v, bank1));

    assert!(
        v.set_connection_enable_banking_app(bank1, "app-b".into(), pem())
            .unwrap()
    );
    assert!(!has_session(&v, bank1));
    assert!(has_session(&v, bank2));

    // back to the default
    assert!(
        v.set_connection_enable_banking_app(bank1, String::new(), String::new())
            .unwrap()
    );
    let app = v.connection_enable_banking_app(bank1).unwrap().unwrap();
    assert!(!app.own);
    assert_eq!(app.application_id, "app-a");
}

#[test]
fn invalid_input_is_rejected_and_stores_nothing() {
    let (_d, v) = vault("girocrab-eb-apps-invalid");
    let bank = login(&v, "enablebanking:DE:C24", "Bank");
    assert!(matches!(
        v.set_connection_enable_banking_app(bank, "app-a".into(), String::new()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(matches!(
        v.set_connection_enable_banking_app(bank, "app-a".into(), "not a key".into()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(matches!(
        v.set_connection_enable_banking_app(9999, "app-a".into(), pem()),
        Err(CoreError::NotFound { .. })
    ));
    assert!(v.connection_enable_banking_app(bank).unwrap().is_none());
}

#[test]
fn bank_list_falls_back_to_a_logins_application() {
    let (_d, v) = vault("girocrab-eb-apps-any");
    let db_none = { any_app(&v.db().unwrap()).unwrap() };
    assert!(db_none.is_none());
    let bank = login(&v, "enablebanking:DE:C24", "Bank");
    v.set_connection_enable_banking_app(bank, "app-own".into(), pem())
        .unwrap();
    assert_eq!(any_app(&v.db().unwrap()).unwrap().unwrap().0, "app-own");
    set_default(&v, "app-default", &pem());
    assert_eq!(any_app(&v.db().unwrap()).unwrap().unwrap().0, "app-default");
}

#[test]
fn deleting_and_merging_logins_moves_or_removes_their_application() {
    let (_d, v) = vault("girocrab-eb-apps-delete");
    let bank = login(&v, "enablebanking:DE:C24", "Bank");
    v.set_connection_enable_banking_app(bank, "app-a".into(), pem())
        .unwrap();
    v.delete_bank_connection(bank).unwrap();
    assert!(own_pair(&v.db().unwrap(), bank).unwrap().is_none());

    // duplicate logins: the kept one takes over the application
    let keep = login(&v, "enablebanking:DE:N26", "same");
    let dup = login(&v, "enablebanking:DE:N26", "same");
    v.set_connection_enable_banking_app(dup, "app-dup".into(), pem())
        .unwrap();
    assert_eq!(v.deduplicate_bank_connections().unwrap(), 1);
    let db = v.db().unwrap();
    assert_eq!(own_pair(&db, keep).unwrap().unwrap().0, "app-dup");
    assert!(own_pair(&db, dup).unwrap().is_none());
}

#[test]
fn own_private_key_is_stored_as_secret() {
    let (_d, v) = vault("girocrab-eb-apps-secret");
    let bank = login(&v, "enablebanking:DE:C24", "Bank");
    v.set_connection_enable_banking_app(bank, "app-a".into(), pem())
        .unwrap();
    let [id_key, pem_key] = own_keys(bank);
    let db = v.db().unwrap();
    let secret = |k: &str| -> i64 {
        db.query_row("SELECT is_secret FROM settings WHERE key = ?1", [k], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(secret(&pem_key), 1);
    assert_eq!(secret(&id_key), 0);
}

// --- cross-device assignment (#962) ---

/// Same login in two vaults with different local ids: same `sync_key`, so
/// the other device finds it.
#[test]
fn sync_key_is_the_same_across_vaults_with_other_ids() {
    let (_d1, mac) = vault("eb-sync-mac");
    let (_d2, phone) = vault("eb-sync-phone");
    let pad = login(&phone, "enablebanking", "Andere Bank");
    let on_mac = login(&mac, "enablebanking", "Bank 2");
    let on_phone = login(&phone, "enablebanking", "Bank 2");
    assert_ne!(on_mac, on_phone);
    let key = |v: &Vault, id: i64| {
        v.list_enable_banking_logins()
            .unwrap()
            .into_iter()
            .find(|l| l.connection_id == id)
            .unwrap()
            .sync_key
    };
    assert_eq!(key(&mac, on_mac), key(&phone, on_phone));
    assert_ne!(key(&phone, pad), key(&phone, on_phone));
    // no login name in the key
    assert!(!key(&mac, on_mac).contains("Bank"));
}

#[test]
fn list_has_only_enable_banking_logins_with_their_own_application() {
    let (_d, v) = vault("eb-sync-list");
    let key = pem();
    set_default(&v, "app-a", &key);
    let plain = login(&v, "enablebanking", "Bank 1");
    let own = login(&v, "enablebanking", "Bank 2");
    login(&v, "fints:12030000", "Giro");
    v.set_connection_enable_banking_app(own, "app-b".into(), pem())
        .unwrap();
    let list = v.list_enable_banking_logins().unwrap();
    assert_eq!(list.len(), 2);
    let get = |id| list.iter().find(|l| l.connection_id == id).unwrap();
    assert_eq!(get(plain).application_id, "");
    assert_eq!(get(own).application_id, "app-b");
    assert_eq!(get(own).synced_application_id, None);
}

#[test]
fn synced_marker_round_trips_default_and_is_forgotten() {
    let (_d, v) = vault("eb-sync-marker");
    let id = login(&v, "enablebanking", "Bank 1");
    let synced = |v: &Vault| {
        v.list_enable_banking_logins().unwrap()[0]
            .synced_application_id
            .clone()
    };
    v.mark_enable_banking_login_synced(id, "app-b".into())
        .unwrap();
    assert_eq!(synced(&v).as_deref(), Some("app-b"));
    v.mark_enable_banking_login_synced(id, "  ".into()).unwrap();
    assert_eq!(synced(&v).as_deref(), Some(""));
    forget(&v.db().unwrap(), id).unwrap();
    assert_eq!(synced(&v), None);
}

fn shared_login(v: &Vault) -> i64 {
    v.add_bank_connection(ConnectorKind::EnableBanking, "Bank".into(), "Test".into())
        .unwrap()
}

#[test]
fn independent_creations_have_no_deletion_boundary_until_a_real_readd() {
    let (_da, a) = vault("eb-independent-a");
    let (_db, b) = vault("eb-independent-b");
    let id = shared_login(&a);
    shared_login(&b);
    a.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET created_ms = 1 WHERE id = ?1",
            [id],
        )
        .unwrap();
    let login = |v: &Vault| v.list_enable_banking_logins().unwrap().remove(0);
    assert_eq!(login(&a).sync_key, login(&b).sync_key);
    assert!(login(&a).created_ms < login(&b).created_ms);
    assert_eq!(login(&a).previous_deleted_ms, None);
    assert_eq!(login(&b).previous_deleted_ms, None);
    a.set_enable_banking_login_cleanup(true);
    a.delete_bank_connection(id).unwrap();
    let pending = a.enable_banking_login_removals().unwrap();
    let deleted = pending[0].deleted_ms;
    a.acknowledge_enable_banking_login_removals(pending)
        .unwrap();
    shared_login(&a);
    assert_eq!(login(&a).previous_deleted_ms, Some(deleted));
    assert!(login(&a).created_ms > deleted);
    assert_eq!(login(&b).previous_deleted_ms, None);
}

#[test]
fn deleting_the_last_account_queues_each_devices_own_assignment() {
    let (_da, a) = vault("eb-remove-a");
    let (_db, b) = vault("eb-remove-b");
    let id = shared_login(&a);
    let account = |name| {
        crate::test_support::insert_account(
            &a,
            name,
            crate::models::AccountKind::Checking,
            "EUR",
            0,
            "",
            Some(id),
        )
    };
    let (first, last) = (account("First"), account("Last"));
    login(&b, "fints:12030000", "Other");
    b.merge_peer_snapshot(a.file_path()).unwrap();
    let peer = b.list_enable_banking_logins().unwrap().remove(0);
    assert_ne!(peer.connection_id, id);
    a.set_enable_banking_login_cleanup(true);
    b.set_enable_banking_login_cleanup(true);
    a.set_account_archived(first, true).unwrap();
    a.delete_account(first).unwrap();
    assert!(a.enable_banking_login_removals().unwrap().is_empty());
    a.set_account_archived(last, true).unwrap();
    a.delete_account(last).unwrap();
    let local = a.enable_banking_login_removals().unwrap();
    assert_eq!(local.len(), 1);
    assert_eq!(local[0].sync_key, peer.sync_key);
    assert_eq!(local[0].application_ids, [""]);

    // B still uses the login and has changed its application since the last upload.
    b.mark_enable_banking_login_synced(peer.connection_id, "shared".into())
        .unwrap();
    b.set_connection_enable_banking_app(peer.connection_id, "new".into(), pem())
        .unwrap();
    b.merge_peer_snapshot(a.file_path()).unwrap();
    let remote = b.enable_banking_login_removals().unwrap();
    assert_eq!(remote.len(), 1);
    assert_eq!(remote[0].sync_key, peer.sync_key);
    assert_eq!(remote[0].deleted_ms, local[0].deleted_ms);
    assert_eq!(remote[0].application_ids, ["new", "shared"]);
    assert!(b.list_enable_banking_logins().unwrap().is_empty());
    b.acknowledge_enable_banking_login_removals(remote).unwrap();
    b.merge_peer_snapshot(a.file_path()).unwrap();
    assert!(b.enable_banking_login_removals().unwrap().is_empty());

    // A re-add here cancels the outstanding deletion on the other device, too.
    shared_login(&b);
    a.merge_peer_snapshot(b.file_path()).unwrap();
    assert!(a.enable_banking_login_removals().unwrap().is_empty());
    for vault in [&a, &b] {
        let revived = vault.list_enable_banking_logins().unwrap().remove(0);
        assert!(revived.created_ms > local[0].deleted_ms);
        assert_eq!(revived.previous_deleted_ms, Some(local[0].deleted_ms));
    }
}

#[test]
fn an_old_removal_cannot_clear_a_second_deletion() {
    let (_dir, v) = vault("eb-remove-again");
    v.set_enable_banking_login_cleanup(true);
    let id = shared_login(&v);
    v.delete_bank_connection(id).unwrap();
    let old = v.enable_banking_login_removals().unwrap();
    assert_eq!(old.len(), 1);
    assert_eq!(shared_login(&v), id);
    assert!(v.enable_banking_login_removals().unwrap().is_empty());
    v.delete_bank_connection(id).unwrap();
    v.acknowledge_enable_banking_login_removals(old.clone())
        .unwrap();
    let next = v.enable_banking_login_removals().unwrap();
    assert_eq!(next.len(), 1);
    assert!(next[0].deleted_ms > old[0].deleted_ms);
    shared_login(&v);
    v.set_enable_banking_login_cleanup(false);
    v.delete_bank_connection(id).unwrap();
    assert!(v.enable_banking_login_removals().unwrap().is_empty());
}

#[test]
fn neither_an_unshared_deletion_nor_an_imported_tombstone_queues_a_removal() {
    let (_da, a) = vault("eb-local");
    let (_db, b) = vault("eb-import");
    a.delete_bank_connection(shared_login(&a)).unwrap();
    assert!(a.enable_banking_login_removals().unwrap().is_empty());
    b.set_enable_banking_login_cleanup(true);
    b.merge_peer_snapshot(a.file_path()).unwrap();
    assert!(b.enable_banking_login_removals().unwrap().is_empty());
}

#[test]
fn a_live_twin_keeps_the_assignment_even_if_sharing_stops_before_its_deletion() {
    let (_d, v) = vault("eb-remove-twin");
    let one = login(&v, "enablebanking", "Bank");
    let two = login(&v, "enablebanking", "Bank");
    v.set_enable_banking_login_cleanup(true);
    v.delete_bank_connection(one).unwrap();
    v.set_enable_banking_login_cleanup(false);
    v.delete_bank_connection(two).unwrap();
    assert!(v.enable_banking_login_removals().unwrap().is_empty());
}
