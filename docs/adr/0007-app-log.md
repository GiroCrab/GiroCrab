# 0007 – Application log outside the vault

**Status** · Accepted\
**Date** · 2026-11-30\
**Discussion** · [#2171](https://github.com/GiroCrab/GiroCrab/issues/2171), [#2206](https://github.com/GiroCrab/GiroCrab/pull/2206)

## Context

Errors from vault sync, safety backups, unlocking, recovery and key sync can
disappear from the UI on the next poll or restart. Some Core warnings only reach
a platform logger or `stderr`. Bug reports can therefore lack the diagnostics
needed to explain an intermittent failure.

The Abrufprotokoll ([`sync_log`](../../girocrab-core/src/sync_log.rs#L344)) records
bank fetches and imports inside the vault. Recording there requires access to the
vault and increments [`Vault::change_count()`](../../girocrab-core/src/vault.rs#L579).
The app uses that counter to detect local changes for sync, so recording a vault
sync failure there could schedule another sync.

## Decision drivers

1. Keep personal and financial data out of plaintext storage.
2. Record failures before unlock and when the vault cannot be opened.
3. Keep logging independent of the vault schema, change counter and snapshots.
4. Apply the same privacy policy on every platform.
5. Bound the log's size and retention. Keep logging failures from affecting the
   operation being logged.

## Decision

### Separate application diagnostics from bank fetches

The Core owns a per-device application log called `app_log`. It records errors
the app presents to the user and internal operational warnings such as failed
safety backups and interrupted vault syncs. The Abrufprotokoll continues to
record bank fetches and imports. Events already recorded there need no duplicate
in `app_log`.

### The Core controls what reaches disk

Callers identify a Core-defined diagnostic event and provide only the structured
details that event accepts. The event preserves the operation, failed step,
severity and available facts such as schema versions or error codes. Its message
describes the observed failure when the cause is uncertain. The Core renders
the message from those details and applies the full public-report sanitizer
before writing. Raw error text, bank responses and user-entered text are outside
this input contract. A pattern-based sanitizer cannot reliably identify arbitrary
names or account labels without the vault's known terms.

The log is an unencrypted file in the app's local data directory, outside synced
folders. The Core limits access to the current user, refuses symbolic links and
replaces the file atomically. The log stays outside GiroCrab's vault snapshots,
backups and exports. Reading or writing it requires no vault key and does not
change the vault. Log failures are silent and do not change the result of the
operation being logged.

### Delete the app log when the vault is reset, deleted or replaced

Resetting, deleting or replacing the vault deletes the entire `app_log` on the
device. Logging remains available during vault changes, including failures that
leave the app without an open vault.

### Retention and disclosure

The log keeps up to 500 entries, with up to 2,000 characters per message. Repeated
events with the same stable diagnostic details update the repeat count and
`last_seen`. The 30-day retention window runs from `last_seen`, which also
determines which entries are evicted first at the count limit. The Core prunes
expired entries on startup and on writes. Report reads also filter expired
entries. Expired entries can remain on disk while the app is closed.

With an unlocked vault, reports include `app_log` by default after a second
sanitization pass with that vault's known terms. The report preview lets the
user remove the log before sending. Without an unlocked vault, the log is
unchecked by default and the preview explains that the second pass is
unavailable. The user can explicitly include the log in that case.

In demo mode, reports never read the device's log. They contain invented entries,
each marked as demo.

## Alternatives considered

- **An encrypted vault table or reuse of `sync_log`.** Vault encryption protects
  the file, but access depends on unlock and writes affect the change counter
  and snapshots.
- **Platform logging only.** Platform loggers work before unlock, but provide
  no common way to read diagnostics back and include them in bug reports.
- **A separately encrypted local file.** This needs a separate key lifecycle
  on every platform. Depending on an available key can hide errors from the
  very failures the log is intended to diagnose.
- **A local database outside the vault.** A database would provide query and
  transaction facilities at the cost of a separate schema and migrations.
  The bounded log does not require those facilities.
- **Accept free-form errors and sanitize them centrally.** This would preserve
  more context, but the write-time sanitizer cannot identify all personal
  terms without vault context. Restricting the Core's inputs reduces what can
  reach the plaintext file.

## Consequences

Vault and backup failures become available for later diagnosis even if they
occur before unlock. The Core must define the safe diagnostic details for each
new event. Some original error detail will be lost. Resetting, deleting or
replacing the vault clears the app's diagnostic history on the device.

Revisit this decision if diagnostics need to include raw provider data or be
shared between devices.

## Confirmation

Verify that supported events can be recorded while the vault is locked or
unavailable without changing `Vault::change_count()`, and that rendered messages
are sanitized and bounded before storage. Verify retention by last occurrence
and exclusion of expired entries from reports. Check that reset, deletion and
replacement clear `app_log`, and verify report inclusion defaults with and
without an unlocked vault.
