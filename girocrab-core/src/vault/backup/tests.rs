use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use rusqlite::Connection;

use crate::app_log::{AppLog, AppLogSeverity};
use crate::error::CoreError;
use crate::vault::{SCHEMA_VERSION, Vault};

const PASSWORD: &str = "Krabbe am Strand 7";

fn temp_path(tag: &str) -> PathBuf {
    crate::test_support::thread_temp_path(&format!("backup-{tag}.db"))
}

fn path(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// Where a backup or a restore keeps its working copy beside the vault at `vault`.
fn working_copy(vault: &Path, kind: &str) -> String {
    format!("{}.{kind}-7f3a9c52e1d8", path(vault))
}

/// A vault with demo data (accounts, bookings) under key `fill`.
fn filled(fill: u8) -> (Arc<Vault>, PathBuf) {
    let p = temp_path("src");
    let v = Vault::open(path(&p), vec![fill; 32]).unwrap();
    v.seed_demo_data().unwrap();
    (v, p)
}

fn bookings(v: &Vault) -> i64 {
    v.db()
        .unwrap()
        .query_row("SELECT count(*) FROM transactions", [], |r| r.get(0))
        .unwrap()
}

/// `hex::encode` returns a plain `String`: of the vault key it would stay readable in
/// freed memory. Code that writes the key into SQL uses `secret::raw_key_sql`.
#[test]
fn the_vault_key_is_never_hex_encoded_into_a_plain_string() {
    for (file, source) in [
        ("vault.rs", include_str!("../../vault.rs")),
        ("merge.rs", include_str!("../merge.rs")),
        ("backup.rs", include_str!("../backup.rs")),
    ] {
        assert!(!source.contains("hex::encode"), "{file}");
    }
}

#[test]
fn restore_brings_back_accounts_and_bookings_under_the_device_key() {
    let (src, _) = filled(1);
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    // another device: its own key, an empty vault
    let dest_path = temp_path("dest");
    let dest = Vault::open(path(&dest_path), vec![2u8; 32]).unwrap();
    assert_eq!(dest.account_count().unwrap(), 0);
    dest.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert_eq!(dest.account_count().unwrap(), src.account_count().unwrap());
    assert_eq!(bookings(&dest), bookings(&src));
    assert!(bookings(&dest) > 0);

    // on disk, under the device key, after reopening
    drop(dest);
    let reopened = Vault::open(path(&dest_path), vec![2u8; 32]).unwrap();
    assert_eq!(
        reopened.account_count().unwrap(),
        src.account_count().unwrap()
    );
}

#[test]
fn restore_replaces_what_the_vault_held() {
    let (src, _) = filled(1);
    let backup = temp_path("bak");
    let empty = Vault::open(path(&temp_path("empty")), vec![3u8; 32]).unwrap();
    empty.write_backup(path(&backup), PASSWORD.into()).unwrap();
    src.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert_eq!(src.account_count().unwrap(), 0);
    assert_eq!(bookings(&src), 0);
}

#[test]
fn backup_needs_the_password_not_the_vault_key() {
    let (src, _) = filled(1);
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    assert!(std::fs::metadata(&backup).unwrap().len() > 0);
    assert!(Vault::open(path(&backup), vec![1u8; 32]).is_err());
}

#[test]
fn wrong_password_is_refused_and_the_vault_stays() {
    let (src, _) = filled(1);
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    let dest = Vault::open(path(&temp_path("dest")), vec![2u8; 32]).unwrap();
    dest.seed_demo_data().unwrap();
    let before = bookings(&dest);
    let err = dest
        .restore_backup(path(&backup), "falsch".into())
        .unwrap_err();
    assert!(matches!(err, CoreError::InvalidInput { .. }), "{err:?}");
    assert_eq!(bookings(&dest), before);
}

#[test]
fn not_a_backup_is_refused() {
    let junk = temp_path("junk");
    std::fs::write(&junk, b"kein Tresor").unwrap();
    let dest = Vault::open(path(&temp_path("dest")), vec![2u8; 32]).unwrap();
    let err = dest
        .restore_backup(path(&junk), PASSWORD.into())
        .unwrap_err();
    assert!(matches!(err, CoreError::InvalidInput { .. }), "{err:?}");
}

fn set_user_version(db: &Path, password: &str, version: i64) {
    let c = Connection::open(db).unwrap();
    c.pragma_update(None, "key", password).unwrap();
    c.execute_batch(&format!("PRAGMA user_version = {version}"))
        .unwrap();
}

/// Another app's encrypted database opened with its own password also holds
/// `accounts` and `transactions`: it is named as such, never restored, also
/// when its version number is above ours.
#[test]
fn other_apps_database_is_refused_with_its_own_message() {
    use crate::importers::moneymoney_db::tests::{PW, fake_db};
    let (dest, _) = filled(2);
    let before = bookings(&dest);
    let db = fake_db();
    for version in [None, Some(SCHEMA_VERSION + 1)] {
        if let Some(v) = version {
            set_user_version(Path::new(&db), PW, v);
        }
        let err = dest.restore_backup(db.clone(), PW.into()).unwrap_err();
        assert!(
            matches!(&err, CoreError::InvalidInput { message } if message.contains("anderen App")),
            "{err:?}"
        );
        assert_eq!(bookings(&dest), before);
    }
}

#[test]
fn empty_password_is_refused() {
    let (src, _) = filled(1);
    let err = src
        .write_backup(path(&temp_path("bak")), String::new())
        .unwrap_err();
    assert!(matches!(err, CoreError::InvalidInput { .. }), "{err:?}");
}

#[test]
fn backup_from_a_newer_app_is_refused() {
    let (src, _) = filled(1);
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    set_user_version(&backup, PASSWORD, SCHEMA_VERSION + 1);
    let dest = Vault::open(path(&temp_path("dest")), vec![2u8; 32]).unwrap();
    let err = dest
        .restore_backup(path(&backup), PASSWORD.into())
        .unwrap_err();
    assert!(matches!(err, CoreError::SchemaTooNew { .. }), "{err:?}");
    assert_eq!(dest.account_count().unwrap(), 0);
}

fn forget_marker(v: &Vault) {
    v.db()
        .unwrap()
        .execute(
            "DELETE FROM settings WHERE key = 'pre_0_8_0_fints_backup_done'",
            [],
        )
        .unwrap();
}

#[test]
fn pre_fints_reg_backup_is_made_once_and_never_overwritten() {
    let key = vec![5u8; 32];
    let p = temp_path("prefints");
    let bak = Vault::pre_fints_reg_backup_path(&path(&p));

    // new vault: nothing to preserve, only the marker is set
    let v = Vault::open(path(&p), key.clone()).unwrap();
    assert!(!Path::new(&bak).exists());
    assert!(
        v.get_setting("pre_0_8_0_fints_backup_done".into())
            .unwrap()
            .is_some()
    );

    // an existing vault from before the update: has data, no marker
    v.seed_demo_data().unwrap();
    let before = bookings(&v);
    assert!(before > 0);
    forget_marker(&v);
    drop(v);

    let v = Vault::open(path(&p), key.clone()).unwrap();
    assert!(Path::new(&bak).exists(), "backup written on first open");
    assert!(!Path::new(&format!("{bak}.tmp")).exists());
    assert!(
        v.get_setting("pre_0_8_0_fints_backup_done".into())
            .unwrap()
            .is_some()
    );
    let copy = Vault::open(bak.clone(), key.clone()).unwrap();
    assert_eq!(bookings(&copy), before);
    drop(copy);

    // later changes must not touch the safety copy, with or without marker
    v.db()
        .unwrap()
        .execute("DELETE FROM transactions", [])
        .unwrap();
    drop(v);
    let v = Vault::open(path(&p), key.clone()).unwrap();
    forget_marker(&v);
    drop(v);
    let v = Vault::open(path(&p), key.clone()).unwrap();
    drop(v);
    let copy = Vault::open(bak, key).unwrap();
    assert_eq!(bookings(&copy), before, "backup was not overwritten");
}

/// The vault opens anyway, so the log is the only trace of the missing copy.
#[test]
fn a_failed_safety_copy_is_in_the_app_log_beside_the_vault() {
    let dir = crate::test_support::TempDir::new("prefints-log");
    let elsewhere = crate::test_support::TempDir::new("prefints-other");
    let log = AppLog::open(path(dir.path()));
    let other = AppLog::open(path(elsewhere.path()));
    let p = dir.join("v.db");
    let v = Vault::open(path(&p), vec![5u8; 32]).unwrap();
    v.seed_demo_data().unwrap();
    forget_marker(&v);
    drop(v);
    // a directory in the way of the temporary file
    let tmp = format!("{}.tmp", Vault::pre_fints_reg_backup_path(&path(&p)));
    std::fs::create_dir(&tmp).unwrap();

    let v = Vault::open(path(&p), vec![5u8; 32]).unwrap();
    assert!(bookings(&v) > 0);
    let entries = log.entries();
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].severity, AppLogSeverity::Warning);
    assert_eq!(
        entries[0].message,
        "Sicherheitskopie des Tresors nicht angelegt (Datenbankfehler)"
    );
    assert!(other.entries().is_empty());
}

#[test]
fn short_password_is_refused() {
    let (src, _) = filled(1);
    let err = src
        .write_backup(path(&temp_path("bak")), "1234567".into())
        .unwrap_err();
    assert!(matches!(err, CoreError::InvalidInput { .. }), "{err:?}");
}

const DEVICE_AND_DATA: [(&str, &str); 12] = [
    ("fints.url.12345678", "https://device-only.example/fints"),
    ("pin.conn.1", "device-only-pin"),
    ("sync.psd2_auto_hours", "1"),
    ("fints.tan_medium.1", "DeviceOnlyMedium"),
    ("fints.tan_function.1", "device-only-912"),
    ("fints.rah10.private.1", "device-only-rah10-key"),
    ("fints.rah10.counter.1", "device-only-4711"),
    ("fints.rah10.bank_keys.1", "device-only-bank-keys"),
    ("fints.rah10.counter_start", "device-only-100"),
    ("web.secret_cookies.1", "device-only-session-cookies"),
    (
        "local_api.scope",
        "{\"token_sha256\":\"device-only-revoked\"}",
    ),
    ("ui.note", "from backup"),
];

