use super::*;
use crate::i18n::{Lang, with_language};
use crate::test_support::TempDir;

const NOW: i64 = 1_800_000_000_000;
const DAY: i64 = 24 * 60 * 60 * 1000;

fn log(dir: &TempDir) -> Arc<AppLog> {
    AppLog::open(dir.path().to_str().unwrap().into())
}

fn failed(cause: AppLogCause) -> AppLogEvent {
    AppLogEvent::VaultSyncFailed {
        step: AppLogSyncStep::MergeSnapshot,
        cause,
    }
}

fn file_code(code: i32) -> AppLogEvent {
    failed(AppLogCause::File { code: Some(code) })
}

#[test]
fn an_event_survives_a_restart() {
    let dir = TempDir::new("app-log");
    log(&dir).record(failed(AppLogCause::SchemaTooNew {
        vault_version: 71,
        app_version: 70,
    }));
    let entries = log(&dir).entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].severity, AppLogSeverity::Error);
    assert_eq!(
        entries[0].message,
        "Tresor-Abgleich: Übernehmen eines anderen Geräts nicht abgeschlossen \
         (Tresor-Schema 71 ist neuer als das der App, 70)"
    );
}

/// The sanitizer must not garble what the events say, in either language.
#[test]
fn messages_pass_the_sanitizer_unchanged() {
    let causes = [
        AppLogCause::WrongKey,
        AppLogCause::SchemaTooNew {
            vault_version: 71,
            app_version: 70,
        },
        AppLogCause::Database,
        AppLogCause::AccessDenied,
        AppLogCause::NotFound,
        AppLogCause::File { code: Some(13) },
        AppLogCause::File { code: Some(4354) },
        AppLogCause::File { code: None },
        AppLogCause::KeyMissing,
        AppLogCause::KeyStore { code: -34018 },
        AppLogCause::DeviceAuthUnavailable,
        AppLogCause::Interrupted,
        AppLogCause::Unknown,
    ];
    for lang in [Lang::De, Lang::En] {
        with_language(lang, || {
            let unchanged = |event: AppLogEvent| {
                let text = event.message();
                assert_eq!(sanitize_report_text(text.clone(), Vec::new()), text);
            };
            unchanged(AppLogEvent::VaultRecovered);
            for minutes_ahead in [10, -10, 600, 5_000_000] {
                unchanged(AppLogEvent::SyncedWithWrongClock { minutes_ahead });
            }
            for cause in causes {
                unchanged(AppLogEvent::VaultUnlockFailed { cause });
                unchanged(AppLogEvent::BackupRestoreFailed { cause });
                unchanged(AppLogEvent::KeySyncFailed { cause });
                unchanged(AppLogEvent::SafetyBackupFailed { cause });
            }
            for step in [
                AppLogSyncStep::OpenFolder,
                AppLogSyncStep::ReadSnapshot,
                AppLogSyncStep::MergeSnapshot,
                AppLogSyncStep::WriteSnapshot,
            ] {
                for cause in causes {
                    unchanged(AppLogEvent::VaultSyncFailed { step, cause });
                }
            }
        });
    }
}

/// The only details are numbers: one long enough to be an account number is masked.
#[test]
fn a_long_number_does_not_reach_the_file() {
    let dir = TempDir::new("app-log");
    log(&dir).record(failed(AppLogCause::SchemaTooNew {
        vault_version: 532_013_000,
        app_version: 70,
    }));
    let text = fs::read_to_string(dir.join(FILE_NAME)).unwrap();
    assert!(text.contains("Tresor-Schema"), "{text}");
    assert!(!text.contains("532013000"), "{text}");
}

#[test]
fn a_repetition_counts_and_moves_to_the_top() {
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    log.record_at(file_code(1), NOW);
    log.record_at(file_code(2), NOW + 1);
    log.record_at(file_code(1), NOW + 2);
    let entries = log.entries_at(NOW + 3);
    assert_eq!(entries.len(), 2);
    let first = &entries[0];
    assert_eq!(
        (first.first_seen_ms, first.last_seen_ms, first.count),
        (NOW, NOW + 2, 2)
    );
    assert_eq!(entries[1].count, 1);
}

#[test]
fn a_repetition_in_another_language_is_the_same_event() {
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    log.record(file_code(1));
    with_language(Lang::En, || log.record(file_code(1)));
    let entries = log.entries();
    assert_eq!((entries.len(), entries[0].count), (1, 2));
    assert!(entries[0].message.starts_with("Vault sync"));
}

/// The sanitizer also runs over the key: it must not make two events look the same.
#[test]
fn different_events_have_different_keys() {
    let schema = |vault_version| {
        failed(AppLogCause::SchemaTooNew {
            vault_version,
            app_version: 70,
        })
    };
    let events = [
        schema(71),
        schema(72),
        file_code(1),
        file_code(4354),
        failed(AppLogCause::File { code: None }),
        failed(AppLogCause::WrongKey),
        failed(AppLogCause::Database),
        failed(AppLogCause::AccessDenied),
        failed(AppLogCause::NotFound),
        failed(AppLogCause::KeyMissing),
        failed(AppLogCause::KeyStore { code: -25_300 }),
        failed(AppLogCause::KeyStore { code: -34_018 }),
        AppLogEvent::VaultRecovered,
        AppLogEvent::SyncedWithWrongClock { minutes_ahead: 10 },
        AppLogEvent::SyncedWithWrongClock { minutes_ahead: -10 },
        AppLogEvent::VaultUnlockFailed {
            cause: AppLogCause::Unknown,
        },
        AppLogEvent::KeySyncFailed {
            cause: AppLogCause::Unknown,
        },
        failed(AppLogCause::Interrupted),
        failed(AppLogCause::Unknown),
        AppLogEvent::VaultSyncFailed {
            step: AppLogSyncStep::WriteSnapshot,
            cause: AppLogCause::Unknown,
        },
    ];
    let keys: std::collections::HashSet<String> = events.iter().map(AppLogEvent::key).collect();
    assert_eq!(keys.len(), events.len());
}

