use std::collections::HashMap;

use super::*;

fn vault(name: &str) -> (crate::test_support::TempDir, std::sync::Arc<Vault>) {
    let dir = crate::test_support::TempDir::new(name);
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    (dir, v)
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

/// Enters an API signature set the way the add-bank forms do: global keys.
fn set_signature(v: &Vault, user: &str) {
    v.set_setting("paypal.api_username".into(), user.into())
        .unwrap();
    v.set_setting("paypal.api_password".into(), format!("pw-{user}"))
        .unwrap();
    v.set_setting("paypal.api_signature".into(), format!("sig-{user}"))
        .unwrap();
}

/// PayPal settings of the login's sync context as `begin_sync` builds them
/// (global keys + the login's own overlay).
fn context(v: &Vault, connection_id: i64) -> HashMap<String, String> {
    let db = v.db().unwrap();
    let mut settings = HashMap::new();
    for k in KEYS {
        if let Some(val) = Vault::setting_inner(&db, k).unwrap() {
            settings.insert(k.to_string(), SecretString::new(val));
        }
    }
    overlay(&db, connection_id, &mut settings).unwrap();
    settings
        .into_iter()
        .map(|(k, s)| (k, s.expose().to_string()))
        .collect()
}

#[test]
fn a_logins_own_credentials_change_only_that_login() {
    let (_d, v) = vault("girocrab-paypal-logins-own");
    set_signature(&v, "default");
    let a = login(&v, "paypal", "A");
    let b = login(&v, "paypal", "B");
    for (key, value) in [
        ("paypal.api_username", "a"),
        ("paypal.api_password", "pw-a"),
        ("paypal.api_signature", "sig-a"),
    ] {
        v.set_setting(own_key(key, a), value.into()).unwrap();
    }
    assert_eq!(context(&v, a)["paypal.api_username"], "a");
    assert_eq!(context(&v, b)["paypal.api_username"], "default");
}

#[test]
fn own_set_replaces_the_whole_default_set() {
    let (_d, v) = vault("girocrab-paypal-logins-replace");
    v.set_setting("paypal.client_id".into(), "rest-app".into())
        .unwrap();
    v.set_setting("paypal.client_secret".into(), "rest-secret".into())
        .unwrap();
    let a = login(&v, "paypal", "A");
    v.set_setting(own_key("paypal.api_signature", a), "sig-a".into())
        .unwrap();
    let ctx = context(&v, a);
    assert_eq!(
        ctx.get("paypal.api_signature").map(String::as_str),
        Some("sig-a")
    );
    assert!(!ctx.contains_key("paypal.client_id"));
    assert!(!ctx.contains_key("paypal.client_secret"));
}

#[test]
fn own_password_and_signature_are_stored_as_secret() {
    let (_d, v) = vault("girocrab-paypal-logins-secret");
    let a = login(&v, "paypal", "A");
    for key in KEYS {
        v.set_setting(own_key(key, a), "x".into()).unwrap();
    }
    let db = v.db().unwrap();
    let secret = |k: &str| -> i64 {
        db.query_row(
            "SELECT is_secret FROM settings WHERE key = ?1",
            [own_key(k, a)],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(secret("paypal.api_password"), 1);
    assert_eq!(secret("paypal.api_signature"), 1);
    assert_eq!(secret("paypal.client_secret"), 1);
    assert_eq!(secret("paypal.api_username"), 0);
}

#[test]
fn deleting_and_merging_logins_moves_or_removes_their_credentials() {
    let (_d, v) = vault("girocrab-paypal-logins-delete");
    let a = login(&v, "paypal", "A");
    v.set_setting(own_key("paypal.api_signature", a), "sig-a".into())
        .unwrap();
    v.delete_bank_connection(a).unwrap();
    assert!(own_set(&v.db().unwrap(), a).unwrap().is_empty());

    // duplicate logins: the kept one takes over the credentials
    let keep = login(&v, "paypal", "same");
    let dup = login(&v, "paypal", "same");
    v.set_setting(own_key("paypal.api_signature", dup), "sig-dup".into())
        .unwrap();
    assert_eq!(v.deduplicate_bank_connections().unwrap(), 1);
    let db = v.db().unwrap();
    assert_eq!(*own_set(&db, keep).unwrap()[0].1, "sig-dup");
    assert!(own_set(&db, dup).unwrap().is_empty());
}