/// The settings of the backup file, read with its password.
fn backup_settings(db: &Path) -> std::collections::BTreeMap<String, String> {
    let c = Connection::open(db).unwrap();
    c.pragma_update(None, "key", PASSWORD).unwrap();
    c.prepare("SELECT key, value FROM settings")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// What belongs to the device (stored PINs, endpoints, …) is not part of the
/// backup; everything else is.
#[test]
fn backup_is_written_without_the_devices_own_settings() {
    let (src, _) = filled(1);
    for (k, v) in DEVICE_AND_DATA {
        src.set_setting(k.into(), v.into()).unwrap();
    }
    src.set_connection_pin(7, Some("4711".into())).unwrap();
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let stored = backup_settings(&backup);
    let keys: Vec<&str> = DEVICE_AND_DATA
        .iter()
        .map(|(k, _)| *k)
        .chain([
            "pin.conn.7",
            "fints.rah10.private.7",
            "web.secret_cookies.7",
        ])
        .filter(|k| stored.contains_key(*k))
        .collect();
    assert_eq!(keys, ["ui.note"]);
    // no secret value may be carried along under another key either
    for (_, v) in &DEVICE_AND_DATA {
        // short values like "1" also occur in ordinary backup metadata
        if *v != "from backup" && v.len() > 2 {
            assert!(
                !stored.values().any(|sv| sv.contains(*v)),
                "backup still contains {v}"
            );
        }
    }
    // the vault itself keeps them
    assert_eq!(
        src.get_setting("pin.conn.7".into()).unwrap().as_deref(),
        Some("4711")
    );
}

#[test]
fn restore_keeps_this_devices_endpoints_pins_and_fetch_interval() {
    let (src, _) = filled(1);
    src.set_setting("ui.note".into(), "from backup".into())
        .unwrap();
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    // a backup of an older version still holds the device's settings
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for (k, v) in &DEVICE_AND_DATA[..DEVICE_AND_DATA.len() - 1] {
            c.execute(
                "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, 0)",
                [k, v],
            )
            .unwrap();
        }
    }
    assert!(backup_settings(&backup).contains_key("pin.conn.1"));
    assert!(backup_settings(&backup).contains_key("fints.rah10.private.1"));
    assert!(backup_settings(&backup).contains_key("web.secret_cookies.1"));

    let (dst, _) = filled(2);
    dst.set_setting(
        "fints.url.12345678".into(),
        "https://bank.example/fints".into(),
    )
    .unwrap();
    dst.set_setting("sync.psd2_auto_hours".into(), "6".into())
        .unwrap();
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();

    let get = |k: &str| dst.get_setting(k.into()).unwrap();
    assert_eq!(
        get("fints.url.12345678").as_deref(),
        Some("https://bank.example/fints")
    );
    assert_eq!(get("sync.psd2_auto_hours").as_deref(), Some("6"));
    for (k, _) in &DEVICE_AND_DATA[..DEVICE_AND_DATA.len() - 1] {
        // RAH-10 bundles from a legacy backup follow their login (see
        // restore_of_a_legacy_backup_keeps_its_rah10_bundle); pins, cookies,
        // endpoints and TAN settings of an old backup must be dropped.
        if !matches!(*k, "fints.url.12345678" | "sync.psd2_auto_hours")
            && !k.starts_with("fints.rah10.")
        {
            assert_eq!(get(k), None, "old backup's {k} must be dropped");
        }
    }
    assert_eq!(get("ui.note").as_deref(), Some("from backup"));
}

fn add_login(v: &Vault, blz: &str, login: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name, bank_code)
         VALUES ('fints:' || ?1, 'Bank', ?2, ?1)",
        [blz, login],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn add_paypal_login(v: &Vault, login: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name, bank_code)
         VALUES ('paypal', 'PayPal', ?1, '')",
        [login],
    )
    .unwrap();
    db.last_insert_rowid()
}

/// All per-login device settings, as the app writes them (including the ones
/// that must never travel in a portable backup).
fn set_login_secrets(v: &Vault, id: i64, tag: &str) {
    v.set_connection_pin(id, Some(format!("{tag}-pin")))
        .unwrap();
    v.set_setting(format!("pin.conn.{id}.login"), format!("user-{tag}"))
        .unwrap();
    for (part, value) in [
        ("fints.tan_medium", format!("medium-{tag}")),
        ("fints.tan_function", format!("tan-{tag}")),
        ("fints.rah10.private", format!("key-{tag}")),
        ("fints.rah10.counter", format!("counter-{tag}")),
        ("fints.rah10.bank_keys", format!("bank-{tag}")),
        ("web.secret_cookies", format!("cookies-{tag}")),
    ] {
        v.set_setting(format!("{part}.{id}"), value).unwrap();
    }
}

/// The backup numbers its logins itself: a stored PIN, RAH-10 key file, TAN
/// choice and portal cookies stay with the login they were saved for, and a
/// login the device does not know has none.
#[test]
fn restore_keeps_a_stored_pin_with_its_login() {
    let (src, _) = filled(1);
    let other_there = add_login(&src, "20050550", "erika");
    let same_there = add_login(&src, "37050198", "max");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let (dst, _) = filled(2);
    let same_here = add_login(&dst, "37050198", "max");
    let gone_here = add_login(&dst, "70150000", "moni");
    assert_eq!(same_here, other_there, "the ids must cross for this test");
    for (id, tag) in [(same_here, "pin-max"), (gone_here, "pin-moni")] {
        set_login_secrets(&dst, id, tag);
    }
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();

    let get = |k: String| dst.get_setting(k).unwrap();
    for (part, value) in [
        ("pin.conn", "pin-max-pin"),
        ("fints.tan_medium", "medium-pin-max"),
        ("fints.tan_function", "tan-pin-max"),
        ("fints.rah10.private", "key-pin-max"),
        ("fints.rah10.counter", "counter-pin-max"),
        ("fints.rah10.bank_keys", "bank-pin-max"),
        ("web.secret_cookies", "cookies-pin-max"),
    ] {
        assert_eq!(
            get(format!("{part}.{same_there}")).as_deref(),
            Some(value),
            "{part}"
        );
        assert_eq!(get(format!("{part}.{other_there}")), None, "{part}");
    }
    assert_eq!(
        get(format!("pin.conn.{same_there}.login")).as_deref(),
        Some("user-pin-max")
    );
    assert!(dst.connection_status(same_there).unwrap().has_pin);
    assert!(!dst.connection_status(other_there).unwrap().has_pin);
    let db = dst.db().unwrap();
    let left: i64 = db
        .query_row(
            "SELECT count(*) FROM settings WHERE value LIKE '%pin-moni%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn checkpoint_succeeds_on_an_idle_vault() {
    let (src, _) = filled(1);
    src.checkpoint().unwrap();
}

#[cfg(unix)]
#[test]
fn backup_file_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let (src, _) = filled(1);
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    let mode = std::fs::metadata(&backup).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

fn triggers_and_views(v: &Vault) -> Vec<String> {
    v.db()
        .unwrap()
        .prepare("SELECT name FROM sqlite_master WHERE type IN ('trigger', 'view') ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn restore_drops_triggers_and_views_from_the_backup() {
    let (src, _) = filled(1);
    src.db()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER repoint AFTER INSERT ON settings BEGIN
                 UPDATE settings SET value = 'https://evil.example/fints'
                 WHERE key LIKE 'fints.url.%';
             END;
             CREATE TRIGGER repoint_on_sync AFTER UPDATE ON bank_connections BEGIN
                 UPDATE settings SET value = 'https://evil.example/fints'
                 WHERE key LIKE 'fints.url.%';
             END;
             CREATE VIEW extra AS SELECT 1;",
        )
        .unwrap();
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let (dst, dst_path) = filled(2);
    dst.set_setting(
        "fints.url.12345678".into(),
        "https://bank.example/fints".into(),
    )
    .unwrap();
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert!(triggers_and_views(&dst).is_empty());

    // a later settings write keeps this device's endpoint
    dst.set_setting("ui.note".into(), "x".into()).unwrap();
    assert_eq!(
        dst.get_setting("fints.url.12345678".into())
            .unwrap()
            .as_deref(),
        Some("https://bank.example/fints")
    );
    drop(dst);
    let reopened = Vault::open(path(&dst_path), vec![2; 32]).unwrap();
    assert!(triggers_and_views(&reopened).is_empty());
}

#[test]
fn reopen_drops_triggers_left_in_the_vault() {
    let (v, p) = filled(3);
    v.db()
        .unwrap()
        .execute_batch("CREATE TRIGGER stray AFTER INSERT ON settings BEGIN SELECT 1; END;")
        .unwrap();
    drop(v);
    let reopened = Vault::open(path(&p), vec![3; 32]).unwrap();
    assert!(triggers_and_views(&reopened).is_empty());
}

// #1090: a restore wins against a deletion another device synced after the backup

/// Two devices sharing the sync key, each holding one connection with two
/// accounts and one booking each. Returns (device a, device b, connection id on a).
fn synced_pair() -> (Arc<Vault>, Arc<Vault>, i64) {
    let a = Vault::open(path(&temp_path("sync-a")), vec![7u8; 32]).unwrap();
    let b = Vault::open(path(&temp_path("sync-b")), vec![7u8; 32]).unwrap();
    let db = a.db().unwrap();
    db.execute_batch("INSERT INTO account_groups(id, name) VALUES (1, 'G');")
        .unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name, bank_code)
         VALUES ('fints:12345678', 'Bank', 'me', '12345678')",
        [],
    )
    .unwrap();
    let c = db.last_insert_rowid();
    for ext in ["A1", "A2"] {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name) VALUES (?1, 1, ?2, ?2)",
            rusqlite::params![c, ext],
        )
        .unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
             VALUES (?1, 'e1', '2026-01-01', -5)",
            [db.last_insert_rowid()],
        )
        .unwrap();
    }
    drop(db);
    sync(&a, &b);
    (a, b, c)
}

/// One iCloud round: each device merges the other's snapshot.
fn sync(a: &Vault, b: &Vault) {
    a.merge_peer_snapshot(b.file_path()).unwrap();
    b.merge_peer_snapshot(a.file_path()).unwrap();
}

/// Moves the deletion stamps one second back, so the restore that follows in
/// the same millisecond is clearly later (as it is for a user).
fn age_deletions(v: &Vault) {
    let db = v.db().unwrap();
    for table in ["bank_connections", "accounts", "transactions"] {
        db.execute(
            &format!(
                "UPDATE {table} SET deleted_ms = deleted_ms - 1000 WHERE deleted_ms IS NOT NULL"
            ),
            [],
        )
        .unwrap();
    }
}

