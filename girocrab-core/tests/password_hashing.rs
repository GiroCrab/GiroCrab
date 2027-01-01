//! Passwords are turned into keys with the full number of rounds.
//!
//! Unit tests use fewer rounds (`test_support::fast_password_hashing`), so they would not notice
//! if a backup became weaker or a real database no longer opened. An integration test links the
//! library as the apps do.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use girocrab_core::error::CoreError;
use girocrab_core::vault::Vault;
use rusqlite::Connection;

const PASSWORD: &str = "Krabbe am Strand 7";
/// SQLCipher 4, also what the databases of other programs use.
const ROUNDS: u32 = 256_000;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir()
            .join("girocrab-tests")
            .join(format!("{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn vault(dir: &Dir, name: &str, key: u8) -> Arc<Vault> {
    Vault::open(dir.path(name), vec![key; 32]).unwrap()
}

/// Connection that turns `PASSWORD` into a key with exactly `rounds` rounds.
fn connect(path: impl AsRef<Path>, rounds: u32) -> Connection {
    let c = Connection::open(path).unwrap();
    c.execute_batch(&format!(
        "PRAGMA key = '{PASSWORD}'; PRAGMA kdf_iter = {rounds};"
    ))
    .unwrap();
    c
}

fn readable(c: &Connection) -> bool {
    c.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .is_ok()
}

#[test]
fn a_backup_uses_the_full_number_of_rounds_and_can_be_restored() {
    let dir = Dir::new("rounds-backup");
    let source = vault(&dir, "a.girocrab", 1);
    source.seed_demo_data().unwrap();
    let backup = dir.path("backup.girocrab");
    source
        .write_backup(backup.clone(), PASSWORD.into())
        .unwrap();

    assert!(readable(&connect(&backup, ROUNDS)));
    assert!(!readable(&connect(&backup, 1000)), "too few rounds");

    let other = vault(&dir, "b.girocrab", 2);
    let state = other.restore_preview().unwrap().state;
    let restore = |password: &str| {
        other.restore_confirmed_backup(backup.clone(), password.into(), state.clone())
    };
    assert!(restore("falsches Passwort").is_err());
    assert!(restore(PASSWORD).unwrap());
    assert_eq!(
        other.account_count().unwrap(),
        source.account_count().unwrap()
    );
}

#[test]
fn a_database_with_the_full_number_of_rounds_can_be_imported() {
    let dir = Dir::new("rounds-import");
    let path = dir.path("source.sqlite");
    connect(&path, ROUNDS)
        .execute_batch(
            "CREATE TABLE accounts (rowid INTEGER PRIMARY KEY, name TEXT, iban TEXT, currency TEXT, sort INTEGER);
             CREATE TABLE transactions (rowid INTEGER PRIMARY KEY, local_account_key INTEGER, amount REAL,
                 currency TEXT, timestamp INTEGER, booked INTEGER, name TEXT);
             CREATE TABLE categories (rowid INTEGER PRIMARY KEY, name TEXT, group_key INTEGER, sort INTEGER);
             INSERT INTO accounts VALUES (1, 'Girokonto', 'DE89370400440532013000', 'EUR', 1);
             INSERT INTO transactions VALUES (1, 1, -12.3, 'EUR', 1772798400, 1, 'Bäckerei');",
        )
        .unwrap();
    let v = vault(&dir, "v.girocrab", 1);

    let preview = v
        .preview_moneymoney_database(path.clone(), PASSWORD.into(), None)
        .unwrap();
    assert_eq!(preview.accounts.len(), 1);
    assert!(matches!(
        v.preview_moneymoney_database(path, "falsches Passwort".into(), None),
        Err(CoreError::Authentication { .. })
    ));
}
