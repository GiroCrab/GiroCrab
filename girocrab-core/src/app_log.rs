//! Application log outside the vault (ADR 0007, GiroCrab/GiroCrab#2171): errors the
//! app showed and operational warnings, kept on this device so they can still
//! be looked at after the next run or a restart. Bank fetches and imports have
//! their own log in the vault ([`crate::sync_log`]).
//!
//! The file is **not encrypted**, so callers cannot pass text: they pick an
//! [`AppLogEvent`] and its typed details, and the message is rendered here and
//! runs through the public-report sanitizer before it is written. Never add a
//! free-form `String` to an event.
//!
//! Works without a vault and never touches one. A log that cannot be read or
//! written is left out: logging must not change the result of what is logged.

use std::cmp::Reverse;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::CoreError;
use crate::dates::now_ms;
use crate::i18n::{tr, trf};
use crate::report_sanitizer::sanitize_report_text;

const FILE_NAME: &str = "app_log.json";
/// The next version of the file until it replaces the old one. A fixed name, so
/// [`AppLog::clear`] also finds what a crash left behind.
const TMP_NAME: &str = "app_log.json.tmp";
/// How long an entry is kept after it last occurred.
const KEEP_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const MAX_ENTRIES: usize = 500;
const MAX_MESSAGE_CHARS: usize = 2000;

/// What happened. Each event accepts only details that cannot name a person,
/// an account or a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum AppLogEvent {
    /// Syncing the vault with the user's other devices did not complete.
    VaultSyncFailed {
        step: AppLogSyncStep,
        cause: AppLogCause,
    },
    /// The user's vault could not be opened.
    VaultUnlockFailed { cause: AppLogCause },
    /// A backup could not be restored; the vault is unchanged or incomplete.
    BackupRestoreFailed { cause: AppLogCause },
    /// The Enable Banking key could not be shared with the user's other devices.
    KeySyncFailed { cause: AppLogCause },
    /// The core made no safety copy of the vault before an upgrade.
    SafetyBackupFailed { cause: AppLogCause },
    /// The core reset the vault's connection after one of its calls crashed.
    VaultRecovered,
    /// The vault was synced with another device while this one's clock was wrong by so many
    /// minutes (negative: behind).
    SyncedWithWrongClock { minutes_ahead: i64 },
}

/// The step of a vault sync that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum AppLogSyncStep {
    /// Reaching the sync folder.
    OpenFolder,
    /// Copying another device's snapshot out of the folder.
    ReadSnapshot,
    /// Merging another device's snapshot into the vault.
    MergeSnapshot,
    /// Writing this device's snapshot.
    WriteSnapshot,
}

/// Why it failed, as far as the caller knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum AppLogCause {
    WrongKey,
    /// See [`CoreError::SchemaTooNew`].
    SchemaTooNew {
        vault_version: i64,
        app_version: i64,
    },
    Database,
    AccessDenied,
    /// The folder or file is gone or cannot be reached (moved, deleted, offline).
    NotFound,
    /// A file operation failed; `code` is the platform's error number (errno,
    /// `GetLastError`, Cocoa). The sanitizer masks six digits and more, so no HRESULT.
    File {
        code: Option<i32>,
    },
    /// The system's key store has no key for an existing vault.
    KeyMissing,
    /// The system's key store refused; `code` is its error number.
    KeyStore {
        code: i32,
    },
    /// Neither biometrics nor a device passcode can be used.
    DeviceAuthUnavailable,
    /// Stopped before it was done, e.g. by the system or a timeout.
    Interrupted,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum, serde::Serialize, serde::Deserialize)]
pub enum AppLogSeverity {
    Error,
    Warning,
}

/// One event, with its repetitions.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize, serde::Deserialize)]
pub struct AppLogEntry {
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
    /// How often it occurred.
    pub count: u32,
    pub severity: AppLogSeverity,
    /// Rendered and sanitized, in the language the app had when it last occurred.
    pub message: String,
}

/// An entry in the file. A field added later (here or in [`AppLogEntry`]) needs
/// `#[serde(default)]`, or an update drops the log.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredEntry {
    /// What makes two events the same, whatever the language: see [`AppLogEvent::key`].
    key: String,
    #[serde(flatten)]
    entry: AppLogEntry,
}

impl AppLogEvent {
    /// The names and numbers of the event, sanitized like the message: it is in the file too.
    fn key(&self) -> String {
        sanitize_report_text(format!("{self:?}"), Vec::new())
    }

