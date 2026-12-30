//! Gives the space of deleted documents back to the disk (#4113). SQLite keeps the pages of
//! deleted rows in the file for later; only rewriting the file makes it smaller.
//!
//! `VACUUM` is no option: SQLCipher keeps its working copy in memory. Instead the vault is
//! exported into an encrypted copy next to it and copied back over the open vault with the backup
//! API, like a restore: one transaction in the write-ahead log. Until it is committed the
//! file holds the old state, afterwards the new one, whenever the app or the power goes.

use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, InterruptHandle};

use super::backup::remove_with_sidecars;
use super::{CoreError, CoreResult, Mutex, Vault, raw_key_sql};

/// Less than this is not worth rewriting the vault (decision in #4113).
const MIN_UNUSED_BYTES: i64 = 20_000_000;
/// Stays free on the disk beside the two copies the work needs for a moment.
const DISK_RESERVE_BYTES: i64 = 100_000_000;

/// Ends a running `free_unused_space` from another thread.
#[derive(Default)]
pub(super) struct Stopper {
    stopped: AtomicBool,
    /// Set only during the export, so that stopping never breaks off any other call.
    running: Mutex<Option<InterruptHandle>>,
}

impl Stopper {
    fn set_running(&self, handle: Option<InterruptHandle>) {
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = handle;
    }

    /// Runs `export`, which a stop interrupts. Nothing else may run in it: SQLite forbids other
    /// calls on the target of a running `Backup`, and a checkpoint cut short takes longer in the end.
    pub(super) fn interruptible(
        &self,
        conn: &Connection,
        export: impl FnOnce() -> rusqlite::Result<()>,
    ) -> CoreResult<()> {
        self.set_running(Some(conn.get_interrupt_handle()));
        at_stage("exporting");
        // SQLite forgets an interrupt that comes before the statement
        let res = self.check().and_then(|()| Ok(export()?));
        self.set_running(None);
        res
    }

    fn check(&self) -> CoreResult<()> {
        if self.stopped.load(Ordering::SeqCst) {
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
fn staging_path(path: &str) -> Option<String> {
    let file = Vault::resolve_db_path(path)?;
    Some(format!("{}.compact", file.to_string_lossy()))
}

/// What a crash left behind. Called with the vault's file lock held.
pub(super) fn remove_leftovers(path: &str) {
    if let Some(staging) = staging_path(path) {
        remove_with_sidecars(&staging);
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
        let Some(staging) = staging_path(&self.path) else {
            return Ok(false);
        };
        let mut main = self.db()?;
        let (unused, used): (i64, i64) = main.query_row(
            "SELECT freelist_count * page_size, (page_count - freelist_count) * page_size
             FROM pragma_freelist_count, pragma_page_count, pragma_page_size",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        // the working copy and the write-ahead log hold what is in use once each
        let needed = (2 * used + DISK_RESERVE_BYTES).unsigned_abs();
        if unused < MIN_UNUSED_BYTES || free_disk_bytes < needed {
            return Ok(false);
        }
        let res = self.rewrite_via(&staging, &mut main);
        remove_with_sidecars(&staging);
        res.map(|()| true)
    }

    /// Ends a running `free_unused_space` soon and lets no other start on this open vault: it is
    /// to be opened again, or the app is about to quit.
    pub fn stop_freeing_space(&self) {
        self.space_stopper.stopped.store(true, Ordering::SeqCst);
        let running = &self.space_stopper.running;
        if let Some(handle) = &*running.lock().unwrap_or_else(PoisonError::into_inner) {
            handle.interrupt();
        }
    }
}

impl Vault {
    fn rewrite_via(&self, staging: &str, main: &mut Connection) -> CoreResult<()> {
        self.space_stopper.check()?;
        let before = self.data_stamp(main);
        let key = raw_key_sql("x'", &self.kept_key(), "'");
        Self::export_to(main, staging, &key, Some(&self.space_stopper))?;
        let copy = Connection::open(staging)?;
        Self::apply_key(&copy, &self.kept_key())?;
        // The whole file is written anew: on Apple systems only this waits until the drive has it.
        main.execute_batch("PRAGMA fullfsync = ON; PRAGMA checkpoint_fullfsync = ON;")?;
        at_stage("exported");
        // the file lock keeps other instances of the app out, not a database tool
        let copied = if self.data_stamp(main) == before {
            self.copy_back(&copy, main)
        } else {
            Err(broken_off("changed meanwhile"))
        };
        // committed: moving the log into the file is what makes it smaller. A stop waits for it.
        // After a crash the log is still valid and the next opening goes on with it.
        let flushed = copied.and_then(|()| {
            match main.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))? {
                0 => Ok(()),
                _busy => Err(broken_off("in use")),
            }
        });
        main.execute_batch("PRAGMA fullfsync = OFF; PRAGMA checkpoint_fullfsync = OFF;")?;
        flushed
    }

    /// Dropping an unfinished `Backup` rolls the vault back.
    fn copy_back(&self, copy: &Connection, main: &mut Connection) -> CoreResult<()> {
        let backup = Backup::new(copy, main)?;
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

#[cfg(not(test))]
fn at_stage(_: &str) {}
#[cfg(test)]
use tests::at_stage;

#[cfg(test)]
mod tests;
