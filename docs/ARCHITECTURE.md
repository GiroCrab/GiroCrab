# Architecture notes

The reasons behind lasting decisions (alternatives, accepted trade-offs) are recorded as
[architecture decision records](adr/README.md).

## Schema & migrations

The vault is a SQLCipher database. Its schema is versioned in
`girocrab-core/src/schema.rs`: `PRAGMA user_version` counts the steps a vault has run,
and `migrate` runs the missing ones in a single transaction.

| Version | Step |
|---------|------|
| 1 | `BASELINE`: the complete schema of a new vault |
| 2–8 | empty – vaults from before #206 carry these numbers, reached through probes |
| 9 | `repair_to_v8`: the old probe-based setup, run once, so every vault ends up identical |
| 10 | opening balances (#212) |
| 11 | `sync_log`: the Abrufprotokoll (#238), local to the device |
| 12 | SEPA references of a booking (end-to-end id, mandate reference, creditor id) |
| 13 | tangible assets (`asset_items`, quantities, values, prices) |
| 14 | `security_transactions`: orders and distributions of depots, extra `holdings` columns |
| 15 | product ids of an order's items (#354) |
| 16 | asset classification (#351, `docs/asset-classification.md`) |
| 17 | planned transfers |
| 18 | standing orders |
| 19 | repair of step 15 for vaults of development builds |
| 20 | mandates and creditor ids |
| 21 | kind of a planned transfer (credit / debit) |
| 22 | return acknowledgement of a mandate |
| 23 | booking tags (#228) |
| 24 | a rule restricted to several accounts (#562) |
| 25 | index `transactions(amount, date)` |
| 26 | native currency of a depot position and its prices (#625) |
| 27 | built-in category and account-group identities (#678) |
| 28 | rules that set tags (#580): `rules.tag_uuids`, `rules.category_id` nullable |
| 29 | `depot_values`: value history of securities depots |
| 30 | `tx_date_id` also covers `deleted_ms`, `account_id` and `category_id` (counts and period sums from the index) |
| 31 | `booking_documents.seen_at`: read status of documents; the document list index carries the column, a partial index finds the unread ones |
| 32 | `accounts.note` / `note_ms`: the account note syncs like the name (#980); moves the setting `account.note.<id>` onto the account |
| 33 | `hidden_recipients`: IBANs left out of the transfer suggestions (#978); index `tx_recipients` over the outgoing bookings with an IBAN |
| 34 | `accounts.include_in_total` / `total_ms`: per-account switch for the totals (#337); existing order accounts start excluded |
| 35 | `merchant_switches`, `custom_merchants`: merchant recognition settings and own merchants, both merged (#1373) |
| 36 | `accounts.bank_label` / `bank_label_ms`: per-account bank label (#1467) |
| 37 | one sidebar section per account kind (#1003): accounts of the old section "Giro & Tagesgeld" move by `accounts.kind` |
| 38 | repair (#998): accounts an import archived because of a cancelled refresh are active again, marked in `accounts.archive_unknown` |
| 39 | `transaction_splits.uuid` / `position`: stable split-part identities, deterministic UUIDv5 backfill (#714) |
| 40 | `refund_links`: refund links between bookings or split parts (#714) |
| 41 | `transactions.date_ms`: edit stamp of a manual booking's date, synced on its own (#714); for an Enable Banking booking the day the bank gave it when last listed; a sync keeps the later day of the two devices (#4051) |
| 42 | `accounts.last_fetch_unix`: last single-account fetch timestamp (#1716) |
| 43 | `planned_transfers.settled_ms`: settled scheduled orders (NULL = open), date index over `(execution_date, settled_ms)` (#1900) |
| 44 | offline loan compatibility (#1970): older readers must refuse vaults whose offline loans they cannot reconcile. No tables change. |
| 45 | `offline_loan_payments` (#1970): source links between original bookings and mirrored principal payments, and `offline_loan_source_moves` for booking replacements. |
| 46 | crypto holdings (#1836): `crypto_positions` (ticker, quantity, purchase price per unit; merged by uuid, newest edit wins) and `crypto_prices` (the last EUR price per ticker). The positions are written into `holdings` of their depot. |
| 47 | Replace the unique live sibling-name index with a lookup index. Separate category UUIDs can share a name. Older schema-aware clients refuse the upgraded snapshot before merging it. |
| 48 | `categories.role` / `role_ms`: financial role of a category, inherited down the tree (#931); seeded with stamp 0: `investment`/`loan`/`neutral` only where `builtin_role` decided the classification before, plus the defaults `income` (top-level `Einnahmen`) and `salary` (`Gehalt`), which change no classification yet |
| 49 | sync stamps for the account kind, owner and original loan amount (#2164): `accounts.kind_ms`, `owner_ms` and `initial_balance_ms`. A user edit of these fields reaches the other devices; the newer edit wins, an equal stamp the larger value (a cleared amount counts as the smaller one), 0 = not edited yet. Also drops the unique category sibling-name index again, for vaults of development builds that numbered this step 47. |
| 50 | repair (#1715, #2114): a booking a FinTS account stored twice, under its MT940 id (`c…`) and its camt id (`camt:…`), becomes one row: the MT940 row is soft-deleted, newer edits move by their stamps. Both stay when the MT940 row carries data the repair cannot move (split parts or a newer removal of them, documents, refund links, offline-loan payments) or when a camt document delivered the `c…` row as a booking of its own (#2404); loan and securities links move to the camt row. No tables change. |
| 51 | linked receipts (#590): `document_links`, references to documents kept outside the vault (URL, title, date; the address is never fetched), merged by `uuid`, newest edit wins, deletions stay as tombstones; `folded_bookings`, the device-local record of which copy took over a folded booking |
| 52 | own account kind Bestellkonto (#337): existing accounts of the amazon-orders connector become `kind = 'order'` and move to their section "Bestellkonten"; symbol and total switch choices stay |
| 53 | `transactions.amount_ms`: stamp of a corrected imported order/refund amount, so a correction syncs on its own (#337) |
| 54 | `transactions.advanzia_hold_ms`: revision of the card reservation's open or withdrawn state, separate from an explicit deletion (#2284) |
| 55 | crypto purchase prices unrounded (#1836): `crypto_positions.purchase_price_eur` (filled from the whole cents of `purchase_price_cents`, which is no longer read). |
| 56 | `accounts.credit_limit_cents`: credit line a card issuer reports, device-local (#1143) |
| 57 | loan links on split parts (#2345): `loan_links.part_uuid` (`''` = whole booking), `updated_ms` sync stamp, primary key `(transaction_id, part_uuid)` |
| 58 | repair (#2610): like 50 for the pairs it missed because the MT940 row carries the SEPA purpose code in front of its purpose (`OTHR text`, camt: `text` with `purpose_code` `OTHR`, #2278). Only pairs whose purposes match once that code is removed; two real, identical bookings with the same purpose stay (#2404). No tables change. |
| 59 | `loan_conditions`: terms per loan account (rate, repayment rate or monthly payment, end of the fixed-rate period), stamped by `updated_ms`; on merge the newer stamp wins per account (#2247) |
| 60 | `accounts.available_credit_cents`: amount the bank reports as still available on a card, device-local (#2626) |
| 61 | `accounts.iban_ms`: sync stamp of an IBAN the user entered because the bank delivers none (#2607); 0 = from the bank or import |
| 62 | Last bank-reported balance with retrieval time, date and currency for vault sync (#2602). Imports and derived balances do not create an observation. |
| 63 | income roles (#931, ADR 0003): the topmost categories without a role of their own and without a user choice that took in more than they paid out, per currency (split parts by their own category), get `role = 'income'` with stamp 0. Sub-categories with a role of their own are not counted and never written. No tables change. |
| 64 | derived card balance flag: `accounts.card_balance_derived` (device-local, default `0`) marks a credit card balance derived from open bookings in `store_fetch` so a later sync without a balance refreshes only derived values and never overwrites a bank-reported balance. |
| 65 | repair of step 50 (#2404): a camt document can deliver identical bookings where only one carries the bank reference (ING reuses it, #445); the others get content ids like MT940 rows, and step 50 as shipped deleted them. Replays step 50 as it is now on the rows that step compared: a deleted `c…` row comes back when its unit proves more bookings than live rows (the occurrence a content id names, `n` proves `n + 1` over all value dates; per end-to-end id), or when its end-to-end id differs from the camt row's; the MT940 copy left in its place goes. A row the user merged away by hand (possible duplicates, `merge_possible_duplicate`, #2576: a live row with its text carries the merge time as its lowest edit stamp) stays deleted; once that row's text is edited, in doubt it comes back. `transactions.restored_ms`: > 0 the deletion a row came back from, -1 another `c…` row deleted since step 50 shipped and before this step; in the iCloud merge a row brought back on any device outranks the deletions marked -1, so a device that still holds step 50's deletion cannot delete it again; a deletion made since wins. |
| 66 | Bank connections gain a stored key, a login edit timestamp and creation identities for sync. The migration backfills existing rows, including tombstones, using the pre-upgrade key and creation stamp. Identical legacy values cannot distinguish separate creation events (#2864). |
| 67 | account groups in different parents may share a name (#2627); only siblings stay unique. No tables change: older readers, which combine every same-name pair on merge, must refuse the vault. |
| 68 | tags on split parts (#2773): `transaction_tags.part_uuid` (`''` = whole booking), primary key `(transaction_id, part_uuid, tag_id)`. A split booking's tags move to every one of its parts, so no sum changes; from then on a split booking carries its tags only on its parts. |
| 69 | `tx_date_id` also covers `amount_cents` and `currency` for the ordered booking list and its sums (#3090). |
| 70 | stored documents get what a merge between devices needs (#2124): `booking_documents.uuid` (existing rows derive the same one in every copy of a vault), `content_sha256`, `updated_ms`, `seen_ms`; table `document_tombstones` keeps identity, file hash and `source_url` of a deleted document; merged by `documents::merge`. |
| 71 | `savings_terms`: nominal rate, interval and start date of the automatic interest credits of an offline savings account (#1785); newest edit wins on merge, switching it off stays as a tombstone |
| 72 | `loan_match_rules`: search expression of a bank or offline loan account (rule syntax; a manual loan keeps its own in `loan_terms`), stamped by `updated_ms`; on merge the newer stamp wins per account, a folded twin hands its row to the bank account (#3376) |
| 73 | repair (#3575): a Vorabpauschale of Trade Republic stored as a dividend (its value the charge plus the same charge as tax) becomes the tax line a fresh import writes, worth the charge; one without a charge is deleted. `changed_ms` is stamped, so the merge carries the repair |
| 74 | scheduled transfers the bank reports (HKCSB): `planned_transfers.bank_order_id` (the bank's order id, `''` = not numbered yet), `can_change` and `can_delete`; a vault merge takes them over only where the row has no order id yet |
| 75 | disables the untouched legacy "Saveback & Round up" starter rule (`enabled = 0`, keeping `updated_ms = 0` and `deleted_ms IS NULL` for sync safety; only when category name and `builtin_role` are still `"Saveback & Round up"`) and, once all schema steps finish, re-evaluates only bookings placed by that rule (`category_source = 'rule'`, non-archived accounts, preserving existing `category_ms` values without advancing them) (#3247). |
| 76 | `security_symbols`: ticker symbol per ISIN, apart from the holdings so that it survives every fetch and counts for all depots; newest change wins on merge, removing it stays as an empty symbol (`docs/DEPOT_DATENMODELL.md`) |
| 77 | `security_prices`: price per ISIN, day and source (manual, import, service, bank) in millionths of the currency unit; `units_date` is the day whose units (splits) the price is in, empty = unknown; per `(key, date, source)` the newest import wins on merge, a removed price stays as 0 (`docs/DEPOT_DATENMODELL.md`) |
| 78 | `advanzia_hold_matches`: syncs completed metadata transfers by remapped booking IDs and preserves explicitly edited fields (#3355) |
| 79 | distinguish the initial Advanzia category revision from later sync copies, and identify inherited notes for collision rollback (#3355) |
| 80 | track inherited Advanzia categories and explicit clears on holds independently of rule results (#3355) |
| 81 | No table change: marks vaults that can hold counter-booking rules (#3510), so builds that would read one as a keyword rule refuse to open or merge them |
| 82 | `transaction_splits.tags_ms`: edit stamp of one part's tags (#2773); NULL = the booking's `tags_ms` |
| 83 | `hidden_part_tags`: tags and edit stamp of entries a booking does not show at the moment (removed parts; the whole booking while it is split), so a merge in any order still knows them (#3974) |
| 84 | `mandate_deletions.last_collected` and `collected_ms` (the deletion it belongs to): a deleted mandate that a merge brings back is still known as collected |
| 85 | `document_sources`: further bank `source_url`s of a stored document whose content a fetch finds already stored (#4111; written from #4212 on); deleted with the document, not merged |
| 86 | investment roles (#3667): a category nobody chose a role for (or chose to inherit one) that counts as consumption by default and whose bookings all count as investments gets `role = 'investment'`; so does one known by name as a securities category, also in place of an automatic income role. A category with other bookings keeps the role it had, also below one that changed. Stamp 0, so any choice on another device wins |
| 87 | explicit unknown balance on newly created accounts: `accounts.balance_unknown` (0 = known/preserved, 1 = no balance was ever reported) |
| 88+ | future changes; the tables of securities depots are described in `docs/DEPOT_DATENMODELL.md` |

**Changing the schema**

1. Append a step to `STEPS` (SQL, or a hook for Rust logic such as backfills). Never edit or
   reorder an existing step: vaults in the wild have already run it. Describe the step in the
   module comment of `schema.rs` and in the table above, and move the "future changes" row on
   (`scripts/lint-schema-docs.sh`, CI).
2. Run `cargo run -q -p girocrab-core --example make_fixture_vault`. It writes
   `girocrab-core/tests/fixtures/vault-v{N}.girocrab`; commit it. Never regenerate or edit an
   older fixture – each stands for vaults written by that version.
3. `cargo test -q -p girocrab-core --test schema_fixtures` writes `fixtures/schema-v{N}.sql`
   (normalised `sqlite_master`) on first run. Review and commit it, too. Every fixture vault must
   open and end up with exactly the schema of a fresh vault.

**How a vault opens** (`Vault::migrate`)

1. Key check (`SELECT … FROM sqlite_master`); a wrong key is `CoreError::WrongKey`, which makes
   `Vault::open` try the next `cipher_compatibility` mode.
2. Downgrade guard: `user_version` above this build's `SCHEMA_VERSION` →
   `CoreError::SchemaTooNew`, before anything is written. The file stays untouched. The same
   applies to the peer file in an iCloud snapshot merge. Builds from before #206 have no guard.
3. `foreign_keys` / `journal_mode = WAL` (both no-ops inside a transaction).
4. All pending steps run in **one** transaction, which also sets `user_version`. If a step
   fails, nothing changes.

The snapshot export (`write_snapshot`) stamps `user_version = SCHEMA_VERSION` on the copy.

**Rules of thumb**

- Counts filter `deleted_ms IS NULL`: indexes used by count queries must cover that column.
- Index changes are a migration step, not a probe that runs on every open.
- Data repairs that must run on every open (e.g. `fill_missing_uuids`) are called from
  `Vault::open` directly, not from the schema steps.

## Vault modules

`Vault` is one object (one SQLCipher connection behind a mutex) with many feature modules. Each
module adds its own methods to it and reaches the database through `self.db()`.

- `vault.rs` only opens, keys, migrates and snapshots the vault (`open`, `rekey`,
  `write_snapshot`, `checkpoint`, `is_empty`) and holds the schema constants.
- Feature SQL lives in the module of its feature, never in `vault.rs`:

  | Module | Feature |
  |--------|---------|
  | `vault/accounts.rs` | bank logins, accounts, account groups, holdings, balance history |
  | `vault/bookings.rs` | booking list (filter, paging, enrichment), booking edits, CSV export |
  | `vault/categories.rs` | category tree |
  | `vault/rules.rs` | pattern and expression rules |
  | `vault/settings.rs` | settings and `KNOWN_SETTINGS` |
  | `vault/merge.rs` | merging a peer snapshot or another vault file |
  | `refunds.rs`, `refunds/` | UUID endpoint resolution, allocation, link API, suggestions and full-row link merge |
  | `loans.rs`, `planning.rs`, `documents.rs`, `insights.rs`, `connectors/*.rs`, `importers/*.rs`, … | their feature |

- A feature module has at most one `#[uniffi::export] impl Vault` (the Swift API) and one plain
  `impl Vault` (helpers taking `&Connection`, for use inside other transactions). Helpers are
  private unless another module calls them; prefer `pub(super)` inside `vault/` over `pub(crate)`.
- Free functions for Swift are exported only from `ffi.rs`, as wrappers that forward to the
  feature module (`scripts/lint-ffi-exports.sh`, CI). Elsewhere `#[uniffi::export]` marks only
  `impl` blocks of exported objects and callback traits.
- Only the core (libc) and `girocrab-pipe` (Win32 pipe security) deny `unsafe_code`
  instead of forbidding it. `scripts/lint-no-obfuscation.sh` (CI) allows only their
  respective `src/sys.rs` to lift that restriction. The script also keeps
  processes, embedded files other than `data/` and dynamic loading out of the core and
  Base64/hex decoding out of the payment path. Two checks back its text patterns: `clippy.toml`
  bans process and loader calls by resolved path, and `--compiled` (CI) lists the files and
  environment variables the compiler read for the library.
- Modules under `vault/` are children of `vault`, so they see its private fields and helpers
  (`kept_key`, `migrate`). Other modules use `Vault::db()` only.
- Tests sit in the module whose code they exercise.
- A new feature gets a new module. Don't add another section to an existing file.

## Refund links

Refund links are stored independently of bank bookings and user splits. Split
parts have durable UUIDs; their display position is not an endpoint identity.
`planning/split_ids.rs` implements migration 39; step 40 in `schema.rs` creates `refund_links`. `planning.rs` preserves kept
UUIDs, and the split and twin merge paths retain them.

`refunds.rs` resolves endpoints and allocates capacity in creation order (`created_ms`, then sync identity as tie-break);
`refunds/store.rs` merges complete link rows after exact booking-id mapping,
including import take-overs. Local edits and deletions keep original link keys
and stamps. Split replacement inherits a referenced UUID only for an unambiguous
same-amount replacement in the same edit; resolution is exact-UUID only.
Import remaps retain moved tombstones and source-key provenance so a later user
unlink suppresses the moved row at read time. Merge remains full-row LWW.
`refunds/api.rs` exposes link/unlink and compare-and-set restore. Allocation is
cached by vault data revision, not persisted as additional financial truth.

Links are documentation only: no report reads them; allocated cents appear
only as row markers, in the refund card and in the assignment dialog.

See [ADR 0004](adr/0004-refund-links.md) for the rules, rejected
alternatives and test evidence, and the [refund UI guide](ERSTATTUNGEN_UI.md)
for platform entry points and privacy behavior.

Manual bookings in offline accounts merge amount and split vector atomically
under `splits_ms`, with a deterministic value tie-break. Bank booking amounts
keep their existing merge semantics. The manual amount unit needs no schema step.
