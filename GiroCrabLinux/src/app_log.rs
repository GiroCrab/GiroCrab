//! AppLogRecording.swift for Linux: the diagnostics log outside the vault (ADR 0007,
//! GiroCrab/GiroCrab#2171). The core owns the file and its texts; the app only names what
//! failed and its cause, never an error text (it can name folders, files or people).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use girocrab_core::CoreError;
use girocrab_core::app_log::{AppLog, AppLogCause, AppLogEvent};

/// This device's log, next to the vault; one per directory (tests change it). From its first
/// use on the core also records there what it notices about the vault, so it is opened before
/// the vault. Every call reads or writes the file.
pub fn shared() -> Arc<AppLog> {
    static LOG: Mutex<Option<(PathBuf, Arc<AppLog>)>> = Mutex::new(None);
    let vault = crate::dispatch::vault_path();
    let dir = vault.parent().unwrap_or(&vault).to_path_buf();
    let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
    match &*log {
        Some((of, shared)) if *of == dir => shared.clone(),
        _ => {
            let opened = AppLog::open(dir.display().to_string());
            *log = Some((dir, opened.clone()));
            opened
        }
    }
}

/// What is known about a core error, without its text.
pub fn cause_of(error: &CoreError) -> AppLogCause {
    match error {
        CoreError::WrongKey => AppLogCause::WrongKey,
        CoreError::SchemaTooNew {
            vault_version,
            app_version,
        } => AppLogCause::SchemaTooNew {
            vault_version: *vault_version,
            app_version: *app_version,
        },
        CoreError::Database { .. } => AppLogCause::Database,
        _ => AppLogCause::Unknown,
    }
}

pub fn record_unlock_failure(cause: AppLogCause) {
    shared().record(AppLogEvent::VaultUnlockFailed { cause });
}

/// A wrong password or a file that is no backup (`InvalidInput`) is an input to correct,
/// not a failure.
pub fn record_restore_failure(error: &CoreError) {
    if !matches!(error, CoreError::InvalidInput { .. }) {
        shared().record(AppLogEvent::BackupRestoreFailed {
            cause: cause_of(error),
        });
    }
}

/// Deletes the log after the vault was reset or replaced. Returns the text to show when that
/// failed: it must not undo or fail what was done to the vault.
/// A demo run shares the folder with the real vault: its log stays (#4371).
pub fn clear() -> Option<String> {
    if crate::vault_key::demo_seed_requested() {
        return None;
    }
    match shared().clear() {
        Ok(()) => None,
        Err(CoreError::InvalidInput { message }) => Some(message),
        Err(e) => Some(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn causes_carry_no_error_text() {
        assert_eq!(cause_of(&CoreError::WrongKey), AppLogCause::WrongKey);
        assert_eq!(
            cause_of(&CoreError::SchemaTooNew {
                vault_version: 82,
                app_version: 81
            }),
            AppLogCause::SchemaTooNew {
                vault_version: 82,
                app_version: 81
            }
        );
        let named = CoreError::Database {
            message: "/home/erika/tresor".into(),
        };
        assert_eq!(cause_of(&named), AppLogCause::Database);
        let other = CoreError::NotFound {
            what: "Erika".into(),
        };
        assert_eq!(cause_of(&other), AppLogCause::Unknown);
    }
}
