use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::test_support::TempDir;

const PLENTY: u64 = u64::MAX;
const KEY: [u8; 32] = [7; 32];
const SIDECARS: [&str; 3] = ["", "-wal", STAGING_SUFFIX];

type Hook = Box<dyn FnMut(&str)>;
thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

/// Runs what the test wants to happen at this point of the work.
pub(super) fn at_stage(stage: &str) {
    HOOK.with_borrow_mut(|hook| hook.iter_mut().for_each(|hook| hook(stage)));
}

fn on_stage(hook: impl FnMut(&str) + 'static) {
    HOOK.set(Some(Box::new(hook)));
}

fn open(path: &Path) -> Arc<Vault> {
    Vault::open(path.to_str().unwrap().into(), KEY.to_vec()).unwrap()
}

/// A connection that knows nothing of the app's file lock.
fn open_as_other_program(path: &Path) -> Connection {
    let other = Connection::open(path).unwrap();
    Vault::apply_key(&other, &KEY).unwrap();
    other
}

/// Demo data and 1 MB receipts, of which `deleted` were deleted again.
fn vault_with_deleted(dir: &TempDir, deleted: i64) -> (Arc<Vault>, std::path::PathBuf) {
    let path = dir.join("v.girocrab");
    open(&path).seed_demo_data().unwrap();
    let v = open(&path); // again: opening repairs a few demo rows
    {
        let db = v.db().unwrap();
        for i in 0..deleted + 2 {
            db.execute(
                "INSERT INTO booking_documents(title, pdf_bytes) VALUES (?1, randomblob(1000000))",
                [format!("Beleg {i}")],
            )
            .unwrap();
        }
        db.execute(
            "DELETE FROM booking_documents WHERE id IN
             (SELECT id FROM booking_documents WHERE title LIKE 'Beleg %' ORDER BY id LIMIT ?1)",
            [deleted],
        )
        .unwrap();
    }
    v.checkpoint().unwrap();
    (v, path)
}

/// Files beside the closed vault, but for its lock file, which stays on Windows.
fn leftovers(path: &Path) -> Vec<std::path::PathBuf> {
    let lock = Vault::lock_path(path);
    let files = std::fs::read_dir(path.parent().unwrap()).unwrap();
    files
        .map(|f| f.unwrap().path())
        .filter(|f| f.file_name() != path.file_name() && f.file_name() != lock.file_name())
        .collect()
}

/// The working copy beside the vault at `path`.
fn staging_of(path: &Path) -> std::path::PathBuf {
    format!("{}{STAGING_SUFFIX}", path.display()).into()
}