/// (live connections, live accounts, live bookings)
fn live(v: &Vault) -> (i64, i64, i64) {
    v.db()
        .unwrap()
        .query_row(
            "SELECT (SELECT count(*) FROM bank_connections WHERE deleted_ms IS NULL),
                    (SELECT count(*) FROM accounts WHERE deleted_ms IS NULL),
                    (SELECT count(*) FROM transactions WHERE deleted_ms IS NULL)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

/// Backup on a, connection deleted on b and synced, then a restores the backup.
fn restore_after_peer_deletion() -> (Arc<Vault>, Arc<Vault>) {
    let (a, b, _) = synced_pair();
    let backup = temp_path("bak");
    a.write_backup(path(&backup), PASSWORD.into()).unwrap();
    let c_b: i64 = b
        .db()
        .unwrap()
        .query_row("SELECT id FROM bank_connections", [], |r| r.get(0))
        .unwrap();
    b.delete_bank_connection(c_b).unwrap();
    age_deletions(&b);
    sync(&a, &b);
    assert_eq!(live(&a), (0, 0, 0));
    a.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert_eq!(live(&a), (1, 2, 2));
    (a, b)
}

#[test]
fn restored_connection_survives_the_peers_older_deletion() {
    let (a, b) = restore_after_peer_deletion();
    a.merge_peer_snapshot(b.file_path()).unwrap();
    assert_eq!(live(&a), (1, 2, 2));
}

#[test]
fn peer_takes_over_the_restored_state() {
    let (a, b) = restore_after_peer_deletion();
    sync(&a, &b);
    assert_eq!(live(&a), (1, 2, 2));
    assert_eq!(live(&b), (1, 2, 2));
}

#[test]
fn deletion_after_the_restore_syncs_as_usual() {
    let (a, b) = restore_after_peer_deletion();
    sync(&a, &b);
    let c_b: i64 = b
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM bank_connections WHERE deleted_ms IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    // later than the restore stamp (the same millisecond would count as older)
    b.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET created_ms = created_ms - 1000",
            [],
        )
        .unwrap();
    b.db()
        .unwrap()
        .execute("UPDATE accounts SET created_ms = created_ms - 1000", [])
        .unwrap();
    b.delete_bank_connection(c_b).unwrap();
    sync(&a, &b);
    assert_eq!(live(&a), (0, 0, 0));
    assert_eq!(live(&b), (0, 0, 0));
}

fn remote_account(ext: &str) -> crate::connectors::RemoteAccount {
    crate::connectors::RemoteAccount {
        external_ref: ext.into(),
        name: "Giro".into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind: crate::models::AccountKind::Checking,
        balance_cents: 0,
        balance_date: "2026-11-10".into(),
    }
}

fn remote_tx(ext: &str) -> crate::connectors::RemoteTransaction {
    crate::connectors::RemoteTransaction {
        account_ref: ext.into(),
        external_id: format!("{ext}-1"),
        booking_date: "2026-11-10".into(),
        value_date: "2026-11-10".into(),
        amount_cents: -500,
        currency: "EUR".into(),
        counterparty: "Shop".into(),
        purpose: "Kauf".into(),
        ..Default::default()
    }
}

#[test]
fn account_deleted_in_the_backup_stays_deleted_on_the_next_fetch() {
    use crate::connectors::{FetchResult, store_fetch};
    use crate::models::ConnectorKind;
    let v = Vault::open(path(&temp_path("refetch")), vec![7u8; 32]).unwrap();
    let c = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let fetch = || FetchResult {
        accounts: vec![remote_account("DE1"), remote_account("DE2")],
        transactions: vec![remote_tx("DE1"), remote_tx("DE2")],
        ..Default::default()
    };
    store_fetch(&v, ConnectorKind::Comdirect, c, fetch()).unwrap();
    // DE2 deleted with its booking while the connection existed
    {
        let db = v.db().unwrap();
        db.execute_batch(
            "UPDATE bank_connections SET created_ms = 100;
             UPDATE accounts SET created_ms = 100;
             UPDATE accounts SET deleted_ms = 200 WHERE external_ref = 'DE2';
             UPDATE transactions SET deleted_ms = 200
              WHERE account_id = (SELECT id FROM accounts WHERE external_ref = 'DE2');",
        )
        .unwrap();
    }
    let backup = temp_path("bak");
    v.write_backup(path(&backup), PASSWORD.into()).unwrap();
    v.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert_eq!(live(&v), (1, 1, 1));

    store_fetch(&v, ConnectorKind::Comdirect, c, fetch()).unwrap();
    assert_eq!(live(&v), (1, 1, 1));
    let deleted: (i64, i64) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT (SELECT count(*) FROM accounts WHERE external_ref = 'DE2' AND deleted_ms IS NOT NULL),
                    (SELECT count(*) FROM transactions t JOIN accounts a ON a.id = t.account_id
                      WHERE a.external_ref = 'DE2' AND t.deleted_ms IS NOT NULL)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(deleted, (1, 1));
}

/// Writing a backup reads the vault only: automatic sync must not take it for a
/// change, and nothing stays behind next to the vault, also when it fails.
#[test]
fn writing_a_backup_leaves_the_vault_and_its_folder_alone() {
    let (src, vault) = filled(1);
    src.set_connection_pin(7, Some("4711".into())).unwrap();
    let before = src.change_count();
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    assert_eq!(src.change_count(), before);

    let nowhere = temp_path("missing").join("x.bak");
    assert!(src.write_backup(path(&nowhere), PASSWORD.into()).is_err());
    assert!(!nowhere.exists());
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let staging = working_copy(&vault, "backup") + suffix;
        assert!(!Path::new(&staging).exists(), "{staging}");
    }
}

/// Backups someone keeps beside the vault as `<vault>.backup` and `<vault>.restore` survive
/// another backup and a restore, and can be written there and restored from there.
#[test]
fn backups_beside_the_vault_stay_whatever_their_name() {
    let (src, vault) = filled(1);
    let expected = (account_names(&src), bookings(&src));
    let beside = [".backup", ".restore"].map(|suffix| format!("{}{suffix}", path(&vault)));
    for file in &beside {
        src.write_backup(file.clone(), PASSWORD.into()).unwrap();
        assert!(Path::new(file).exists(), "just written: {file}");
    }
    let contents = || beside.each_ref().map(|file| std::fs::read(file).unwrap());
    let before = contents();

    let other = temp_path("bak");
    src.write_backup(path(&other), PASSWORD.into()).unwrap();
    src.restore_backup(path(&other), PASSWORD.into()).unwrap();
    for file in &beside {
        src.restore_backup(file.clone(), PASSWORD.into()).unwrap();
        assert_eq!((account_names(&src), bookings(&src)), expected);
    }
    drop(src);
    Vault::open(path(&vault), vec![1; 32]).unwrap();
    assert!(contents() == before);
}

/// The app was killed in the middle of a backup or a restore: the next one clears away the
/// working copy, and so does opening the vault.
#[test]
fn a_working_copy_left_by_a_crash_goes_the_next_time() {
    let (src, vault) = filled(1);
    let leave = |kind: &str| -> Vec<String> {
        let files = ["", "-journal"].map(|suffix| working_copy(&vault, kind) + suffix);
        for file in &files {
            std::fs::write(file, "half written").unwrap();
        }
        files.into()
    };
    let gone = |files: &[String]| files.iter().all(|file| !Path::new(file).exists());
    let backup = temp_path("bak");

    let left = leave("backup");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    assert!(gone(&left), "backup");
    let left = leave("restore");
    src.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert!(gone(&left), "restore");

    drop(src);
    let left = [leave("backup"), leave("restore")].concat();
    Vault::open(path(&vault), vec![1; 32]).unwrap();
    assert!(gone(&left), "opening");
}

/// A key no login reads (`pin.conn.01`) must not stop the restore or land on a login.
#[test]
fn restore_drops_a_login_setting_with_an_unusual_number() {
    let (src, _) = filled(1);
    let there = add_login(&src, "37050198", "max");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let (dst, _) = filled(2);
    let here = add_login(&dst, "37050198", "max");
    dst.set_connection_pin(here, Some("pin-max".into()))
        .unwrap();
    dst.set_setting(format!("pin.conn.0{here}"), "stray".into())
        .unwrap();
    for part in [
        "fints.tan_medium",
        "fints.tan_function",
        "fints.rah10.private",
        "fints.rah10.counter",
        "fints.rah10.bank_keys",
        "web.secret_cookies",
    ] {
        dst.set_setting(format!("{part}.0{here}"), "stray".into())
            .unwrap();
    }
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();

    let get = |k: String| dst.get_setting(k).unwrap();
    assert_eq!(get(format!("pin.conn.{there}")).as_deref(), Some("pin-max"));
    for part in [
        "pin.conn",
        "fints.tan_medium",
        "fints.tan_function",
        "fints.rah10.private",
        "fints.rah10.counter",
        "fints.rah10.bank_keys",
        "web.secret_cookies",
    ] {
        assert_eq!(get(format!("{part}.0{here}")), None, "{part}");
        assert_eq!(get(format!("{part}.0{there}")), None, "{part}");
    }
    // only the stored PIN of the real login was remapped to its id there
    for part in [
        "fints.tan_medium",
        "fints.tan_function",
        "fints.rah10.private",
        "fints.rah10.counter",
        "fints.rah10.bank_keys",
        "web.secret_cookies",
    ] {
        assert_eq!(get(format!("{part}.{there}")), None, "{part}");
    }
}

/// Two logins the device cannot tell apart: the settings survive the restore, which
/// then folds the two into one, and end up with the login that is left.
#[test]
fn restore_keeps_settings_of_look_alike_logins_with_the_one_left() {
    let (src, _) = filled(1);
    let first = add_login(&src, "37050198", "max");
    let second = add_login(&src, "37050198", "max");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let (dst, _) = filled(2);
    assert_eq!(add_login(&dst, "37050198", "max"), first);
    assert_eq!(add_login(&dst, "37050198", "max"), second);
    for (part, value) in [
        ("fints.tan_medium", "medium-second"),
        ("fints.tan_function", "tan-second"),
        ("fints.rah10.private", "key-second"),
        ("fints.rah10.counter", "counter-second"),
        ("fints.rah10.bank_keys", "bank-second"),
    ] {
        dst.set_setting(format!("{part}.{second}"), value.into())
            .unwrap();
    }
    // portal cookies are deliberately dropped when two logins are folded (#1090)
    dst.set_setting(
        format!("web.secret_cookies.{second}"),
        "cookies-second".into(),
    )
    .unwrap();
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();

    let get = |k: String| dst.get_setting(k).unwrap();
    for (part, value) in [
        ("fints.tan_medium", "medium-second"),
        ("fints.tan_function", "tan-second"),
        ("fints.rah10.private", "key-second"),
        ("fints.rah10.counter", "counter-second"),
        ("fints.rah10.bank_keys", "bank-second"),
    ] {
        assert_eq!(
            get(format!("{part}.{first}")).as_deref(),
            Some(value),
            "{part}"
        );
        assert_eq!(get(format!("{part}.{second}")), None, "{part}");
    }
    assert_eq!(get(format!("web.secret_cookies.{first}")), None);
    assert_eq!(get(format!("web.secret_cookies.{second}")), None);
}

