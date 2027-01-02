//! Gives the space of deleted documents back to the disk (#4113). SQLite keeps the pages of
//! deleted rows in the file for later; only rewriting the file makes it smaller.
//!
//! `VACUUM` is no option: SQLCipher keeps its working copy in memory. Instead the vault is
//! exported into an encrypted copy next to it and copied back over the open vault with the backup
//! API, like a restore: one transaction in the write-ahead log. Until it is committed the
//! file holds the old state, afterwards the new one, whenever the app or the power goes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rusqlite::Connection;
use rusqlite::backup::{Backup, StepResult};

use super::backup::remove_with_sidecars;
use super::{CoreError, CoreResult, Vault, raw_key_sql};
use crate::i18n::tr;

/// SQLCipher 4 writes the working copy with this page size. A backup cannot change the page size of
/// a vault, so one from SQLCipher 3 stays as it is.
const PAGE_SIZE: i64 = 4096;
/// Part of the name of every working copy beside a vault. Whatever has such a name is deleted on
/// opening, so it is unlike any name someone chooses, and vaults and backups cannot get it
/// (`refuse_reserved_name`).
const RESERVED: &str = "-7f3a9c52e1d8";
/// The app's reset knows this one as well (`VaultResources.swift`).
const STAGING_SUFFIX: &str = ".compact-7f3a9c52e1d8";
pub(super) const BACKUP_SUFFIX: &str = ".backup-7f3a9c52e1d8";
pub(super) const RESTORE_SUFFIX: &str = ".restore-7f3a9c52e1d8";
pub(super) const LEGACY_CHECK_SUFFIX: &str = ".legacy-check-7f3a9c52e1d8";
/// Less than this is not worth rewriting the vault (decision in #4113).
const MIN_UNUSED_BYTES: i64 = 20_000_000;
/// Stays free on the disk beside the two copies the work needs for a moment.
const DISK_RESERVE_BYTES: i64 = 100_000_000;

/// Ends a running `free_unused_space` from another thread.
#[derive(Default)]
pub(super) struct Stopper(Arc<AtomicBool>);

impl Stopper {
    fn check(&self) -> CoreResult<()> {
        if self.0.load(Ordering::SeqCst) {
            return Err(broken_off("stopped"));
        }
        Ok(())
    }
}

fn broken_off(why: &str) -> CoreError {
    CoreError::Database {
        message: format!("free_unused_space: {why}"),
    }
}

/// The working copy of the vault at `path`; `None` for a vault in memory.
pub(super) fn staging_path(path: &str, suffix: &str) -> Option<String> {
    let file = Vault::resolve_db_path(path)?;
    Some(format!("{}{suffix}", file.to_string_lossy()))
}

/// No vault, backup or snapshot may lie where a working copy could: it would be deleted as one.
pub(super) fn refuse_reserved_name(path: &str) -> CoreResult<()> {
    let file = Vault::resolve_db_path(path);
    let name = file.as_deref().and_then(std::path::Path::file_name);
    // whatever the case: Windows and macOS take it for the same file
    if name.is_some_and(|n| n.to_string_lossy().to_lowercase().contains(RESERVED)) {
        return Err(CoreError::invalid(tr(
            "Dieser Dateiname ist für GiroCrab reserviert. Bitte einen anderen wählen.",
        )));
    }
    Ok(())
}

/// What a crash left behind. Called with the vault's file lock held.
pub(super) fn remove_leftovers(path: &str) {
    for suffix in [
        STAGING_SUFFIX,
        BACKUP_SUFFIX,
        RESTORE_SUFFIX,
        LEGACY_CHECK_SUFFIX,
    ] {
        if let Some(staging) = staging_path(path, suffix) {
            remove_with_sidecars(&staging);
        }
    }
}

