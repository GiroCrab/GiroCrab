# 0010 – Sync transports in the core

**Status** · Proposed\
**Date** · 2026-12-15\
**Discussion** · #3111, #2024

## Context

A vault is synced between devices as one encrypted snapshot per device
(`tresor-<device-uuid>.girocrab`, plus the transition file `tresor.girocrab` of
older app versions) in a place every device can reach. Today that place is the
user's own iCloud Drive container or a folder the user chose
([sync notes](../SYNC_ABGLEICH.md)).

The rules — which files are listed and read, when a peer is merged, what is
written and in which order — live in the Apple client (`CloudSyncManager`,
`SyncFolder` under `GiroCrabApp/Sources/GiroCrabUI/`). Only the snapshot format
and the merge itself are in the core (`Vault::write_snapshot`,
`Vault::merge_peer_snapshot`, `girocrab-core/src/vault/merge.rs`). The other
clients (Android, Linux, Windows) do not sync at all; each of them would
otherwise build its own copy of those rules.

#2024 decided on 2026-12-06 to show the folder sync as equal to iCloud Drive in
UI and documentation, and to leave further transports for after 1.0.0 — with a
short ADR first: transport in the clients, or shared Rust code behind a small
interface. #3111 holds a proof of concept for WebDAV whose second and third
patches move the engine and the folder place into the core (review in #3111).

Two facts shape the options. First, iOS has no way to run a background daemon or
to mount a network share, and Finder and the Files app do not keep such shares
open (#2024). Second, the core is compiled once into every client and exported
through UniFFI, so a "plugin" cannot be code loaded at runtime; it can only be a
module compiled into the core behind a shared interface — the pattern of
[ADR 0001](0001-connector-architecture.md) for bank connectors.

## Decision drivers

1. The sync rules exist once, not once per client.
2. It works on every platform, including iOS, inside the app sandbox.
3. No credentials in the core: each platform's secret store holds them, the core
   receives them per call.
4. Buildable for iOS and Android: no C library added, and a build does not carry
   transports it does not use.
5. Standard or self-hostable protocols first: WebDAV, S3-compatible object
   storage, SFTP; the existing folder (local or iCloud Drive) stays equal.
6. Each transport stays small and testable against a local server; adding one
   needs no new binding function in the clients.
7. Backward compatible: existing folder sync and the transition file keep
   working for users and older app versions.

## Decision

- **The engine is in the core.** One function separates the rules from the
  place: list → merge each peer that this state has not merged yet → write this
  device's snapshot. Snapshot format and merge stay `Vault::write_snapshot` and
  `Vault::merge_peer_snapshot`. A vault that never had an account writes
  nothing. Each run takes an optional remote key, for a vault key pasted from
  another device. A peer that fails with `WrongKey` is merged with
  `Vault::merge_other_vault` and that key when one is passed; without a key it
  counts as unreadable. A peer with a newer schema also counts as unreadable and
  is tried again after an update. What a client has to remember is one `SyncState`
  (merged and unreadable files by tag), handed in and returned with each run;
  the core keeps nothing between runs.
- **The folder place also writes the transition file.** After the device
  snapshot, it replaces `tresor.girocrab` only when that file is absent with no
  iCloud placeholder, or when it is downloaded and its modification date equals
  the value merged in this run. Other places do not write it. A failed transition
  write does not fail the run.
- **A place is a module of the core behind one small trait**: list, get, put,
  remove, plus waiting for files of other devices that are still being fetched.
  The trait and its file operations are not exported through UniFFI, so a client
  cannot call them and cannot bypass the order.
- **Selection happens in the core.** Places are chosen by a configuration value
  in the core (one entry point, not one exported function per transport),
  following [ADR 0001](0001-connector-architecture.md): a trait, a factory in
  the core, the client passes the configuration only. The exact shape — a
  function with a configuration enum or a session object — is settled in the
  first implementation pull request.
- **In scope**: WebDAV (RFC 4918), S3-compatible object storage, SFTP, and the
  existing folder place — a local folder or iCloud Drive, the legacy path, with
  `FolderPlatform` as a foreign trait from the client for what only the
  operating system can do (request an iCloud download, read and write under file
  coordination).
- **Not in scope**: APIs of proprietary clouds (Google Drive, Dropbox, OneDrive,
  pCloud) and peer-to-peer tools such as Syncthing. They have no storage
  endpoint; their interface is a folder, which is the folder place — and there
  is no daemon on iOS.
- **In the clients**: credentials (Keychain, Keystore, Secret Service), the
  certificate fingerprint decision and its pinning, connection test, error
  display, and when a run happens.
- **Only encrypted snapshots leave the device.** No key material reaches the
  place.
- **State and settings are per device.** `SyncState` and the not-secret address
  settings (host, port, directory, TLS, pin) are device-local and not part of
  the merge.
- **Libraries** (checked on crates.io, 2026-12-15; to be checked again when the
  transport is built):
  - WebDAV: own client on `reqwest` + `roxmltree` as in #3111. The requirements
    are specific anyway: certificate pinning through rustls, redirects disabled
    (a redirect would send password and snapshot elsewhere), upload as a
    temporary file plus `MOVE`. `reqwest_dav` 0.4.0 still pulls `digest_auth`
    0.3.1 (May 2023, on `http` 0.2) and can be reconsidered when it uses
    `digest_auth` 0.4 (published 2026-12-02).
  - S3: `s3` 0.2.3 (Apache-2.0, signs SigV4 itself) or own SigV4 on `reqwest`;
    `aws-sdk-s3` is too heavy for a client; `object_store` and `opendal` put a
    second abstraction in front of the core's.
  - SFTP: `russh` 0.66 with `russh-sftp` 4.0 (pure Rust); not `ssh2`/libssh2.
  - A new dependency gets its entry in `THIRD_PARTY_NOTICES.md` (#2024).

## Open questions

Left to the first implementation pull request; the leaning this draft takes:

1. **Entry point**: one exported function with a configuration enum, or a
   session object like bank syncs. Leaning: one entry point.
2. **Where `SyncState` and the not-secret settings live**: in the clients, or in
   the core's vault settings (`set_setting`). Leaning: the vault settings — per
   device, not merged, one copy instead of four. The password never moves.
3. **One run at a time**: whether the core serialises runs per vault instead of
   leaving it to each client. Leaning: the core.
4. **Plain HTTP**: whether the core demands an explicit flag for a WebDAV
   connection without TLS (today the client decides and warns). Leaning: an
   explicit flag in the configuration.
5. **Authentication**: Basic for WebDAV (Digest only if a server needs it), keys
   or password for SFTP, SigV4 keys for S3.

## Not covered

- When a client syncs (at start, in the foreground, after a change) and how it
  asks for another device's vault key.
- Sharing one vault folder between several people.
- The settings and certificate confirmation UI.
- Uploading documents into the vault.

## Alternatives considered

- **Transport in the clients** (#3111 patch 1; the option #2024 weighed). Closest
  to the existing Apple code, but the rules would be written once per client:
  four implementations of order, state, certificate handling and error paths
  (drivers 1, 2, 6). Rejected.
- **Engine stays in the Apple client, core keeps only merge.** Nothing to move
  for Apple, nothing gained for the other clients (driver 1). Rejected.
- **Core module with exported upload/download calls.** A client would call them
  directly and skip merge and state (drivers 1, 6). Rejected.
- **Only folder sync; network places through a mounted share or a sync tool**
  (Syncthing, Nextcloud client, rclone). Works on the desktop and is what the
  folder place is for; not on iOS, where there is no mount and no daemon
  (driver 2, #2024). An option, not the only way — and it needs no core code.
- **Proprietary cloud APIs.** OAuth, an app registration and a review per
  provider, and against the purpose of the feature: the vault need not live in
  someone else's cloud. iCloud stays reachable through the folder place and the
  iCloud keychain. Rejected.
- **A generic storage library (`opendal`, `object_store`) as the place
  interface.** Many services for little code, but their own abstraction comes
  before the core's, with a large dependency tree (driver 4). Revisit if several
  cloud services are ever wanted.
- **A ready WebDAV crate (`reqwest_dav`).** Less code, but no certificate
  pinning, no control over redirects and an old `digest_auth` today. Revisit
  after a release that uses `digest_auth` 0.4.

## Consequences

- A new transport is a module, tests and a configuration case in the core;
  clients get it through the existing bindings. Their work stays: settings UI,
  credential storage, certificate confirmation, error texts.
- The core gains network code for sync (it has it for bank connectors already).
  Review looks at TLS, pinning and what leaves the device.
- Optional transports sit behind Cargo features, so a build does not carry an
  HTTP client and an XML parser it does not use (driver 4).
- Until the Apple client is switched over, the Swift engine and the core engine
  exist side by side; the switch belongs to the first pull request that lands
  (patch 3 of #3111 moves the folder engine too).
- Re-evaluate if a transport needs an interactive session (a second factor
  during a sync), if the Cargo feature matrix becomes hard to test, or if a
  place wants to store more than one file per device.

## Confirmation

- `cargo test -p girocrab-core` covers the engine with a fake place and each
  transport against a local test server (as in #3111: engine 6, folder 5, WebDAV
  11 tests).
- CI runs `cargo fmt`, `clippy -D warnings` and the tests on every pull request;
  `scripts/check-doc-links.sh` checks the relative links in this file.
- A pull request that exports the file operations of a place through UniFFI, or
  that implements sync rules in a client again, is a review finding that points
  at this ADR.
- A new transport names its library and its `THIRD_PARTY_NOTICES.md` entry in
  the pull request.