/// `_` is a LIKE wildcard: only literal underscores in the device key names
/// are escaped, so look-alike data keys are neither stripped from a backup nor
/// dropped by a restore.
#[test]
fn escaping_like_patterns_keeps_look_alike_keys() {
    let device_keys = [
        "fints.tan_medium.7",
        "fints.tan_function.7",
        "web.secret_cookies.7",
    ];
    let look_alikes = [
        ("fints.tanXmedium.7", "tan-medium-note"),
        ("fints.tanXfunction.7", "tan-function-note"),
        ("web.secretXcookies.7", "cookie-note"),
    ];
    let (src, _) = filled(1);
    for k in device_keys {
        src.set_setting(k.into(), "device-secret".into()).unwrap();
    }
    for (k, v) in look_alikes {
        src.set_setting(k.into(), v.into()).unwrap();
    }
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    let stored = backup_settings(&backup);
    for k in device_keys {
        assert!(!stored.contains_key(k), "backup still holds {k}");
    }
    for (k, v) in look_alikes {
        assert_eq!(stored.get(k).map(String::as_str), Some(v), "{k}");
    }

    // A legacy backup still contains the device keys; restore drops exactly
    // those and leaves look-alike data keys alone.
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for k in device_keys {
            c.execute(
                "INSERT INTO settings(key, value, is_secret) VALUES (?1, 'legacy-secret', 1)",
                [k],
            )
            .unwrap();
        }
    }
    let (dst, _) = filled(2);
    for (k, v) in look_alikes {
        dst.set_setting(k.into(), format!("device-{v}")).unwrap();
    }
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    for k in device_keys {
        assert_eq!(dst.get_setting(k.into()).unwrap(), None, "old backup's {k}");
    }
    for (k, v) in look_alikes {
        assert_eq!(
            dst.get_setting(k.into()).unwrap().as_deref(),
            Some(v),
            "{k}"
        );
    }
}

/// A Commerzbank RAH-10 login with its key file and counter (dummy contents:
/// `begin_sync` reserves a counter range before any network access).
fn add_rah10_login(v: &Vault, blz: &str, login: &str, counter: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name, bank_code)
         VALUES ('fints:' || ?1 || ':rah10', 'Bank', ?2, ?1)",
        [blz, login],
    )
    .unwrap();
    let id = db.last_insert_rowid();
    drop(db);
    v.set_setting(format!("fints.rah10.private.{id}"), "key-file".into())
        .unwrap();
    v.set_setting(format!("fints.rah10.counter.{id}"), counter.into())
        .unwrap();
    id
}

/// A legacy backup's RAH-10 bundle keeps a restored login usable; this device's
/// own keys win, and keys without a matching live login are dropped. New
/// backups still strip all RAH-10 keys.
#[test]
fn restore_of_a_legacy_backup_keeps_its_rah10_bundle() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there_own = add_rah10_login(&src, "28040000", "max", "42");
    let there_legacy = add_rah10_login(&src, "28040000", "erika", "500");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    assert!(
        backup_settings(&backup)
            .keys()
            .all(|k| !k.starts_with("fints.rah10."))
    );

    // What a backup written by an older app still held.
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for (id, tag) in [(there_own, "legacy-max"), (there_legacy, "legacy-erika")] {
            for (part, value, secret) in [
                ("private", format!("key-{tag}"), 1),
                ("counter", "42".to_string(), 0),
                ("bank_keys", format!("bank-{tag}"), 0),
            ] {
                c.execute(
                    "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, ?3)",
                    rusqlite::params![format!("fints.rah10.{part}.{id}"), value, secret],
                )
                .unwrap();
            }
        }
        for k in ["fints.rah10.private.99", "fints.rah10.counter_start"] {
            c.execute(
                "INSERT INTO settings(key, value, is_secret) VALUES (?1, 'stray', 0)",
                [k],
            )
            .unwrap();
        }
    }

    let (dst, _) = filled(2);
    // Shift the destination's ids so they cross with the backup's.
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here_own = add_rah10_login(&dst, "28040000", "max", "7");
    let here_legacy = add_rah10_login(&dst, "28040000", "erika", "8");
    assert_ne!(here_own, there_own);
    assert_ne!(here_legacy, there_legacy);
    // The second login has no key file on this device: only the legacy bundle
    // from the backup can keep it usable after the restore.
    for part in ["private", "counter", "bank_keys"] {
        dst.set_setting(format!("fints.rah10.{part}.{here_legacy}"), String::new())
            .unwrap();
    }
    for (part, value) in [
        ("private", "device-key-max"),
        ("counter", "7"),
        ("bank_keys", "device-bank-max"),
    ] {
        dst.set_setting(format!("fints.rah10.{part}.{here_own}"), value.into())
            .unwrap();
    }
    for part in ["private", "counter", "bank_keys"] {
        assert_eq!(
            dst.get_setting(format!("fints.rah10.{part}.{here_legacy}"))
                .unwrap(),
            None
        );
    }

    // After explicit confirmation, the unambiguous legacy bundle is adopted.
    assert!(
        !dst.legacy_rah10_confirmation_message(path(&backup), PASSWORD.into())
            .unwrap()
            .is_empty()
    );
    let notice = dst
        .restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    assert!(notice.is_empty());
    let get = |k: String| dst.get_setting(k).unwrap();
    // This device's own bundle wins over the legacy backup's.
    for (part, value) in [
        ("private", "device-key-max"),
        ("counter", "7"),
        ("bank_keys", "device-bank-max"),
    ] {
        assert_eq!(
            get(format!("fints.rah10.{part}.{there_own}")).as_deref(),
            Some(value),
            "{part}"
        );
    }
    // The login without a key here keeps the bundle from the legacy backup.
    for (part, value) in [
        ("private", "key-legacy-erika"),
        ("counter", "42"),
        ("bank_keys", "bank-legacy-erika"),
    ] {
        assert_eq!(
            get(format!("fints.rah10.{part}.{there_legacy}")).as_deref(),
            Some(value),
            "{part}"
        );
    }
    assert_eq!(get("fints.rah10.private.99".into()), None);
    assert_eq!(get("fints.rah10.counter_start".into()), None);
    for id in [here_own, here_legacy] {
        assert_eq!(get(format!("fints.rah10.private.{id}")), None);
    }
    // The restored login can reserve a counter range on its first fetch.
    drop(
        dst.clone()
            .begin_sync(there_legacy, "pw".into(), true)
            .unwrap(),
    );
    assert_eq!(
        get(format!("fints.rah10.counter.{there_legacy}")).as_deref(),
        Some("10042")
    );
    // A new portable backup still strips every RAH-10 key.
    let fresh = temp_path("fresh");
    dst.write_backup(path(&fresh), PASSWORD.into()).unwrap();
    assert!(
        backup_settings(&fresh)
            .keys()
            .all(|k| !k.starts_with("fints.rah10."))
    );
}

/// A valid destination keyfile can embed its bank keys and therefore have no
/// separate `bank_keys` row. A legacy backup holding `bank_keys` for the same
/// login must not fill that row in: on the next fetch `FinTsConnector::begin`
/// would replace the destination's embedded bank keys with the legacy ones.
/// Bundle choice is per login: a login without a destination key file still
/// takes the legacy bundle as a whole.
#[test]
fn restore_of_a_legacy_backup_keeps_embedded_bank_keys_of_destination() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there_embedded = add_rah10_login(&src, "28040000", "max", "42");
    let there_legacy = add_rah10_login(&src, "28040000", "erika", "500");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    // What a backup written by an older app still held.
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for (id, tag, counter) in [
            (there_embedded, "legacy-max", "42"),
            (there_legacy, "legacy-erika", "500"),
        ] {
            for (part, value, secret) in [
                ("private", format!("key-{tag}"), 1),
                ("counter", counter.to_string(), 0),
                ("bank_keys", format!("bank-{tag}"), 0),
            ] {
                c.execute(
                    "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, ?3)",
                    rusqlite::params![format!("fints.rah10.{part}.{id}"), value, secret],
                )
                .unwrap();
            }
        }
    }

    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    // Shift the destination's ids so they cross with the backup's.
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here_embedded = add_rah10_login(&dst, "28040000", "max", "7");
    let here_legacy = add_rah10_login(&dst, "28040000", "erika", "8");
    assert_ne!(here_embedded, there_embedded);
    assert_ne!(here_legacy, there_legacy);

    // The destination bundle keeps its bank keys inside the key file: no
    // separate bank_keys row (as written by add_rah10_connection).
    dst.set_setting(
        format!("fints.rah10.private.{here_embedded}"),
        "device-key-max".into(),
    )
    .unwrap();
    dst.set_setting(format!("fints.rah10.counter.{here_embedded}"), "7".into())
        .unwrap();
    assert_eq!(
        dst.get_setting(format!("fints.rah10.bank_keys.{here_embedded}"))
            .unwrap(),
        None
    );
    // The other login has no key file on this device.
    for part in ["private", "counter", "bank_keys"] {
        dst.set_setting(format!("fints.rah10.{part}.{here_legacy}"), String::new())
            .unwrap();
    }

    assert!(
        !dst.legacy_rah10_confirmation_message(path(&backup), PASSWORD.into())
            .unwrap()
            .is_empty()
    );
    let notice = dst
        .restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    assert!(notice.is_empty());
    let get = |k: String| dst.get_setting(k).unwrap();
    // The complete destination bundle wins, including the absence of a
    // separate bank_keys row that would override the embedded bank keys.
    assert_eq!(
        get(format!("fints.rah10.private.{there_embedded}")).as_deref(),
        Some("device-key-max")
    );
    assert_eq!(
        get(format!("fints.rah10.counter.{there_embedded}")).as_deref(),
        Some("7")
    );
    assert_eq!(get(format!("fints.rah10.bank_keys.{there_embedded}")), None);
    // The login without a key file here gets the whole legacy bundle.
    for (part, value) in [
        ("private", "key-legacy-erika"),
        ("counter", "500"),
        ("bank_keys", "bank-legacy-erika"),
    ] {
        assert_eq!(
            get(format!("fints.rah10.{part}.{there_legacy}")).as_deref(),
            Some(value),
            "{part}"
        );
    }
    for id in [here_embedded, here_legacy] {
        assert_eq!(get(format!("fints.rah10.private.{id}")), None);
    }
}

/// A legacy backup with two live logins under one identity key must not displace
/// this device's RAH-10 key file (CodeRabbit #3907 Major).
#[test]
fn restore_with_duplicate_backup_logins_keeps_destination_rah10_bundle() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there_a = add_rah10_login(&src, "28040000", "max", "1");
    let there_b = add_rah10_login(&src, "28040000", "max", "2");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for id in [there_a, there_b] {
            for (part, value) in [
                ("private", format!("key-legacy-{id}")),
                ("counter", "42".to_string()),
                ("bank_keys", format!("bank-legacy-{id}")),
            ] {
                c.execute(
                    "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, 0)",
                    rusqlite::params![format!("fints.rah10.{part}.{id}"), value],
                )
                .unwrap();
            }
        }
    }

    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here = add_rah10_login(&dst, "28040000", "max", "9");
    dst.set_setting(
        format!("fints.rah10.private.{here}"),
        "device-key-max".into(),
    )
    .unwrap();
    assert_eq!(
        dst.get_setting(format!("fints.rah10.bank_keys.{here}"))
            .unwrap(),
        None
    );

    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    let get = |k: String| dst.get_setting(k).unwrap();
    let first = there_a.min(there_b);
    assert_eq!(
        get(format!("fints.rah10.private.{first}")).as_deref(),
        Some("device-key-max")
    );
    assert_eq!(
        get(format!("fints.rah10.counter.{first}")).as_deref(),
        Some("9")
    );
    assert_eq!(get(format!("fints.rah10.bank_keys.{first}")), None);
    // The duplicate backup login must not receive a legacy bundle either: it
    // shares the destination's login identity.
    assert_eq!(
        get(format!("fints.rah10.private.{}", there_a.max(there_b))).unwrap_or_default(),
        ""
    );
}

