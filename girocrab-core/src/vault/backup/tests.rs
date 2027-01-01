use std::path::{Path, PathBuf};
use std::sync::Arc;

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

const DEVICE_AND_DATA: [(&str, &str); 5] = [
    ("fints.url.12345678", "https://evil.example/fints"),
    ("pin.conn.1", "backup-pin"),
    ("sync.psd2_auto_hours", "1"),
    ("fints.tan_medium.1", "Evil"),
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
        .chain(["pin.conn.7"])
        .filter(|k| stored.contains_key(*k))
        .collect();
    assert_eq!(keys, ["ui.note"]);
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
        for (k, v) in &DEVICE_AND_DATA[..4] {
            c.execute(
                "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, 0)",
                [k, v],
            )
            .unwrap();
        }
    }
    assert!(backup_settings(&backup).contains_key("pin.conn.1"));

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
    assert_eq!(get("pin.conn.1"), None);
    assert_eq!(get("fints.tan_medium.1"), None);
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

/// The backup numbers its logins itself: a stored PIN and TAN medium stay with
/// the login they were saved for, and a login the device does not know has none.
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
    for (id, pin) in [(same_here, "pin-max"), (gone_here, "pin-moni")] {
        dst.set_connection_pin(id, Some(pin.into())).unwrap();
        dst.set_setting(format!("pin.conn.{id}.login"), format!("user-{pin}"))
            .unwrap();
        dst.set_setting(format!("fints.tan_medium.{id}"), format!("medium-{pin}"))
            .unwrap();
    }
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();

    let get = |k: String| dst.get_setting(k).unwrap();
    assert_eq!(
        get(format!("pin.conn.{same_there}")).as_deref(),
        Some("pin-max")
    );
    assert_eq!(
        get(format!("pin.conn.{same_there}.login")).as_deref(),
        Some("user-pin-max")
    );
    assert_eq!(
        get(format!("fints.tan_medium.{same_there}")).as_deref(),
        Some("medium-pin-max")
    );
    assert!(dst.connection_status(same_there).unwrap().has_pin);
    assert!(!dst.connection_status(other_there).unwrap().has_pin);
    assert_eq!(get(format!("fints.tan_medium.{other_there}")), None);
    let db = dst.db().unwrap();
    let left: i64 = db
        .query_row(
            "SELECT count(*) FROM settings WHERE value LIKE '%pin-moni'",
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
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();

    let get = |k: String| dst.get_setting(k).unwrap();
    assert_eq!(get(format!("pin.conn.{there}")).as_deref(), Some("pin-max"));
    assert_eq!(get(format!("pin.conn.0{here}")), None);
    assert_eq!(get(format!("pin.conn.0{there}")), None);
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
    dst.set_setting(format!("fints.tan_medium.{second}"), "medium-second".into())
        .unwrap();
    dst.restore_backup(path(&backup), PASSWORD.into()).unwrap();

    let get = |k: String| dst.get_setting(k).unwrap();
    assert_eq!(
        get(format!("fints.tan_medium.{first}")).as_deref(),
        Some("medium-second")
    );
    assert_eq!(get(format!("fints.tan_medium.{second}")), None);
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