fn size(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

/// Schema, versions and every row of every table, row ids included.
fn contents(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let rows = |sql: &str| -> Vec<String> {
        let mut stmt = db.prepare(sql).unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        let mut out = Vec::new();
        while let Some(r) = rows.next().unwrap() {
            let row: Vec<rusqlite::types::Value> =
                (0..columns).map(|i| r.get(i).unwrap()).collect();
            let mut hash = std::hash::DefaultHasher::new();
            format!("{row:?}").hash(&mut hash);
            out.push(hash.finish().to_string());
        }
        out
    };
    let mut out = rows("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name");
    out.extend(rows("SELECT * FROM pragma_user_version, pragma_page_size"));
    let tables: Vec<(String, bool)> = db
        .prepare("SELECT name, wr FROM pragma_table_list WHERE schema = 'main' AND type = 'table' AND name != 'sqlite_schema' ORDER BY name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(tables.len() > 30);
    for (table, without_rowid) in tables {
        let rowid = if without_rowid { "" } else { "rowid, " };
        let hashes = rows(&format!("SELECT {rowid}* FROM \"{table}\"")).join(" ");
        out.push(format!("{table}: {hashes}"));
    }
    out
}

fn assert_intact(v: &Vault, expected: &[String]) {
    let check: String = v
        .db()
        .unwrap()
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    let now = contents(v);
    assert_eq!(now.len(), expected.len());
    for (now, before) in now.iter().zip(expected) {
        assert!(now == before, "changed: {before:.60}");
    }
}

/// Journal and waiting time are as after opening.
fn assert_as_opened(conn: &Connection) {
    let settings = "SELECT * FROM pragma_journal_mode, pragma_busy_timeout";
    let now: (String, i64) = conn
        .query_row(settings, [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(now, ("wal".into(), 5000));
}

#[test]
fn the_file_shrinks_and_nothing_else_changes() {
    let dir = TempDir::new("free-space");
    let (v, path) = vault_with_deleted(&dir, 25);
    let (expected, count, before) = (contents(&v), v.change_count(), size(&path));
    #[cfg(unix)]
    let file = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap());

    assert!(v.free_unused_space(PLENTY).unwrap());

    assert!(
        size(&path) + 24_000_000 < before,
        "{before} → {}",
        size(&path)
    );
    assert_eq!(v.change_count(), count, "no change to sync");
    assert_intact(&v, &expected);
    // the same file: rights, attributes and exclusion from backups stay
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap()),
        file
    );
    assert_as_opened(&v.db().unwrap());
    assert_as_opened(&open_as_other_program(&path));
    assert!(
        !v.free_unused_space(PLENTY).unwrap(),
        "nothing left to free"
    );
    v.set_setting("after".into(), "1".into()).unwrap();
    let expected = contents(&v);
    drop(v);
    assert!(leftovers(&path).is_empty());
    assert_intact(&open(&path), &expected);
}

#[test]
fn little_unused_space_or_a_full_disk_leave_the_file_alone() {
    let dir = TempDir::new("free-space-skip");
    on_stage(|stage| panic!("started: {stage}"));
    let (v, path) = vault_with_deleted(&dir, 18);
    let before = size(&path);
    assert!(!v.free_unused_space(PLENTY).unwrap(), "under 20 MB");
    drop(v);

    let dir = TempDir::new("free-space-full");
    let (v, big) = vault_with_deleted(&dir, 25);
    // 25 MB unused, over 2 MB in use: twice that and the reserve are needed
    assert!(!v.free_unused_space(104_000_000).unwrap(), "disk too full");
    assert!(size(&big) > before);
    let memory = Vault::open(":memory:".into(), KEY.to_vec()).unwrap();
    assert!(!memory.free_unused_space(PLENTY).unwrap());
}

/// What lies on the disk when the app is killed at any point opens with all data, and the
/// next opening removes the working copy.
#[test]
fn a_crash_at_any_point_loses_nothing() {
    let dir = TempDir::new("free-space-crash");
    let (v, path) = vault_with_deleted(&dir, 25);
    let expected = contents(&v);
    let crashes = Arc::new(TempDir::new("free-space-crashes"));
    let (images, source) = (crashes.clone(), path.clone());
    let mut stages = 0;
    let mut half_exported = false;
    let staging = staging_of(&path);
    on_stage(move |stage| {
        if stage == "running" {
            // once, with the first pages in the copy
            if half_exported || size(&staging) == 0 {
                return;
            }
            half_exported = true;
        }
        stages += 1;
        let image = images.join(&format!("{stages}-{stage}"));
        std::fs::create_dir(&image).unwrap();
        for suffix in SIDECARS {
            let from = format!("{}{suffix}", source.display());
            if Path::new(&from).exists() {
                std::fs::copy(&from, image.join(format!("v.girocrab{suffix}"))).unwrap();
            }
        }
    });
    assert!(v.free_unused_space(PLENTY).unwrap());
    HOOK.set(None);
    // killed while the log is moved into the file: part of its pages are new already
    let image = crashes.join("0-flushing");
    std::fs::create_dir(&image).unwrap();
    let copied = std::fs::read_dir(crashes.path())
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|f| f.to_str().unwrap().ends_with("-copied"))
        .unwrap();
    for file in std::fs::read_dir(&copied).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), image.join(file.file_name().to_str().unwrap())).unwrap();
    }
    let new = std::fs::read(&path).unwrap();
    let mut mixed = std::fs::read(image.join("v.girocrab")).unwrap();
    let half = new.len() / 8192 * 4096;
    assert!(mixed[..half] != new[..half]);
    mixed[..half].copy_from_slice(&new[..half]);
    std::fs::write(image.join("v.girocrab"), mixed).unwrap();

    let mut seen = std::collections::BTreeSet::new();
    for image in std::fs::read_dir(crashes.path()).unwrap() {
        let image = image.unwrap().path();
        seen.insert(
            image
                .to_str()
                .unwrap()
                .rsplit('-')
                .next()
                .unwrap()
                .to_owned(),
        );
        let staging = staging_of(&image.join("v.girocrab"));
        assert_eq!(staging.exists(), !image.ends_with("1-exporting"));
        assert!(
            !std::fs::read(&staging)
                .unwrap_or_default()
                .starts_with(b"SQLite format 3")
        );
        let v = open(&image.join("v.girocrab"));
        assert!(!staging.exists());
        assert_intact(&v, &expected);
    }
    assert!(
        seen.iter().eq([
            "copied",
            "copying",
            "exported",
            "exporting",
            "flushing",
            "locking",
            "running"
        ]),
        "{seen:?}"
    );
}