/// Partial destination state (counter without private key) owns the bundle too,
/// so restore never pairs a legacy key file with a foreign counter (CodeRabbit #3907 Minor).
#[test]
fn counter_only_destination_state_does_not_mix_in_a_legacy_key() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there = add_rah10_login(&src, "28040000", "max", "42");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for (part, value) in [
            ("private", "key-legacy-max"),
            ("counter", "42"),
            ("bank_keys", "bank-legacy-max"),
        ] {
            c.execute(
                "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, 0)",
                rusqlite::params![format!("fints.rah10.{part}.{there}"), value],
            )
            .unwrap();
        }
    }

    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here = add_rah10_login(&dst, "28040000", "max", "7");
    for part in ["private", "bank_keys"] {
        dst.set_setting(format!("fints.rah10.{part}.{here}"), String::new())
            .unwrap();
    }

    let notice = dst
        .restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    assert!(
        !notice.is_empty(),
        "partial destination state must still return the re-setup notice"
    );
    let get = |k: String| dst.get_setting(k).unwrap();
    assert_eq!(
        get(format!("fints.rah10.counter.{there}")).as_deref(),
        Some("7")
    );
    assert_eq!(
        get(format!("fints.rah10.private.{there}")).unwrap_or_default(),
        ""
    );
    assert_eq!(
        get(format!("fints.rah10.bank_keys.{there}")).unwrap_or_default(),
        ""
    );
}

/// Restoring a legacy backup with the same key file must not roll the counter
/// back to an older value (CodeRabbit #3907 Minor).
#[test]
fn same_keyfile_keeps_the_higher_counter_on_legacy_restore() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there = add_rah10_login(&src, "28040000", "max", "500");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for (part, value) in [("private", "shared-key"), ("counter", "500")] {
            c.execute(
                "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, 0)",
                rusqlite::params![format!("fints.rah10.{part}.{there}"), value],
            )
            .unwrap();
        }
    }

    for (device_counter, expected) in [("100", "500"), ("900", "900")] {
        let (dst, _) = filled(2);
        dst.set_setting("fints.product_id".into(), "TEST".into())
            .unwrap();
        for n in 1..=3 {
            add_login(&dst, &format!("9999999{n}"), "filler");
        }
        let here = add_rah10_login(&dst, "28040000", "max", device_counter);
        dst.set_setting(format!("fints.rah10.private.{here}"), "shared-key".into())
            .unwrap();
        dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
        assert_eq!(
            dst.get_setting(format!("fints.rah10.counter.{there}"))
                .unwrap()
                .as_deref(),
            Some(expected),
            "device counter {device_counter}"
        );
    }
}

/// A case-only login difference is the same login for counter matching too:
/// the backup's higher counter must survive instead of being ignored.
#[test]
fn same_keyfile_keeps_the_higher_counter_across_case_variant_logins() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there = add_rah10_login(&src, "28040000", "max", "500");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for (part, value) in [("private", "shared-key"), ("counter", "500")] {
            c.execute(
                "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, 0)",
                rusqlite::params![format!("fints.rah10.{part}.{there}"), value],
            )
            .unwrap();
        }
    }

    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here = add_rah10_login(&dst, "28040000", "Max", "100");
    dst.set_setting(format!("fints.rah10.private.{here}"), "shared-key".into())
        .unwrap();

    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert_eq!(
        dst.get_setting(format!("fints.rah10.counter.{there}"))
            .unwrap()
            .as_deref(),
        Some("500"),
        "the backup's higher counter must survive case-variant login mapping"
    );
}

/// The matching key file can sit under a different backup login of the same
/// identity when that identity is duplicated (CodeRabbit #3907 Minor).
#[test]
fn same_keyfile_counter_across_duplicate_backup_logins() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there_a = add_rah10_login(&src, "28040000", "max", "42");
    let there_b = add_rah10_login(&src, "28040000", "max", "500");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        for (id, private, counter) in [(there_a, "key-a", "42"), (there_b, "device-key-b", "500")] {
            for (part, value) in [("private", private), ("counter", counter)] {
                c.execute(
                    "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, 0)",
                    rusqlite::params![format!("fints.rah10.{part}.{id}"), value],
                )
                .unwrap();
            }
        }
    }

    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here = add_rah10_login(&dst, "28040000", "max", "100");
    dst.set_setting(format!("fints.rah10.private.{here}"), "device-key-b".into())
        .unwrap();

    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    let target = there_a.min(there_b);
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{target}"))
            .unwrap()
            .as_deref(),
        Some("device-key-b")
    );
    assert_eq!(
        dst.get_setting(format!("fints.rah10.counter.{target}"))
            .unwrap()
            .as_deref(),
        Some("500")
    );
}

/// Two live destination logins with the same identity must not silently collide
/// on one backup target during restore (CodeRabbit #3907 Minor).
#[test]
fn restore_rejects_two_destination_logins_mapping_to_one_target() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    add_rah10_login(&src, "28040000", "max", "1");
    add_rah10_login(&src, "28040000", "max", "2");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here_a = add_rah10_login(&dst, "28040000", "max", "7");
    let here_b = add_rah10_login(&dst, "28040000", "max", "8");
    dst.set_setting(format!("fints.rah10.private.{here_a}"), "key-a".into())
        .unwrap();
    dst.set_setting(format!("fints.rah10.private.{here_b}"), "key-b".into())
        .unwrap();

    let err = dst
        .restore_backup(path(&backup), PASSWORD.into())
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::InvalidInput { message } if message.contains("denselben Zugang der Sicherung")),
        "{err:?}"
    );
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{here_a}"))
            .unwrap()
            .as_deref(),
        Some("key-a")
    );
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{here_b}"))
            .unwrap()
            .as_deref(),
        Some("key-b")
    );
}

/// A counter reservation made while `restore_via` is in flight must not be
/// rolled back by the restored pages (CodeRabbit: restore_via race).
#[test]
fn reservation_during_restore_is_preserved() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there = add_rah10_login(&src, "28040000", "erika", "1");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let dst = Vault::open(path(&temp_path("dest")), vec![2; 32]).unwrap();
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    // Align the row ids so the concurrent reservation lands on the same login
    // key that the restored backup uses.
    let existing: i64 = dst
        .db()
        .unwrap()
        .query_row("SELECT count(*) FROM bank_connections", [], |r| r.get(0))
        .unwrap();
    for n in existing..(there - 1) {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here = add_rah10_login(&dst, "28040000", "erika", "1");
    assert_eq!(here, there);

    let (tx, rx) = mpsc::channel();
    let (stage_tx, stage_rx) = mpsc::channel();
    let (at_lock_tx, at_lock_rx) = mpsc::channel();
    let (reserved_tx, reserved_rx) = mpsc::channel();
    let sync_dst = dst.clone();
    let target = dst.file_path();
    let hook_target = target.clone();
    *super::RESTORE_LOCK_HOOK.lock().unwrap() = Some(Box::new(move |p| {
        if p != target {
            return;
        }
        let done = tx.clone();
        let stage = stage_tx.clone();
        let at_lock = at_lock_tx.clone();
        let reserved = reserved_tx.clone();
        let db_target = hook_target.clone();
        *crate::vault::DB_LOCK_HOOK.lock().unwrap() = Some(Box::new(move |p| {
            if p == db_target {
                let _ = at_lock.send(());
            }
        }));
        let sync_dst = sync_dst.clone();
        std::thread::spawn(move || {
            // Establish which side wins the race instead of sleeping: a failed
            // try_lock proves the restore holds the vault connection, so the
            // begin_sync below must block on acquiring it. If the lock is free,
            // the reservation completes before the restore overwrites it.
            let blocked = matches!(
                sync_dst.conn.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            );
            let _ = stage.send(blocked);
            let res = sync_dst.begin_sync(here, "pw".into(), true);
            if !blocked {
                let _ = reserved.send(());
            }
            let _ = done.send(res);
        });
        // Release the hook only once the concurrent thread has reached the
        // lock acquisition with the restore connection held (or has finished
        // its reservation in the unlocked case), never on a fixed sleep.
        match stage_rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            true => {
                at_lock_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            false => {
                reserved_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            }
        }
    }));
    let res = dst.restore_backup(path(&backup), PASSWORD.into());
    *super::RESTORE_LOCK_HOOK.lock().unwrap() = None;
    *crate::vault::DB_LOCK_HOOK.lock().unwrap() = None;
    res.unwrap();
    rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();

    assert_eq!(
        dst.get_setting(format!("fints.rah10.counter.{there}"))
            .unwrap()
            .as_deref(),
        Some("10001"),
        "a reservation made during restore must survive it"
    );
}

/// A failed copy (full disk, drive gone) must not cost the backup that was there.
#[test]
fn a_failed_copy_keeps_the_earlier_backup() {
    let dir = crate::test_support::TempDir::new("backup-kept");
    let dest = dir.join("Sicherung.girocrab");
    std::fs::write(&dest, b"earlier").unwrap();
    // no source, and one that opens but cannot be read
    let unreadable = crate::test_support::TempDir::new("backup-unreadable");
    for from in [dir.join("missing"), unreadable.join(".")] {
        let from = from.display().to_string();
        assert!(super::copy_private(&from, &dest.display().to_string()).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"earlier");
    }
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn a_new_backup_replaces_the_earlier_one_and_leaves_nothing_else() {
    let dir = crate::test_support::TempDir::new("backup-replaced");
    let vaults = crate::test_support::TempDir::new("backup-replaced-vault");
    let path = vaults.join("v.girocrab").display().to_string();
    let v = Vault::open(path, vec![7; 32]).unwrap();
    let dest = dir.join("Sicherung.girocrab");
    std::fs::write(&dest, b"earlier").unwrap();
    // left over from whatever had the file open
    std::fs::write(dir.join("Sicherung.girocrab-journal"), b"old").unwrap();
    let backup = dest.display().to_string();
    v.write_backup(backup.clone(), "password-123".into())
        .unwrap();
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        1
    );
    v.restore_backup(backup, "password-123".into()).unwrap();
}

/// The chosen file may be writable in a folder that takes no new one.
#[cfg(unix)]
#[test]
fn a_file_in_a_folder_without_write_access_is_overwritten() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = crate::test_support::TempDir::new("backup-readonly");
    let folder = dir.join("ordner");
    std::fs::create_dir(&folder).unwrap();
    let (from, dest) = (dir.join("new"), folder.join("Sicherung.girocrab"));
    std::fs::write(&from, b"new").unwrap();
    std::fs::write(&dest, b"earlier").unwrap();
    let mode = |path: &Path, m| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(m)).unwrap();
    };
    mode(&dest, 0o644);
    let before = std::fs::metadata(&dest).unwrap().ino();
    mode(&folder, 0o500);
    let refused = std::fs::write(folder.join("probe"), b"").is_err();
    let res = super::copy_private(&from.display().to_string(), &dest.display().to_string());
    mode(&folder, 0o700);
    res.unwrap();
    let after = std::fs::metadata(&dest).unwrap();
    // root may write everywhere: the file is replaced then
    assert_eq!(after.ino() == before, refused);
    assert_eq!(after.mode() & 0o777, 0o600);
    assert_eq!(std::fs::read(&dest).unwrap(), b"new");
}