#[test]
fn a_clock_set_back_keeps_the_latest_first() {
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    log.record_at(file_code(1), NOW);
    log.record_at(file_code(2), NOW - DAY);
    log.record_at(file_code(1), NOW - DAY);
    let entries = log.entries_at(NOW);
    let seen: Vec<_> = entries.iter().map(|e| (e.last_seen_ms, e.count)).collect();
    assert_eq!(seen, vec![(NOW, 2), (NOW - DAY, 1)]);
}

#[test]
fn opening_removes_what_a_crashed_write_left() {
    let dir = TempDir::new("app-log");
    fs::write(dir.join(TMP_NAME), "left over").unwrap();
    log(&dir);
    assert!(!dir.join(TMP_NAME).exists());
}

#[test]
fn entries_expire_30_days_after_they_last_occurred() {
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    log.record_at(file_code(1), NOW);
    log.record_at(file_code(2), NOW);
    log.record_at(file_code(1), NOW + 20 * DAY);
    // reading filters, the file still holds both
    let left = log.entries_at(NOW + 31 * DAY);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].message, file_code(1).message());
    assert_eq!(log.read().unwrap().len(), 2);
    // start-up removes it from the file
    log.prune_at(NOW + 31 * DAY);
    assert_eq!(log.read().unwrap().len(), 1);
    // and so does a write
    log.record_at(file_code(3), NOW + 60 * DAY);
    assert_eq!(log.read().unwrap().len(), 1);
}

#[test]
fn the_longest_unseen_entry_is_evicted_at_the_limit() {
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    let entry = |i: i64| StoredEntry {
        key: format!("k{i}"),
        entry: AppLogEntry {
            first_seen_ms: NOW - i,
            last_seen_ms: NOW - i,
            count: 1,
            severity: AppLogSeverity::Error,
            message: format!("m{i}"),
        },
    };
    log.write(&(0..MAX_ENTRIES as i64).map(entry).collect::<Vec<_>>())
        .unwrap();
    log.record_at(file_code(1), NOW + 1);
    let entries = log.entries_at(NOW + 1);
    assert_eq!(entries.len(), MAX_ENTRIES);
    assert_eq!(entries[0].last_seen_ms, NOW + 1);
    assert_eq!(entries.last().unwrap().message, "m498");
}

#[test]
fn an_interruption_is_a_warning() {
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    log.record(failed(AppLogCause::Interrupted));
    assert_eq!(log.entries()[0].severity, AppLogSeverity::Warning);
}

#[test]
fn clear_deletes_the_log_and_a_crashed_write() {
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    log.clear().unwrap(); // nothing there yet
    log.record(file_code(1));
    fs::write(dir.join(TMP_NAME), "left over").unwrap();
    log.clear().unwrap();
    assert!(!dir.join(FILE_NAME).exists() && !dir.join(TMP_NAME).exists());
    // usable afterwards
    log.record(file_code(2));
    assert_eq!(log.entries().len(), 1);
}

#[test]
fn a_damaged_file_starts_afresh() {
    let dir = TempDir::new("app-log");
    fs::write(dir.join(FILE_NAME), "[{\"first").unwrap();
    let log = log(&dir);
    assert!(log.entries().is_empty());
    log.record(file_code(1));
    assert_eq!(log.entries().len(), 1);
}

/// Something in the way of the temporary file: the new event is lost, the log is not.
/// Only `clear` says so.
#[test]
fn a_failing_write_is_silent_but_a_failing_clear_is_not() {
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    log.record(file_code(1));
    fs::create_dir(dir.join(TMP_NAME)).unwrap();
    log.record(file_code(2));
    let entries = log.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].message, file_code(1).message());
    assert!(log.clear().is_err());
}

/// A log that is only unreadable for the moment must not be replaced.
#[cfg(unix)]
#[test]
fn an_unreadable_file_keeps_its_entries() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    let path = dir.join(FILE_NAME);
    log.record(file_code(1));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&path).is_ok() {
        return; // root reads it anyway
    }
    log.record(file_code(2));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let entries = log.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].message, file_code(1).message());
}

#[cfg(unix)]
#[test]
fn the_file_is_owner_only_and_never_a_symbolic_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = TempDir::new("app-log");
    let log = log(&dir);
    let path = dir.join(FILE_NAME);

    log.record(file_code(1));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    log.record(file_code(1));
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let target = dir.join("target");
    fs::rename(&path, &target).unwrap();
    let before = fs::read(&target).unwrap();
    symlink(&target, &path).unwrap();
    symlink(&target, dir.join(TMP_NAME)).unwrap();
    log.record(file_code(2));
    assert!(log.entries().is_empty());
    log.clear().unwrap();
    assert_eq!(fs::read(&target).unwrap(), before);
    // the planted temporary file alone is replaced, not followed
    symlink(&target, dir.join(TMP_NAME)).unwrap();
    log.record(file_code(3));
    assert_eq!(log.entries().len(), 1);
    assert_eq!(fs::read(&target).unwrap(), before);
}