/// Unlocking again while it runs: it ends early, with the old contents, and the file is free.
#[test]
fn stopping_ends_it_and_the_vault_opens_again() {
    for at in ["exporting", "exported", "locking", "copying", "copied"] {
        let dir = TempDir::new("free-space-stop");
        let (v, path) = vault_with_deleted(&dir, 25);
        let expected = contents(&v);
        let running = Arc::downgrade(&v);
        on_stage(move |stage| {
            assert!(at != "exporting" || stage != "exported", "stop forgotten");
            if stage == at {
                running.upgrade().unwrap().stop_freeing_space();
            }
        });
        // „copied“: committed, only the end of the work can be cut short
        assert_eq!(v.free_unused_space(PLENTY).is_ok(), at == "copied", "{at}");
        on_stage(|stage| panic!("started again: {stage}"));
        assert!(at == "copied" || v.free_unused_space(PLENTY).is_err());
        assert_intact(&v, &expected);
        drop(v);
        assert!(leftovers(&path).is_empty(), "{at}");
        assert_intact(&open(&path), &expected);
        HOOK.set(None);
    }
}

/// Stopped in the middle of a statement of the export.
#[test]
fn stopping_interrupts_the_export() {
    let dir = TempDir::new("free-space-interrupt");
    let (v, path) = vault_with_deleted(&dir, 25);
    let expected = contents(&v);
    let (staging, running) = (staging_of(&path), Arc::downgrade(&v));
    on_stage(move |stage| {
        assert_ne!(stage, "exported", "export was not interrupted");
        // the first pages are in the copy
        if stage == "running" && size(&staging) > 0 {
            running.upgrade().unwrap().stop_freeing_space();
        }
    });
    assert!(v.free_unused_space(PLENTY).is_err());
    HOOK.set(None);
    let attached = "SELECT count(*) FROM pragma_database_list WHERE name = 'snap'";
    let attached: i64 = v
        .db()
        .unwrap()
        .query_row(attached, [], |r| r.get(0))
        .unwrap();
    assert_eq!(attached, 0, "the working copy is still attached");
    let snapshot = dir.join("snapshot.girocrab");
    v.write_snapshot(snapshot.to_str().unwrap().into()).unwrap();
    assert_intact(&v, &expected);
}