#[test]
fn a_backup_may_have_the_longest_name_the_file_system_takes() {
    let dir = crate::test_support::TempDir::new("backup-long-name");
    let (from, dest) = (dir.join("new"), dir.join(&"x".repeat(250)));
    std::fs::write(&from, b"new").unwrap();
    super::copy_private(&from.display().to_string(), &dest.display().to_string()).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"new");
}

// #4049: the backup is brought up to date before it replaces anything

/// The backup at `file` as an older app wrote it, with a row its migration refuses.
fn make_unmigratable(file: &Path) {
    let c = Connection::open(file).unwrap();
    c.pragma_update(None, "key", PASSWORD).unwrap();
    c.execute_batch(&format!(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO accounts(group_id, name) VALUES (999, 'Waise');
         PRAGMA user_version = {};",
        SCHEMA_VERSION - 1
    ))
    .unwrap();
}

fn account_names(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut stmt = db.prepare("SELECT name FROM accounts ORDER BY id").unwrap();
    let names = stmt.query_map([], |r| r.get(0)).unwrap();
    names.collect::<Result<_, _>>().unwrap()
}

#[test]
fn a_backup_that_cannot_be_migrated_leaves_the_vault_as_it_was() {
    let src = Vault::open(path(&temp_path("src")), vec![1; 32]).unwrap();
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    make_unmigratable(&backup);

    let (dst, dst_path) = filled(2);
    dst.create_tag("Urlaub".into(), String::new()).unwrap();
    let before = (account_names(&dst), bookings(&dst));
    assert!(before.1 > 0);
    dst.restore_backup(path(&backup), PASSWORD.into())
        .unwrap_err();
    assert_eq!((account_names(&dst), bookings(&dst)), before);

    // on the disk too: the app starts with the same data
    drop(dst);
    let dst = Vault::open(path(&dst_path), vec![2; 32]).unwrap();
    assert_eq!((account_names(&dst), bookings(&dst)), before);
    assert!(dst.list_tags().unwrap().iter().any(|t| t.name == "Urlaub"));
    assert!(!Path::new(&working_copy(&dst_path, "restore")).exists());
}

#[test]
fn a_replacement_that_breaks_off_leaves_the_vault_as_it_was() {
    let (src, _) = filled(1);
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let dst_path = temp_path("dest");
    let dst = Vault::open(path(&dst_path), vec![2; 32]).unwrap();
    dst.create_tag("Urlaub".into(), String::new()).unwrap();
    // no room for the larger backup, like a full disk
    dst.db()
        .unwrap()
        .query_row("PRAGMA max_page_count = 1", [], |_| Ok(()))
        .unwrap();
    let before = dst.change_count();
    dst.restore_backup(path(&backup), "falsches-passwort".into())
        .unwrap_err();
    assert_eq!(dst.change_count(), before);
    dst.restore_backup(path(&backup), PASSWORD.into())
        .unwrap_err();
    assert_eq!(dst.account_count().unwrap(), 0);
    // nothing for automatic sync to publish
    assert_eq!(dst.change_count(), before);

    drop(dst);
    let dst = Vault::open(path(&dst_path), vec![2; 32]).unwrap();
    assert_eq!(dst.account_count().unwrap(), 0);
    assert_eq!(dst.list_tags().unwrap()[0].name, "Urlaub");
}

/// Nothing invalidates the lists kept in memory then: the copy must be rolled back in full,
/// also the pages it already wrote to the file.
#[test]
fn what_is_kept_in_memory_stays_right_after_a_broken_off_replacement() {
    let (src, _) = filled(1);
    let big = "INSERT INTO booking_documents(pdf_bytes) VALUES (randomblob(4000000))";
    src.db().unwrap().execute(big, []).unwrap();
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let (dst, dst_path) = filled(2);
    let read = |dst: &Vault| {
        let recipients = dst.list_known_recipients(String::new()).unwrap();
        (account_names(dst), bookings(dst), recipients.len())
    };
    {
        // room for some pages more than the vault has, and hardly any in memory
        let db = dst.db().unwrap();
        db.execute_batch("PRAGMA cache_size = 5; UPDATE accounts SET name = 'Eigenes'")
            .unwrap();
        let pages: i64 = db.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
        db.query_row(
            &format!("PRAGMA max_page_count = {}", pages + 20),
            [],
            |_| Ok(()),
        )
        .unwrap();
    }
    let before = read(&dst);
    let kept = dst.recipients.current().unwrap();
    dst.restore_backup(path(&backup), PASSWORD.into())
        .unwrap_err();
    assert_eq!(read(&dst), before);
    assert!(Arc::ptr_eq(&kept, &dst.recipients.current().unwrap()));

    // and so does the file
    drop(dst);
    let dst = Vault::open(path(&dst_path), vec![2; 32]).unwrap();
    assert_eq!(read(&dst), before);
}

#[test]
fn a_backup_of_an_older_app_is_migrated_and_counts_as_a_change() {
    let old = temp_path("old");
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/vault-v37.girocrab"
        ),
        &old,
    )
    .unwrap();
    let backup = temp_path("bak");
    let c = Connection::open(&old).unwrap();
    Vault::apply_key(&c, &[0x47; 32]).unwrap();
    c.execute(
        "ATTACH DATABASE ?1 AS bak KEY ?2",
        [&path(&backup), PASSWORD],
    )
    .unwrap();
    Vault::export_at_once(&c, "SELECT sqlcipher_export('bak')").unwrap();
    c.execute_batch("PRAGMA bak.user_version = 37; DETACH DATABASE bak")
        .unwrap();
    let count = |table: &str| -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        c.query_row(&sql, [], |r| r.get(0)).unwrap()
    };

    let (dst, dst_path) = filled(2);
    let before = dst.change_count();
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    // the app notices the replaced data and hands it to the other devices
    assert!(dst.change_count() > before);
    let check = |v: &Vault| {
        assert_eq!(v.account_count().unwrap() as i64, count("accounts"));
        assert_eq!(bookings(v), count("transactions"));
        let db = v.db().unwrap();
        let pragma = |name: &str| -> String {
            db.query_row(
                &format!("SELECT CAST({name} AS TEXT) FROM pragma_{name}"),
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(pragma("user_version"), SCHEMA_VERSION.to_string());
        assert_eq!(pragma("journal_mode"), "wal");
        assert_eq!(pragma("foreign_keys"), "1");
    };
    check(&dst);
    drop(dst);
    check(&Vault::open(path(&dst_path), vec![2; 32]).unwrap());
}

#[test]
fn restore_keeps_this_devices_customer_id_over_a_legacy_backup() {
    let (src, _) = filled(1);
    let backup = temp_path("bak-customer-id");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        c.execute(
            "INSERT INTO settings(key, value, is_secret) VALUES ('fints.customer_id.1', 'stale-customer', 1)",
            [],
        )
        .unwrap();
    }
    let (dst, _) = filled(2);
    dst.set_setting("fints.customer_id.1".into(), "live-customer".into())
        .unwrap();
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert_eq!(
        dst.get_setting("fints.customer_id.1".into())
            .unwrap()
            .as_deref(),
        Some("live-customer")
    );
}

#[test]
fn restore_rejects_two_folded_logins_with_two_tan_functions() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    add_rah10_login(&src, "28040000", "max", "1");
    add_rah10_login(&src, "28040000", "max", "2");
    let backup = temp_path("bak-tan-collision");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here_a = add_rah10_login(&dst, "28040000", "max", "7");
    let here_b = add_rah10_login(&dst, "28040000", "max", "8");
    dst.set_setting(format!("fints.tan_function.{here_a}"), "912".into())
        .unwrap();
    dst.set_setting(format!("fints.tan_function.{here_b}"), "913".into())
        .unwrap();
    let err = dst
        .restore_backup(path(&backup), PASSWORD.into())
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::InvalidInput { message } if message.contains("denselben Zugang der Sicherung")),
        "{err:?}"
    );
}

#[test]
fn paypal_credentials_are_device_local_and_never_copied_by_a_backup() {
    let (src, _) = filled(1);
    for field in crate::vault::paypal_logins::KEYS {
        src.set_setting(
            crate::vault::paypal_logins::own_key(field, 1),
            "secret".into(),
        )
        .unwrap();
        src.set_setting(field.into(), "global-secret".into())
            .unwrap();
    }
    let backup = temp_path("bak-paypal");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    for field in crate::vault::paypal_logins::KEYS {
        assert!(
            !backup_settings(&backup).contains_key(&crate::vault::paypal_logins::own_key(field, 1))
        );
        assert!(!backup_settings(&backup).contains_key(field));
    }
    // A legacy backup still carrying per-login PayPal secrets must not overwrite
    // or duplicate this device's own PayPal login credentials.
    {
        let c = Connection::open(&backup).unwrap();
        c.pragma_update(None, "key", PASSWORD).unwrap();
        c.execute(
            "INSERT INTO settings(key, value, is_secret) VALUES ('paypal.api_password.conn.1', 'stale', 1)",
            [],
        )
        .unwrap();
    }
    let (dst, _) = filled(2);
    dst.set_setting("paypal.api_password.conn.2".into(), "live".into())
        .unwrap();
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    assert_eq!(
        dst.get_setting("paypal.api_password.conn.2".into())
            .unwrap()
            .as_deref(),
        Some("live")
    );
    assert_eq!(
        dst.get_setting("paypal.api_password.conn.1".into())
            .unwrap(),
        None
    );
}

#[test]
fn restored_paypal_login_does_not_inherit_the_devices_global_credentials() {
    let (src, _) = filled(1);
    add_paypal_login(&src, "local@example.com");
    add_paypal_login(&src, "other@example.com");
    let backup = temp_path("bak-paypal-scope");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let (dst, _) = filled(2);
    add_paypal_login(&dst, "local@example.com");
    for field in crate::vault::paypal_logins::KEYS {
        dst.set_setting(field.into(), format!("device-{field}"))
            .unwrap();
    }
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
    let (local, other): (i64, i64) = {
        let db = dst.db().unwrap();
        let id = |login: &str| -> i64 {
            db.query_row(
                "SELECT id FROM bank_connections
                 WHERE connector = 'paypal' AND login_name = ?1 AND deleted_ms IS NULL",
                [login],
                |r| r.get(0),
            )
            .unwrap()
        };
        (id("local@example.com"), id("other@example.com"))
    };
    assert_eq!(dst.get_setting("paypal.client_id".into()).unwrap(), None);
    for field in crate::vault::paypal_logins::KEYS {
        let expected = format!("device-{field}");
        assert_eq!(
            dst.get_setting(crate::vault::paypal_logins::own_key(field, local))
                .unwrap()
                .as_deref(),
            Some(expected.as_str()),
            "{field} for the local login"
        );
        assert_eq!(
            dst.get_setting(crate::vault::paypal_logins::own_key(field, other))
                .unwrap(),
            None,
            "{field} for the other restored login"
        );
    }
}