    fn severity(&self) -> AppLogSeverity {
        match self {
            Self::VaultSyncFailed {
                cause: AppLogCause::Interrupted,
                ..
            }
            | Self::SafetyBackupFailed { .. }
            | Self::SyncedWithWrongClock { .. }
            | Self::VaultRecovered => AppLogSeverity::Warning,
            Self::VaultSyncFailed { .. }
            | Self::VaultUnlockFailed { .. }
            | Self::BackupRestoreFailed { .. }
            | Self::KeySyncFailed { .. } => AppLogSeverity::Error,
        }
    }

    fn message(&self) -> String {
        match self {
            Self::VaultSyncFailed { step, cause } => trf(
                "Tresor-Abgleich: {0} nicht abgeschlossen ({1})",
                &[&step.text(), &cause.text()],
            ),
            Self::VaultUnlockFailed { cause } => {
                trf("Tresor nicht geöffnet ({0})", &[&cause.text()])
            }
            Self::BackupRestoreFailed { cause } => {
                trf("Sicherung nicht wiederhergestellt ({0})", &[&cause.text()])
            }
            Self::KeySyncFailed { cause } => trf(
                "Enable-Banking-Schlüssel nicht abgeglichen ({0})",
                &[&cause.text()],
            ),
            Self::SafetyBackupFailed { cause } => trf(
                "Sicherheitskopie des Tresors nicht angelegt ({0})",
                &[&cause.text()],
            ),
            Self::SyncedWithWrongClock { minutes_ahead } => {
                let text = if *minutes_ahead > 0 {
                    "Tresor-Abgleich mit falscher Uhr: {0} vor"
                } else {
                    "Tresor-Abgleich mit falscher Uhr: {0} nach"
                };
                trf(text, &[&crate::clock::duration(minutes_ahead * 60_000)])
            }
            Self::VaultRecovered => {
                tr("Verbindung zum Tresor nach einem Absturz im Core wiederhergestellt").into()
            }
        }
    }
}

impl AppLogSyncStep {
    fn text(self) -> &'static str {
        match self {
            Self::OpenFolder => tr("Öffnen des Ordners"),
            Self::ReadSnapshot => tr("Lesen eines anderen Geräts"),
            Self::MergeSnapshot => tr("Übernehmen eines anderen Geräts"),
            Self::WriteSnapshot => tr("Schreiben des eigenen Stands"),
        }
    }
}

impl AppLogCause {
    fn text(self) -> String {
        match self {
            Self::WrongKey => tr("Schlüssel passt nicht").into(),
            Self::SchemaTooNew {
                vault_version,
                app_version,
            } => trf(
                "Tresor-Schema {0} ist neuer als das der App, {1}",
                &[&vault_version, &app_version],
            ),
            Self::Database => tr("Datenbankfehler").into(),
            Self::AccessDenied => tr("Zugriff verweigert").into(),
            Self::NotFound => tr("nicht gefunden oder nicht erreichbar").into(),
            Self::File { code: Some(code) } => trf("Dateifehler, Code {0}", &[&code]),
            Self::File { code: None } => tr("Dateifehler").into(),
            Self::KeyMissing => tr("Schlüssel fehlt im Schlüsselspeicher").into(),
            Self::KeyStore { code } => trf("Fehler im Schlüsselspeicher, Code {0}", &[&code]),
            Self::DeviceAuthUnavailable => tr("Geräteanmeldung nicht verfügbar").into(),
            Self::Interrupted => tr("unterbrochen").into(),
            Self::Unknown => tr("Ursache unbekannt").into(),
        }
    }
}

/// The log of this device. Open one per process and keep it: two of them would
/// overwrite each other's entries. Every call reads or writes the file.
#[derive(uniffi::Object)]
pub struct AppLog {
    dir: PathBuf,
    /// Held while the file is read and replaced.
    file: Mutex<()>,
}

/// The logs in use, for what the core records itself: see [`record_beside`].
static OPEN_LOGS: Mutex<Vec<Weak<AppLog>>> = Mutex::new(Vec::new());

/// Records what the core notices about the vault at `vault_path`, in the log the app
/// opened for the same directory. Without one (demo and test vaults elsewhere, a
/// front end that keeps no log) nothing is recorded.
pub(crate) fn record_beside(vault_path: &str, event: AppLogEvent) {
    let log = {
        let open = OPEN_LOGS.lock().unwrap_or_else(PoisonError::into_inner);
        open.iter()
            .filter_map(Weak::upgrade)
            .find(|log| Path::new(vault_path).parent() == Some(log.dir.as_path()))
    };
    if let Some(log) = log {
        log.record(event);
    }
}

