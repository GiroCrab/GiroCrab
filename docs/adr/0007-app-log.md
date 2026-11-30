# 0007 – Application log outside the vault

**Status** · Proposed\
**Date** · 2026-11-30\
**Discussion** · [#2171](https://github.com/GiroCrab/GiroCrab/issues/2171)

## Context

Errors outside bank fetches (merging vault snapshots, safety backups, unlocking and
recovery, key sync) are shown to the user in a toast, a dialog or the settings, and
then lost: the next poll or a restart clears them. At best they reach `stderr` or the
platform logger, which no front end can read back and the in-app bug report does not
include. Intermittent sync problems therefore arrive as reports without diagnostics.

The Abrufprotokoll ([`sync_log`](../../girocrab-core/src/sync_log.rs)) covers bank
fetches and imports. It lives in the vault and is shaped for that purpose (connection,
imported count, fetch filter). Its storage location makes it unsuitable for the errors
above: it can be written only while a vault is unlocked, and every write counts as a
change in `Vault::change_count()`, which triggers the next snapshot upload. A sync error
logged there would cause the next sync.

## Decision drivers

1. No personal or financial data in a file that the vault key does not protect.
2. Logging must not change the vault: no write counted by `change_count()`, nothing
   in snapshots, backups or exports, no schema step.
3. Errors are recorded even when no vault is open, the vault is locked or it fails to open.
4. One implementation for every front end (macOS/iOS, Linux, Windows, Android).
5. Bounded size and age on disk, also when one error repeats on every poll.
6. Logging never becomes a new source of errors shown to the user.

## Decision

### Principle: no displayed error without a log entry

Every error a front end shows to the user (toast, alert, dialog, inline message,
settings status) is also recorded in the application log, unless it is already recorded
in the Abrufprotokoll. The same applies to warnings the core handles on its own and
currently prints to `stderr` (failed safety backup, recovered connection). Successful or
empty background runs are not logged.

### `sync_log` and `app_log` stay separate

`sync_log` remains the log of bank fetches and imports, in the vault, unchanged.
`app_log` holds everything else: vault sync and merge, backups, vault lifecycle, key
sync, other operational errors. A bank fetch error is written to `sync_log` only.

### Stored per device, outside the vault

`app_log` is a plain file in the app's own data directory, next to the vault file
and never inside a synced folder. It is not encrypted. It is never synced, merged,
written into snapshots or backups, or exported with the vault. Writing it does not
touch the vault connection.

The file is created owner-only (`0600` on Unix), never opened through a symbolic link,
and rewritten through a temporary file and an atomic rename.

### The core owns the log

`girocrab-core` provides the whole log behind a small API: front ends pass the
directory once at start, then record entries with a source and a message and read
entries back. Format, sanitizing, limits and deduplication are implemented once in the
core. Front ends do not write the file themselves.

### Sanitized before writing, again before reporting

Each entry holds a timestamp, a fixed source identifier (e.g. `vault_sync`, `backup`),
a short error kind where one exists, the message, a repeat count and the first and last
time seen. There are no free-form context fields.

The message passes the public-report sanitizer before it is written, without known
terms: secrets, tokens, IBANs, e-mail addresses, amounts, URL paths, phone numbers and
long digit runs are removed even when no vault is open. Before a bug report includes the
log, it is sanitized again with the open vault's known terms, as `sync_log` is today.

### Bounded and deduplicated

The log keeps only recent entries, like a ring buffer: on each write, entries over a
maximum count or a maximum age are dropped, oldest first, and each message is cut to a
maximum length. An entry with the same source, kind and message as an existing one
updates that entry's count and last-seen time instead of adding a new one.
The limits are constants in the core (initially 500 entries, 30 days, 2,000 characters
per message).

### Logging fails silently

A write or read failure of `app_log` is never shown to the user and never logged
again. It does not change the outcome of the operation that produced the error.

### Included in bug reports

The in-app bug report includes `app_log` by default, next to `sync_log`: sanitized,
visible in the preview, and removable by the user before sending like the existing
log section.

## Not covered

A viewer for `app_log` in the app, log levels below warnings, and crash reporting.
Collecting logs from other devices: each device reports its own log.

## Alternatives considered

- **A table in the vault** (option 1 in #2171): encrypted with the vault key, but
  unavailable while locked or broken, counted by `change_count()` (sync loop) and copied
  into snapshots even when excluded from merge. Fails drivers 2 and 3.
- **Reusing `sync_log`** (option 3): same storage constraints as a vault table, and it
  mixes application errors into the fetch log that users read per bank connection.
- **Platform logging only** (`os.Logger`, `stderr`, logcat): no common format, not
  readable back on every platform, not included in reports. Fails driver 4.
- **A separately encrypted file:** needs its own key and key storage on every
  platform, and a broken key store would hide the errors about it. Sanitizing before
  writing already keeps personal data out of the file.
- **A local SQLite database outside the vault:** queries and transactions bring no
  benefit for a few hundred entries, while a schema needs its own migrations.

## Consequences

Sync and vault errors become traceable after the fact and arrive in bug reports.
The log works before unlock and when the vault cannot be opened.

The file is readable by anyone with access to the user account. Its safety rests on
the sanitizer: a gap there would put data on disk unencrypted. Limits keep the exposure
small, and every new source needs a sanitizer test for the data it may carry. Each front
end has to route its displayed errors through the core API; errors that bypass it stay
invisible, as today.

Revisit this decision if the log must hold data that cannot be sanitized (e.g. bank
payloads for debugging), or if it must be shared between devices.

## Confirmation

Core unit tests cover sanitizing before the write (secrets, IBANs, amounts, URLs),
deduplication, trimming by count and age, owner-only creation and refusal of symbolic
links, and that recording an entry leaves `Vault::change_count()` unchanged. Bug report
tests cover the second sanitizing pass with known terms. Reviews check that a new
user-visible error path records to `app_log`.