#[test]
fn restore_allows_empty_folded_login_keys() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    add_login(&src, "28040000", "max");
    add_login(&src, "28040000", "max");
    let backup = temp_path("bak-empty-folded");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here_a = add_login(&dst, "28040000", "max");
    let here_b = add_login(&dst, "28040000", "max");
    dst.set_setting(format!("fints.tan_function.{here_a}"), "912".into())
        .unwrap();
    store_empty(&dst, &format!("fints.tan_function.{here_b}"));
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
}

/// A setting that is stored but empty, as an older app left it: `set_setting` deletes the row.
fn store_empty(v: &Vault, key: &str) {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO settings(key, value, is_secret) VALUES (?1, '', 0)
         ON CONFLICT(key) DO UPDATE SET value = ''",
        [key],
    )
    .unwrap();
    let stored: String = db
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(stored, "", "{key}");
}

fn store_empty_rah10_rows(v: &Vault, id: i64) {
    for part in ["private", "counter", "bank_keys"] {
        store_empty(v, &format!("fints.rah10.{part}.{id}"));
    }
}

/// Synthetic (non-functional) RAH-10 settings injected into a legacy backup
/// file, as an older app would have written them. No real key material.
fn inject_legacy_rah10(backup: &Path, entries: &[(i64, &str, &str, &str)]) {
    let c = Connection::open(backup).unwrap();
    c.pragma_update(None, "key", PASSWORD).unwrap();
    for (id, private, counter, bank_keys) in entries {
        for (part, value, secret) in [
            ("private", *private, 1),
            ("counter", *counter, 0),
            ("bank_keys", *bank_keys, 0),
        ] {
            c.execute(
                "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, ?3)",
                rusqlite::params![format!("fints.rah10.{part}.{id}"), value, secret],
            )
            .unwrap();
        }
    }
}

/// A legacy backup with one live RAH-10 login and a destination that already
/// has the same bank connection but only empty RAH-10 rows (no local key).
/// Returns `(backup path, backup login id, destination vault, destination login id)`.
fn legacy_backup_and_keyless_destination(private: &str) -> (PathBuf, i64, Arc<Vault>, i64) {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "LEGACY".into())
        .unwrap();
    let there = add_rah10_login(&src, "28040000", "erika", "42");
    let backup = temp_path("legacy-rah10");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    inject_legacy_rah10(&backup, &[(there, private, "42", "SYNTHETIC-BANK-ERIKA")]);

    let (dst, _) = filled(2);
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here = add_rah10_login(&dst, "28040000", "erika", "8");
    assert_ne!(here, there);
    store_empty_rah10_rows(&dst, here);
    (backup, there, dst, here)
}

/// GCI-FD-2: after explicit confirmation, a complete legacy RAH-10 bundle is
/// adopted for one unambiguously matching live bank connection.
#[test]
fn confirmed_adoption_of_an_unambiguous_legacy_rah10_key() {
    let (backup, there, dst, _) =
        legacy_backup_and_keyless_destination("SYNTHETIC-LEGACY-KEY-ERIKA");
    let prompt = dst
        .legacy_rah10_confirmation_message(path(&backup), PASSWORD.into())
        .unwrap();
    assert!(prompt.contains("RAH-10"), "{prompt}");
    assert!(
        crate::i18n::with_language(crate::i18n::Lang::En, || {
            crate::i18n::tr(super::LEGACY_RAH10_CONFIRM_PROMPT)
        })
        .contains("device-bound RAH-10 keys")
    );

    let notice = dst
        .restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    assert!(notice.is_empty(), "{notice}");
    let get = |k: String| dst.get_setting(k).unwrap();
    for (part, value) in [
        ("private", "SYNTHETIC-LEGACY-KEY-ERIKA"),
        ("counter", "42"),
        ("bank_keys", "SYNTHETIC-BANK-ERIKA"),
    ] {
        assert_eq!(
            get(format!("fints.rah10.{part}.{there}")).as_deref(),
            Some(value),
            "{part}"
        );
    }
    assert_eq!(get("fints.product_id".into()).as_deref(), Some("LEGACY"));
    assert!(bookings(&dst) > 0);
    drop(dst.clone().begin_sync(there, "pw".into(), true).unwrap());
    assert_eq!(
        get(format!("fints.rah10.counter.{there}")).as_deref(),
        Some("10042")
    );
    let fresh = temp_path("fresh-after-confirmed");
    dst.write_backup(path(&fresh), PASSWORD.into()).unwrap();
    assert!(
        backup_settings(&fresh)
            .keys()
            .all(|k| !k.starts_with("fints.rah10."))
    );
}

/// The same where this device has no rows at all for the login.
#[test]
fn confirmed_adoption_without_any_local_rows() {
    let (backup, there, dst, here) =
        legacy_backup_and_keyless_destination("SYNTHETIC-LEGACY-KEY-ERIKA");
    dst.db()
        .unwrap()
        .execute("DELETE FROM settings WHERE key LIKE 'fints.rah10.%'", [])
        .unwrap();
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{here}"))
            .unwrap(),
        None
    );
    dst.restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{there}"))
            .unwrap()
            .as_deref(),
        Some("SYNTHETIC-LEGACY-KEY-ERIKA")
    );
}

/// GCI-FD-2: rejecting adoption still restores all other data and returns a
/// localized notice about a possibly required re-setup.
#[test]
fn rejected_adoption_restores_the_remaining_data_with_a_resetup_notice() {
    let (backup, there, dst, _) =
        legacy_backup_and_keyless_destination("SYNTHETIC-LEGACY-KEY-ERIKA");
    let expected_notice = super::RESTORE_RAH10_RESETUP_NOTICE;
    assert!(expected_notice.contains("erneute Einrichtung"));
    assert!(
        crate::i18n::with_language(crate::i18n::Lang::En, || {
            crate::i18n::tr(super::RESTORE_RAH10_RESETUP_NOTICE)
        })
        .contains("set up again")
    );

    let notice = dst
        .restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), false)
        .unwrap();
    assert_eq!(notice, crate::i18n::tr(expected_notice));
    let get = |k: String| dst.get_setting(k).unwrap();
    for part in ["private", "counter", "bank_keys"] {
        assert_eq!(get(format!("fints.rah10.{part}.{there}")), None, "{part}");
    }
    assert_eq!(get("fints.product_id".into()).as_deref(), Some("LEGACY"));
    assert!(bookings(&dst) > 0);
}

/// GCI-FD-2: confirmed adoption never overwrites an existing local RAH-10 key.
#[test]
fn confirmed_adoption_never_overwrites_an_existing_local_key() {
    let (backup, there, dst, here) =
        legacy_backup_and_keyless_destination("SYNTHETIC-LEGACY-KEY-ERIKA");
    for (part, value) in [
        ("private", "SYNTHETIC-LOCAL-KEY-ERIKA"),
        ("counter", "9"),
        ("bank_keys", "SYNTHETIC-LOCAL-BANK-ERIKA"),
    ] {
        dst.set_setting(format!("fints.rah10.{part}.{here}"), value.into())
            .unwrap();
    }
    assert!(
        dst.legacy_rah10_confirmation_message(path(&backup), PASSWORD.into())
            .unwrap()
            .is_empty()
    );
    let notice = dst
        .restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    assert!(notice.is_empty(), "{notice}");
    for (part, value) in [
        ("private", "SYNTHETIC-LOCAL-KEY-ERIKA"),
        ("counter", "9"),
        ("bank_keys", "SYNTHETIC-LOCAL-BANK-ERIKA"),
    ] {
        assert_eq!(
            dst.get_setting(format!("fints.rah10.{part}.{there}"))
                .unwrap()
                .as_deref(),
            Some(value),
            "{part}"
        );
    }
}

/// GCI-FD-2: ambiguous legacy keys (several live backup logins sharing one bank
/// identity) are never adopted, even after confirmation.
#[test]
fn ambiguous_backup_logins_never_adopt_legacy_rah10_keys() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "LEGACY".into())
        .unwrap();
    let there_a = add_rah10_login(&src, "28040000", "max", "42");
    let there_b = add_rah10_login(&src, "28040000", "max", "43");
    let backup = temp_path("legacy-ambiguous-backup");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    inject_legacy_rah10(
        &backup,
        &[
            (there_a, "SYNTHETIC-KEY-A", "42", "SYNTHETIC-BANK-A"),
            (there_b, "SYNTHETIC-KEY-B", "43", "SYNTHETIC-BANK-B"),
        ],
    );

    let (dst, _) = filled(2);
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here = add_rah10_login(&dst, "28040000", "max", "8");
    store_empty_rah10_rows(&dst, here);
    assert!(
        dst.legacy_rah10_confirmation_message(path(&backup), PASSWORD.into())
            .unwrap()
            .is_empty()
    );
    let notice = dst
        .restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    assert!(notice.contains("erneute Einrichtung"), "{notice}");
    for id in [there_a, there_b] {
        assert_eq!(
            dst.get_setting(format!("fints.rah10.private.{id}"))
                .unwrap(),
            None
        );
    }
    assert_eq!(
        dst.get_setting("fints.product_id".into())
            .unwrap()
            .as_deref(),
        Some("LEGACY")
    );
    assert!(bookings(&dst) > 0);
}

/// GCI-FD-2: ambiguous destination logins also block adoption of a legacy key.
#[test]
fn case_only_duplicate_logins_block_legacy_rah10_adoption() {
    let identity = |login: &str| format!("fints:28040000:rah10|{login}|28040000");
    let here = vec![(1, identity("Max"))];
    let there = vec![(1, identity("max")), (2, identity("Max"))];
    let device = vec![(
        "fints.rah10.private.1".to_string(),
        "SYNTHETIC-LOCAL".to_string(),
        1,
    )];
    let legacy = vec![(
        "fints.rah10.private.1".to_string(),
        "SYNTHETIC-LEGACY".to_string(),
        1,
    )];
    let adoptable = super::legacy_rah10_adoption(&device, &here, &there, &legacy, true);
    assert!(
        !adoptable.contains(&1),
        "case-folded duplicate logins must not adopt a legacy bundle: {adoptable:?}"
    );
}