#[uniffi::export]
impl Vault {
    /// Makes the vault file smaller if at least 20 MB in it are unused, for example after documents
    /// were deleted. Returns whether it did. Meant for the moment the user locks the vault: every
    /// other call on it waits until this is done (seconds for a large vault), so never on the main
    /// thread. The contents and `change_count` stay the same, also after an error or a stop.
    /// `free_disk_bytes`: free space where the vault lies; with too little nothing happens.
    pub fn free_unused_space(&self, free_disk_bytes: u64) -> CoreResult<bool> {
        let Some(staging) = staging_path(&self.path, STAGING_SUFFIX) else {
            return Ok(false);
        };
        self.space_stopper.check()?;
        let mut main = self.db()?;
        let (unused, used, page_size): (i64, i64, i64) = main.query_row(
            // SQLCipher answers with the page size as text
            "SELECT freelist_count * page_size, (page_count - freelist_count) * page_size, page_size + 0
             FROM pragma_freelist_count, pragma_page_count, pragma_page_size",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        // the working copy and the write-ahead log hold what is in use once each
        let needed = (2 * used + DISK_RESERVE_BYTES).unsigned_abs();
        if page_size != PAGE_SIZE || unused < MIN_UNUSED_BYTES || free_disk_bytes < needed {
            return Ok(false);
        }
        let res = self.rewrite_via(&staging, &mut main);
        remove_with_sidecars(&staging);
        res.map(|()| true)
    }

    /// Ends a running `free_unused_space` soon and lets no other start on this open vault: it is
    /// to be opened again, or the app is about to quit.
    pub fn stop_freeing_space(&self) {
        self.space_stopper.0.store(true, Ordering::SeqCst);
    }
}

impl Vault {
    fn rewrite_via(&self, staging: &str, main: &mut Connection) -> CoreResult<()> {
        // The file lock keeps other instances of the app out, not a database tool. A connection of
        // its own sees what such a tool saves, also while `main` is the target of the backup and
        // must not be used.
        let guard = Connection::open(&self.path)?;
        Self::apply_key(&guard, &self.kept_key())?;
        let before = data_version(&guard)?;
        at_stage("exporting");
        // Asked every few steps of a statement, so a stop counts whenever it comes. Not for the
        // rest of the work: a checkpoint cut short only leaves it to the next opening.
        let stopped = self.space_stopper.0.clone();
        let stop = move || {
            at_stage("running");
            stopped.load(Ordering::SeqCst)
        };
        main.progress_handler(20, Some(stop))?;
        let exported = Self::export_to(main, staging, &raw_key_sql("x'", &self.kept_key(), "'"));
        main.progress_handler(0, None::<fn() -> bool>)?;
        // a stop also ends the DETACH in there; still attached, the copy would block later exports
        let _ = main.execute_batch("DETACH DATABASE snap");
        exported?;
        let copy = Connection::open(staging)?;
        Self::apply_key(&copy, &self.kept_key())?;
        // The whole file is written anew: on Apple systems only this waits until the drive has it.
        main.execute_batch("PRAGMA fullfsync = ON; PRAGMA checkpoint_fullfsync = ON;")?;
        // whoever else uses the file goes first: no waiting, which a stop could not end
        main.busy_timeout(Duration::ZERO)?;
        at_stage("exported");
        let copied = self.copy_back(&copy, main, || Ok(data_version(&guard)? == before));
        // committed: moving the log into the file is what makes it smaller. A stop waits for it.
        // After a crash or with a reader in another program the log stays valid; closing or the
        // next opening goes on with it.
        let flushed = copied.and_then(|()| {
            match main.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))? {
                0 => Ok(()),
                _busy => Err(broken_off("in use")),
            }
        });
        main.busy_timeout(Duration::from_secs(5))?; // what rusqlite sets on opening
        main.execute_batch("PRAGMA fullfsync = OFF; PRAGMA checkpoint_fullfsync = OFF;")?;
        flushed
    }

    /// Dropping an unfinished `Backup` rolls the vault back.
    fn copy_back(
        &self,
        copy: &Connection,
        main: &mut Connection,
        unchanged: impl FnOnce() -> CoreResult<bool>,
    ) -> CoreResult<()> {
        let backup = Backup::new(copy, main)?;
        at_stage("locking");
        // The first step takes the write lock, here without copying a page. Only from then on
        // nobody else can save, so only then it is certain that the copy is up to date.
        if !matches!(backup.step(0)?, StepResult::More) {
            return Err(broken_off("in use"));
        }
        if !unchanged()? {
            return Err(broken_off("changed meanwhile"));
        }
        loop {
            self.space_stopper.check()?;
            match backup.step(256)? {
                StepResult::More => at_stage("copying"),
                StepResult::Done => break,
                _ => return Err(broken_off("in use")),
            }
        }
        drop(backup);
        at_stage("copied");
        Ok(())
    }
}

/// Moves whenever another connection than `conn` saved something.
fn data_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "data_version", |r| r.get(0))
}

#[cfg(not(test))]
fn at_stage(_: &str) {}
#[cfg(test)]
use tests::at_stage;

#[cfg(test)]
mod tests;