#[uniffi::export]
impl AppLog {
    /// `data_dir`: the app's local data directory, never a synced folder.
    /// Removes expired entries. From then on the core also records here what it
    /// notices about a vault in this directory.
    #[uniffi::constructor]
    pub fn open(data_dir: String) -> Arc<Self> {
        let log = Self {
            dir: data_dir.into(),
            file: Mutex::new(()),
        };
        log.prune_at(now_ms());
        let log = Arc::new(log);
        let mut open = OPEN_LOGS.lock().unwrap_or_else(PoisonError::into_inner);
        open.retain(|log| log.strong_count() > 0);
        open.push(Arc::downgrade(&log));
        log
    }

    /// Adds `event`, or counts it as a repetition of the same one.
    pub fn record(&self, event: AppLogEvent) {
        self.record_at(event, now_ms());
    }

    /// The entries of the last 30 days, the latest first.
    pub fn entries(&self) -> Vec<AppLogEntry> {
        self.entries_at(now_ms())
    }

    /// Deletes the log: after the vault was reset, deleted or replaced. The only
    /// call that reports a failure, as old entries would otherwise stay unnoticed.
    pub fn clear(&self) -> Result<(), CoreError> {
        let _guard = self.lock();
        for name in [FILE_NAME, TMP_NAME] {
            // a symbolic link is removed itself, not what it points to
            match fs::remove_file(self.dir.join(name)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(CoreError::invalid(trf(
                        "Das App-Protokoll konnte nicht gelöscht werden: {0}",
                        &[&e],
                    )));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl AppLog {
    fn lock(&self) -> MutexGuard<'_, ()> {
        // guards no data that a panic could leave half-changed
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn prune_at(&self, now: i64) {
        let _guard = self.lock();
        // a copy of the log that a crash left behind would outlive its entries
        let _ = fs::remove_file(self.dir.join(TMP_NAME));
        let Ok(mut entries) = self.read() else {
            return;
        };
        let before = entries.len();
        prune(&mut entries, now);
        if entries.len() != before {
            let _ = self.write(&entries);
        }
    }

    fn record_at(&self, event: AppLogEvent, now: i64) {
        let key = event.key();
        let message: String = sanitize_report_text(event.message(), Vec::new())
            .chars()
            .take(MAX_MESSAGE_CHARS)
            .collect();
        let _guard = self.lock();
        // cannot be read right now (e.g. locked by another program): rather lose
        // this event than replace the log with it
        let Ok(mut entries) = self.read() else {
            return;
        };
        prune(&mut entries, now);
        match entries.iter_mut().find(|e| e.key == key) {
            Some(StoredEntry { entry, .. }) => {
                // the clock may have been set back
                entry.last_seen_ms = entry.last_seen_ms.max(now);
                entry.count = entry.count.saturating_add(1);
                entry.message = message;
            }
            None => entries.push(StoredEntry {
                key,
                entry: AppLogEntry {
                    first_seen_ms: now,
                    last_seen_ms: now,
                    count: 1,
                    severity: event.severity(),
                    message,
                },
            }),
        }
        entries.sort_by_key(|e| Reverse(e.entry.last_seen_ms));
        entries.truncate(MAX_ENTRIES);
        let _ = self.write(&entries);
    }

    fn entries_at(&self, now: i64) -> Vec<AppLogEntry> {
        let _guard = self.lock();
        let mut entries = self.read().unwrap_or_default();
        prune(&mut entries, now);
        entries.into_iter().map(|e| e.entry).collect()
    }

    /// Empty when there is no log yet or its content is damaged.
    fn read(&self) -> io::Result<Vec<StoredEntry>> {
        let path = self.dir.join(FILE_NAME);
        refuse_foreign(&path)?;
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = match options.open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            file => file?,
        };
        let mut json = Vec::new();
        file.read_to_end(&mut json)?;
        Ok(serde_json::from_slice(&json).unwrap_or_default())
    }

    /// Replaces the file in one step, so a crash leaves the old or the new log.
    fn write(&self, entries: &[StoredEntry]) -> io::Result<()> {
        let path = self.dir.join(FILE_NAME);
        refuse_foreign(&path)?;
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(TMP_NAME);
        if fs::symlink_metadata(&tmp).is_ok() {
            fs::remove_file(&tmp)?;
        }
        let json = serde_json::to_vec(entries)?;
        // `create_new` never follows a symbolic link
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let written = options
            .open(&tmp)
            .and_then(|mut f| f.write_all(&json))
            .and_then(|()| fs::rename(&tmp, &path));
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written
    }
}

/// Fails if `path` exists and is not a regular file (symbolic link, directory).
fn refuse_foreign(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "app log is not a regular file",
        )),
        _ => Ok(()),
    }
}

fn prune(entries: &mut Vec<StoredEntry>, now: i64) {
    entries.retain(|e| e.entry.last_seen_ms > now - KEEP_MS);
}

#[cfg(test)]
mod tests;