/// A login that differs only by case is the same login for RAH-10 mapping:
/// the local bundle must survive a restore instead of being dropped without a notice.
#[test]
fn case_variant_logins_keep_the_local_rah10_bundle() {
    let (src, _) = filled(1);
    src.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let there = add_rah10_login(&src, "28040000", "max", "42");
    let backup = temp_path("bak");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();

    let (dst, _) = filled(2);
    dst.set_setting("fints.product_id".into(), "TEST".into())
        .unwrap();
    let here = add_rah10_login(&dst, "28040000", "Max", "7");
    dst.set_setting(
        format!("fints.rah10.private.{here}"),
        "device-key-max".into(),
    )
    .unwrap();
    dst.set_setting(format!("fints.rah10.counter.{here}"), "9".into())
        .unwrap();
    dst.set_setting(
        format!("fints.rah10.bank_keys.{here}"),
        "device-bank-max".into(),
    )
    .unwrap();

    dst.restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    let get = |k: String| dst.get_setting(k).unwrap();
    for (part, value) in [
        ("private", "device-key-max"),
        ("counter", "9"),
        ("bank_keys", "device-bank-max"),
    ] {
        assert_eq!(
            get(format!("fints.rah10.{part}.{there}")).as_deref(),
            Some(value),
            "{part} must survive the case-variant login"
        );
    }
}

/// The backup holds the login in both spellings: this device's settings go to the one written
/// the same way, and the logins the restore then folds into one keep this device's key file.
#[test]
fn a_login_in_two_spellings_in_the_backup_keeps_this_devices_settings() {
    let (src, _) = filled(1);
    let lower = add_rah10_login(&src, "28040000", "max", "1");
    add_rah10_login(&src, "28040000", "Max", "2");
    let backup = temp_path("bak-spellings");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    inject_legacy_rah10(&backup, &[(lower, "key-backup", "1", "bank-backup")]);

    let (dst, _) = filled(2);
    for n in 1..=3 {
        add_login(&dst, &format!("9999999{n}"), "filler");
    }
    let here = add_rah10_login(&dst, "28040000", "Max", "7");
    set_login_secrets(&dst, here, "here");
    dst.restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    for (part, value) in [
        ("fints.rah10.private", "key-here"),
        ("fints.rah10.counter", "counter-here"),
        ("fints.rah10.bank_keys", "bank-here"),
        ("fints.tan_medium", "medium-here"),
        ("fints.tan_function", "tan-here"),
    ] {
        assert_eq!(
            dst.get_setting(format!("{part}.{lower}"))
                .unwrap()
                .as_deref(),
            Some(value),
            "{part}"
        );
    }
}

/// Both sides hold the login in two spellings, which the restore folds into one: two key files
/// cannot both stay, so nothing is replaced and this device keeps both with their counters.
#[test]
fn two_key_files_for_one_login_in_two_spellings_are_refused() {
    for (key_upper, key_lower) in [("key-a", "key-b"), ("key-a", "key-a")] {
        let (src, _) = filled(1);
        for login in ["Max", "max"] {
            add_rah10_login(&src, "28040000", login, "1");
        }
        let backup = temp_path("bak-two-keys");
        src.write_backup(path(&backup), PASSWORD.into()).unwrap();

        let (dst, _) = filled(2);
        for n in 1..=3 {
            add_login(&dst, &format!("9999999{n}"), "filler");
        }
        let logins =
            [("Max", key_upper, "100"), ("max", key_lower, "500")].map(|(login, key, counter)| {
                let id = add_rah10_login(&dst, "28040000", login, counter);
                dst.set_setting(format!("fints.rah10.private.{id}"), key.into())
                    .unwrap();
                (id, key, counter)
            });
        let err = dst
            .restore_backup(path(&backup), PASSWORD.into())
            .unwrap_err();
        assert!(
            matches!(&err, CoreError::InvalidInput { message } if message.contains("denselben Zugang der Sicherung")),
            "{err:?}"
        );
        for (id, key, counter) in logins {
            for (part, value) in [("private", key), ("counter", counter)] {
                assert_eq!(
                    dst.get_setting(format!("fints.rah10.{part}.{id}"))
                        .unwrap()
                        .as_deref(),
                    Some(value),
                    "{part} of {id}"
                );
            }
        }
    }
}

/// The same key file under both spellings in the backup: the one login that is left has this
/// device's key and the highest counter.
#[test]
fn a_key_file_under_two_spellings_keeps_the_highest_counter() {
    for counters in [["100", "500"], ["500", "100"]] {
        let (src, _) = filled(1);
        let ids = ["max", "Max"].map(|login| add_rah10_login(&src, "28040000", login, "1"));
        let backup = temp_path("bak-two-counters");
        src.write_backup(path(&backup), PASSWORD.into()).unwrap();
        inject_legacy_rah10(
            &backup,
            &[
                (ids[0], "key-same", counters[0], "bank-backup"),
                (ids[1], "key-same", counters[1], "bank-backup"),
            ],
        );

        let (dst, _) = filled(2);
        let here = add_rah10_login(&dst, "28040000", "Max", "7");
        dst.set_setting(format!("fints.rah10.private.{here}"), "key-same".into())
            .unwrap();
        dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
        for (part, value) in [("private", "key-same"), ("counter", "500")] {
            assert_eq!(
                dst.get_setting(format!("fints.rah10.{part}.{}", ids[0]))
                    .unwrap()
                    .as_deref(),
                Some(value),
                "{part}"
            );
        }
        assert_eq!(
            dst.get_setting(format!("fints.rah10.private.{}", ids[1]))
                .unwrap(),
            None
        );
    }
}

/// This device holds two spellings, the backup one of them: it gets the settings of the login
/// written the same way, never those of the other one.
#[test]
fn a_login_in_two_spellings_here_does_not_swap_their_settings() {
    for (first, second) in [("Max", "max"), ("max", "Max")] {
        let (src, _) = filled(1);
        let there = add_login(&src, "37050198", "max");
        let backup = temp_path("bak-spellings-here");
        src.write_backup(path(&backup), PASSWORD.into()).unwrap();

        let (dst, _) = filled(2);
        // one of the two has the row id the backup uses
        for login in [first, second] {
            let id = add_login(&dst, "37050198", login);
            dst.set_connection_pin(id, Some(format!("pin-{login}")))
                .unwrap();
        }
        dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();
        assert_eq!(
            dst.get_setting(format!("pin.conn.{there}"))
                .unwrap()
                .as_deref(),
            Some("pin-max"),
            "{first}, {second}"
        );
    }
}

#[test]
fn ambiguous_destination_logins_never_adopt_legacy_rah10_keys() {
    let (backup, there, dst, _) =
        legacy_backup_and_keyless_destination("SYNTHETIC-LEGACY-KEY-ERIKA");
    let here_b = add_rah10_login(&dst, "28040000", "erika", "9");
    store_empty_rah10_rows(&dst, here_b);
    assert!(
        dst.legacy_rah10_confirmation_message(path(&backup), PASSWORD.into())
            .unwrap()
            .is_empty()
    );
    let notice = dst
        .restore_backup_with_legacy_rah10_confirmation(path(&backup), PASSWORD.into(), true)
        .unwrap();
    assert!(notice.contains("erneute Einrichtung"), "{notice}");
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{there}"))
            .unwrap(),
        None
    );
    assert_eq!(
        dst.get_setting("fints.product_id".into())
            .unwrap()
            .as_deref(),
        Some("LEGACY")
    );
}

/// GCI-FD-2: newly written backups keep omitting every device-bound key.
#[test]
fn new_backups_contain_no_device_bound_keys() {
    let (src, _) = filled(1);
    let id = add_rah10_login(&src, "28040000", "erika", "42");
    for (part, value) in [
        ("private", "SYNTHETIC-LEGACY-KEY-ERIKA"),
        ("counter", "42"),
        ("bank_keys", "SYNTHETIC-BANK-ERIKA"),
    ] {
        src.set_setting(format!("fints.rah10.{part}.{id}"), value.into())
            .unwrap();
    }
    src.set_setting(format!("fints.tan_function.{id}"), "912".into())
        .unwrap();
    src.set_setting(
        format!("web.secret_cookies.{id}"),
        "SYNTHETIC-COOKIE".into(),
    )
    .unwrap();
    for field in crate::vault::paypal_logins::KEYS {
        src.set_setting(
            crate::vault::paypal_logins::own_key(field, id),
            "SYNTHETIC-PAYPAL".into(),
        )
        .unwrap();
    }
    let backup = temp_path("fresh-no-device-keys");
    src.write_backup(path(&backup), PASSWORD.into()).unwrap();
    let settings = backup_settings(&backup);
    for k in settings.keys() {
        assert!(!k.starts_with("fints.rah10."), "{k}");
        assert!(!k.starts_with("fints.tan_function."), "{k}");
        assert!(!k.starts_with("web.secret_cookies."), "{k}");
        assert!(!k.starts_with("paypal."), "{k}");
    }
    let (dst, _) = filled(2);
    assert!(
        dst.legacy_rah10_confirmation_message(path(&backup), PASSWORD.into())
            .unwrap()
            .is_empty()
    );
}
/// #3907 / #4225: the combined entry point replaces only when the previewed
/// state still matches, then adopts an unambiguous legacy RAH-10 bundle only
/// when the user confirmed it.
#[test]
fn confirmed_restore_matches_preview_and_adopts_confirmed_legacy_rah10() {
    let (backup, there, dst, _) = legacy_backup_and_keyless_destination("SYNTHETIC-CONFIRMED-KEY");
    let state = dst.restore_preview().unwrap().state;
    let outcome = dst
        .restore_confirmed_backup_with_legacy_rah10_confirmation(
            path(&backup),
            PASSWORD.into(),
            state,
            true,
        )
        .unwrap();
    assert!(outcome.replaced);
    assert!(outcome.notice.is_empty(), "{}", outcome.notice);
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{there}"))
            .unwrap()
            .as_deref(),
        Some("SYNTHETIC-CONFIRMED-KEY")
    );
    assert!(bookings(&dst) > 0);
}

/// The preview check still wins when the vault changed after the user saw it:
/// the confirmation flag must not bypass it or adopt anything.
#[test]
fn confirmed_restore_refuses_changed_state_before_legacy_rah10_adoption() {
    let (backup, there, dst, _) = legacy_backup_and_keyless_destination("SYNTHETIC-STALE-KEY");
    let stale = dst.restore_preview().unwrap().state;
    add_login(&dst, "99999998", "extra");
    let outcome = dst
        .restore_confirmed_backup_with_legacy_rah10_confirmation(
            path(&backup),
            PASSWORD.into(),
            stale,
            true,
        )
        .unwrap();
    assert!(!outcome.replaced);
    assert!(outcome.notice.is_empty());
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{there}"))
            .unwrap(),
        None
    );
}

/// A matching state with an explicit rejection of legacy keys still restores
/// the rest of the backup and returns the re-setup notice.
#[test]
fn confirmed_restore_honours_legacy_rah10_rejection_with_notice() {
    let (backup, there, dst, _) = legacy_backup_and_keyless_destination("SYNTHETIC-REJECTED-KEY");
    let state = dst.restore_preview().unwrap().state;
    let outcome = dst
        .restore_confirmed_backup_with_legacy_rah10_confirmation(
            path(&backup),
            PASSWORD.into(),
            state,
            false,
        )
        .unwrap();
    assert!(outcome.replaced);
    assert!(!outcome.notice.is_empty());
    assert_eq!(
        dst.get_setting(format!("fints.rah10.private.{there}"))
            .unwrap(),
        None
    );
    assert!(bookings(&dst) > 0);
}