/// Once the new state is committed, a stop no longer cuts the rest short: the log is moved into
/// the file at once, not left for the next opening.
#[test]
fn stopping_after_the_commit_still_makes_the_file_smaller() {
    let dir = TempDir::new("free-space-flush");
    let (v, path) = vault_with_deleted(&dir, 25);
    let (expected, before) = (contents(&v), size(&path));
    let done = Arc::new(AtomicBool::new(false));
    let (other, end) = (Arc::downgrade(&v), done.clone());
    on_stage(move |stage| {
        if stage == "copied" {
            let (v, end) = (other.upgrade().unwrap(), end.clone());
            std::thread::spawn(move || {
                while !end.load(Ordering::SeqCst) {
                    v.stop_freeing_space();
                }
            });
        }
    });
    let res = v.free_unused_space(PLENTY);
    done.store(true, Ordering::SeqCst);
    HOOK.set(None);
    assert!(res.unwrap());
    assert!(size(&path) + 24_000_000 < before);
    assert_eq!(size(&dir.join("v.girocrab-wal")), 0);
    assert_intact(&v, &expected);
}

/// The working copy cannot be written, or something else changed the file meanwhile.
#[test]
fn a_failure_keeps_the_vault_usable() {
    let dir = TempDir::new("free-space-fail");
    let (v, path) = vault_with_deleted(&dir, 25);
    let expected = contents(&v);
    let staging = staging_of(&path);
    std::fs::create_dir(&staging).unwrap();
    assert!(v.free_unused_space(PLENTY).is_err());
    std::fs::remove_dir(&staging).unwrap();
    assert_intact(&v, &expected);

    // „locking“: the last moment before the write lock is held
    for at in ["exported", "locking"] {
        let path = path.clone();
        on_stage(move |stage| {
            if stage == at {
                open_as_other_program(&path)
                    .execute("INSERT INTO settings(key, value) VALUES (?1, '1')", [at])
                    .unwrap();
            }
        });
        let res = v.free_unused_space(PLENTY);
        HOOK.set(None);
        assert_eq!(v.get_setting(at.into()).unwrap().as_deref(), Some("1"));
        assert!(res.is_err(), "{at}");
        assert_as_opened(&v.db().unwrap());
    }
    v.set_setting("after".into(), "1".into()).unwrap();
}

/// Another program with the key is in the middle of saving when the copy is to be taken over:
/// what it saves stays.
#[test]
fn what_another_program_saves_meanwhile_stays() {
    let dir = TempDir::new("free-space-other");
    let (v, path) = vault_with_deleted(&dir, 25);
    let (sender, saving) = std::sync::mpsc::channel();
    on_stage(move |stage| {
        if stage == "exported" {
            let other = open_as_other_program(&path);
            other
                .execute_batch(
                    "BEGIN IMMEDIATE; INSERT INTO settings(key, value) VALUES ('other', '1')",
                )
                .unwrap();
            let save = move || {
                std::thread::sleep(Duration::from_millis(300));
                other.execute_batch("COMMIT").unwrap();
            };
            sender.send(std::thread::spawn(save)).unwrap();
        }
    });
    let res = v.free_unused_space(PLENTY);
    HOOK.set(None);
    saving.recv().unwrap().join().unwrap();
    assert_eq!(v.get_setting("other".into()).unwrap().as_deref(), Some("1"));
    assert!(res.is_err());
    assert_as_opened(&v.db().unwrap());
    let expected = contents(&v);
    assert!(v.free_unused_space(PLENTY).unwrap(), "the next time");
    assert_intact(&v, &expected);
}

/// Another program still reads when the log is to be moved into the file: that waits until the
/// vault is closed, and nothing is lost.
#[test]
fn a_reader_in_another_program_only_delays_it() {
    let dir = TempDir::new("free-space-reader");
    let (v, path) = vault_with_deleted(&dir, 25);
    let (expected, before) = (contents(&v), size(&path));
    let reader = open_as_other_program(&path);
    let accounts = || -> i64 {
        reader
            .query_row("SELECT count(*) FROM accounts", [], |r| r.get(0))
            .unwrap()
    };
    reader.execute_batch("BEGIN").unwrap();
    let read = accounts();
    assert!(v.free_unused_space(PLENTY).is_err());
    assert_intact(&v, &expected);
    assert_eq!(accounts(), read);
    drop(reader);
    v.set_setting("after".into(), "1".into()).unwrap();
    let expected = contents(&v);
    drop(v);
    assert!(leftovers(&path).is_empty());
    assert!(size(&path) + 24_000_000 < before);
    assert_intact(&open(&path), &expected);
}

/// A vault from SQLCipher 3 has small pages, which a backup cannot change: no work for nothing.
#[test]
fn a_vault_with_other_pages_is_left_alone() {
    let dir = TempDir::new("free-space-pages");
    let path = dir.join("v.girocrab");
    {
        let old = Connection::open(&path).unwrap();
        Vault::apply_key(&old, &KEY).unwrap();
        old.query_row("PRAGMA cipher_compatibility = 3", [], |_| Ok(()))
            .ok();
        old.execute_batch("CREATE TABLE alt(x); DROP TABLE alt")
            .unwrap();
    }
    let v = open(&path);
    v.db()
        .unwrap()
        .execute_batch(
            "CREATE TABLE big(x); INSERT INTO big VALUES (randomblob(25000000)); DROP TABLE big",
        )
        .unwrap();
    on_stage(|stage| panic!("started: {stage}"));
    assert!(!v.free_unused_space(PLENTY).unwrap());
    let state = "SELECT page_size + 0, freelist_count FROM pragma_page_size, pragma_freelist_count";
    let (page_size, unused): (i64, i64) = v
        .db()
        .unwrap()
        .query_row(state, [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(page_size, 1024);
    assert!(unused * page_size > MIN_UNUSED_BYTES);
}

/// Only the own working copy is cleared away, never a vault that happens to have a similar name.
#[test]
fn another_vault_beside_it_stays() {
    let dir = TempDir::new("free-space-beside");
    let (v, path) = vault_with_deleted(&dir, 25);
    drop(v);
    let beside = dir.join("v.girocrab.compact");
    open(&beside)
        .set_setting("mine".into(), "1".into())
        .unwrap();

    let v = open(&path);
    assert!(v.free_unused_space(PLENTY).unwrap());
    drop(v);
    open(&path);
    assert!(beside.exists(), "the other vault was deleted");
    let mine = open(&beside).get_setting("mine".into()).unwrap();
    assert_eq!(mine.as_deref(), Some("1"));
}

/// What has the name of a working copy is deleted, so nothing of the user's gets it.
#[test]
fn vaults_and_backups_cannot_have_the_reserved_name() {
    let dir = TempDir::new("free-space-reserved");
    let path = dir.join("v.girocrab");
    let v = open(&path);
    let reserved = staging_of(&path).to_str().unwrap().to_owned();
    for name in [&reserved, &reserved.to_uppercase()] {
        assert!(Vault::open(name.clone(), KEY.to_vec()).is_err());
        assert!(v.write_snapshot(name.clone()).is_err());
        assert!(v.write_backup(name.clone(), "password-123".into()).is_err());
    }
    assert!(!Path::new(&reserved).exists());
}

/// With a very long name there is no room for that of the working copy: the vault stays as it is.
#[cfg(unix)]
#[test]
fn a_very_long_name_only_keeps_the_file_large() {
    let dir = TempDir::new("free-space-long");
    let (v, short) = vault_with_deleted(&dir, 25);
    let expected = contents(&v);
    drop(v);
    let path = dir.join(&"v".repeat(240));
    std::fs::rename(short, &path).unwrap();
    let v = open(&path);
    assert!(v.free_unused_space(PLENTY).is_err());
    assert_intact(&v, &expected);
    drop(v);
    assert!(leftovers(&path).is_empty());
    assert_intact(&open(&path), &expected);
}
