//! Versioned vault schema (GitHub #206).
//!
//! `PRAGMA user_version` is the number of steps in [`STEPS`] a vault has run.
//! Opening a vault runs the missing steps in order, all in one transaction
//! ([`migrate`]); a vault with a higher version than this build
//! knows is refused with [`CoreError::SchemaTooNew`] and left untouched.
//!
//! - 1: the complete schema for a new vault ([`BASELINE`]).
//! - 2–8: empty. Vaults written before #206 carry these numbers but reached
//!   them through idempotent probes, so their schema may lack pieces.
//! - 9: [`repair_to_v8`] runs those probes once more, so every vault ends up
//!   with the same schema whatever its history (no-op on a new vault).
//! - 10: opening balances (#212): table `opening_balances` and
//!   `accounts.balance_derived`.
//! - 11: sync log (#238): table `sync_log`, local to the device.
//! - 12: SEPA references on bookings: `end_to_end_id`, `mandate_id`, `creditor_id`.
//! - 13: Sachwerte (#87): items, dated quantities and values, metal prices.
//! - 14: securities transactions (#314): table `security_transactions`, extra
//!   position fields on `holdings` (previous day, profit/loss, custody type).
//! - 15: item references on bookings (#354): `transactions.item_refs`, the
//!   product ids (ASIN) of an Amazon order, one entry per item.
//! - 16: asset classification (#351): persistent per-field user overrides and local holding metadata.
//! - 17: scheduled transfers (#240): table `planned_transfers`.
//! - 18: standing orders (#239): table `standing_orders`, replaced per fetch.
//! - 19: repair: vaults that an early draft of the scheduled transfers had migrated as "15" skipped
//!   step 15 and lack `transactions.item_refs`; adds it when missing.
//! - 20: direct debit mandates and creditor IDs (#143): tables `mandates`, `creditor_ids`,
//!   `mandate_deletions` (marks for the vault merge).
//! - 21: `planned_transfers.kind` (#143): `transfer` or `debit` (submitted collection, incoming).
//! - 22: `mandates.returns_ack` (#143): returns acknowledged up to this date.
//! - 23: tags on bookings (#228): tables `tags`, `transaction_tags` and the
//!   edit stamp `transactions.tags_ms`.
//! - 24: rules for several accounts (#562): table `rule_accounts`; `rules.account_id` mirrors the
//!   lowest id of the set (foreign key / older readers), the table is the source of truth.
//! - 25: index `tx_amount_date`: the payment-service transfer pairing
//!   (`vault/transfer_pairs.rs`) looks up counter bookings by amount and date.
//!
//! - 26: native currency of a depot position and its prices (#625): `holdings.currency`, `native_*_cents`.
//! - 27: built-in category and account-group identities, separate from names (#678).
//! - 28: rules that set tags (#580): `rules.tag_uuids`, and `rules.category_id` may be NULL
//!   (a rule that only adds tags); the table is rebuilt for the dropped NOT NULL.
//! - 29: `depot_values`: value of a securities depot per day, one point per fetch.
//! - 30: `tx_date_id` covers `deleted_ms`, `account_id` and `category_id` ([`TX_DATE_ID_COVERING`]).
//! - 31: `booking_documents.seen_at`: read status of documents (NULL = unread); documents that exist
//!   count as read; the list index carries the column, a partial index finds the unread ones.
//! - 32: account notes sync (#980): `accounts.note` / `note_ms` replace the vault setting
//!   `account.note.<id>` ([`account_notes`]).
//! - 33: `hidden_recipients` (#978): IBANs left out of the transfer suggestions; index
//!   `tx_recipients` over the outgoing bookings with an IBAN.
//! - 34: per-account total switch (#337): `accounts.include_in_total` and its
//!   sync stamp `accounts.total_ms`; existing amazon-orders accounts start
//!   excluded (stamp 0, so any explicit user choice wins on sync).
//! - 35: merchant recognition settings (#1373): tables `merchant_switches` (master switch and
//!   switched-off bundled merchants) and `custom_merchants` (own merchants), both merged.
//! - 36: per-account bank label (#1467): `accounts.bank_label` (NULL = the bank
//!   name, `''` = none, else the user's text) and its sync stamp `bank_label_ms`.
//! - 37: one sidebar section per account kind (#1003): the accounts of the old
//!   section "Giro & Tagesgeld" move to Girokonten, Tagesgeld / Sparen, Festgeld, Bargeld
//!   and Zahlungsdienste by `accounts.kind`; the old section is removed.
//! - 38: repair (#998): accounts the MoneyMoney import archived because their last refresh there
//!   was cancelled (`cancel_tsp`) are active again ([`unarchive_cancelled_refreshes`]), marked
//!   in `accounts.archive_unknown` until an import or the user settles their state.
//! - 39: stable split-part identities (#714): `transaction_splits.uuid` (UUIDv5 backfill from
//!   booking identity and content) and `position`.
//! - 40: refund links (#714): `refund_links` between bookings or their split parts.
//! - 41: `transactions.date_ms` (#714): edit stamp of the date of a manual booking, so a date
//!   edit syncs on its own (neither with the text nor with amount and splits). For an Enable
//!   Banking booking: the day the bank gave it when last listed (midnight UTC, #4051).
//! - 42: last single-account fetch (#1716): `accounts.last_fetch_unix` (NULL =
//!   none; the login's `last_sync_unix` still counts for every account).
//! - 43: settled scheduled orders (#1900): `planned_transfers.settled_ms` (NULL = open), date
//!   index over `(execution_date, settled_ms)`.
//! - 44: compatibility fence for offline loans (#1970). Earlier builds cannot
//!   merge manual loan booking edits or recompute their opening balances.
//! - 45: the source links of mirrored offline-loan payments (#1970), mapped through
//!   booking merges and MoneyMoney twin folding.
//! - 46: crypto holdings (#1836): `crypto_positions` (merged by uuid) and
//!   `crypto_prices` (the last EUR price per ticker).
//! - 47: sibling category names may repeat. The schema version prevents older clients
//!   from reading snapshots that can hold separate categories with the same name.
//! - 48: explicit category financial roles (#931): `categories.role` (NULL = inherit from
//!   parent, root default `consumption`) and its sync stamp `categories.role_ms`, seeded
//!   from `categories.builtin_role` with stamp 0 so user edits win on sync
//!   ([`category_roles`]): `investment`, `loan` and `neutral` only where `builtin_role`
//!   decided the classification before; `income` and `salary` as defaults that change no
//!   classification yet.
//! - 49: sync stamps for the account kind, owner and original loan amount (#2164):
//!   `accounts.kind_ms`, `owner_ms` and `initial_balance_ms`; 0 = no user edit yet, so any
//!   edit from another device wins.
//! - 50: repair (#1715, #2114): a booking a FinTS account stored twice, under its MT940 and
//!   its camt id, becomes one row (`connectors::merge_switched_duplicates`). Both stay when
//!   the MT940 row carries data the repair cannot move (split parts or a newer removal of
//!   them, documents, refund links, offline-loan payments), or when a camt document
//!   delivered the `c…` row as a booking of its own (#2404); loan and securities links move
//!   to the camt row.
//! - 51: linked receipts (#590): table `document_links`, references to documents kept outside
//!   the vault (URL, title, date); synced by `uuid`, unlike the files in `booking_documents`.
//!   Plus `folded_bookings`, the device-local record of which copy took over a folded booking.
//! - 52: eigene Kontoart „Bestellkonto" (#337): existing amazon-orders accounts
//!   become `kind = 'order'` (their own sidebar section), keeping symbol and
//!   total switch choices.
//! - 53: field stamp for corrected imported order/refund amounts (#337):
//!   `transactions.amount_ms`.
//! - 54: `transactions.advanzia_hold_ms` (#2284): signed revision of the latest
//!   open (positive) or withdrawn (negative) Advanzia reservation state.
//! - 55: crypto purchase prices unrounded (#1836): `crypto_positions.purchase_price_eur`
//!   replaces the whole cents of `purchase_price_cents`.
//! - 56: credit line of a card (#1143): `accounts.credit_limit_cents`, device-local.
//! - 57: loan links on split parts (#2345): `loan_links.part_uuid` ('' = whole booking),
//!   primary key `(transaction_id, part_uuid)`.
//! - 58: repair (#2610): pairs of step 50 whose MT940 row carries the SEPA purpose code
//!   in front of its purpose (`OTHR text`, camt: `text` with `purpose_code` `OTHR`,
//!   #2278) become one row (`connectors::merge_coded_duplicates`), merged like
//!   step 50. Only pairs whose purposes match once that code is removed.
//! - 59: loan terms (#2247): table `loan_conditions` (rate, repayment rate or monthly
//!   payment, end of the fixed-rate period), stamped by `updated_ms`.
//! - 60: amount still available on a card as the bank reports it (#2626):
//!   `accounts.available_credit_cents`, device-local.
//! - 61: sync stamp for an IBAN the user entered (#2607): `accounts.iban_ms`; 0 = the IBAN
//!   came from the bank or import (or there is none), so only a typed one travels.
//!
//! - 62: last bank-reported account balance and its retrieval time (#2602).
//! - 63: income roles (#931): the topmost categories that nobody gave a role and that took in
//!   more than they paid out, per currency, get `role = 'income'` with stamp 0
//!   ([`income_roles`], `Vault::seed_income_roles`).
//! - 64: explicit marker for a credit card balance derived from open bookings in `store_fetch`:
//!   `accounts.card_balance_derived` (0 = bank/import/unknown, 1 = derived), device-local.
//! - 65: repair of step 50 (#2404): replays step 50 as it is now on the rows the shipped step
//!   compared (`connectors::restore_separate_bookings`): bookings a camt document delivered
//!   more than once come back, and the MT940 copy left in their place goes. A row the user
//!   merged away by hand (`merge_possible_duplicate`, #2576) stays deleted while the booking
//!   kept has its text; once that text is edited, in doubt it comes back.
//!   `transactions.restored_ms`: > 0 the deletion a booking came back from, -1 another `c…` row
//!   deleted since step 50 shipped and before this step. In the iCloud merge a booking brought
//!   back on any device outranks the deletions marked -1, never one made since.
//! - 66: stable bank connection keys, login edit stamps and creation identities (#2864).
//! - 67: account groups in different parents may share a name (#2627). Earlier builds
//!   combine every pair of same-name groups on merge, so the schema version keeps them out.
//! - 68: tags per split part (#2773): `transaction_tags.part_uuid` ('' = whole booking), primary
//!   key `(transaction_id, part_uuid, tag_id)`; a split booking's tags move to every part.
//! - 69: cover list amounts and currencies in `tx_date_id` (#3090).
//! - 70: `booking_documents` gets what a merge between devices needs (#2124): `uuid`,
//!   `content_sha256`, `updated_ms`, `seen_ms`; table `document_tombstones`.
//! - 71: automatic interest for offline savings accounts (#1785): `savings_terms`
//!   (rate, interval, start date; newest edit wins on merge).
//! - 72: search expression of a bank or offline loan account (#3376): `loan_match_rules`,
//!   stamped by `updated_ms`; newest edit wins on merge.
//! - 73: repair (#3575): a Vorabpauschale of Trade Republic stored as a dividend becomes the
//!   tax line a fresh import writes (`security_transactions::repair_trade_republic_vorabpauschale`);
//!   one without a charge goes. Stamped by `changed_ms`, so the merge carries it.
//! - 74: `planned_transfers` keeps the bank's order id and what the bank allows for a scheduled
//!   transfer it reported (HKCSB): `bank_order_id`, `can_change`, `can_delete`.
//! - 75: disable untouched legacy "Saveback & Round up" starter rule and re-evaluate its
//!   rule-assigned bookings (#3247).
//! - 76: `security_symbols` (ticker symbol per ISIN, entered by the user).
//! - 77: `security_prices` (price per ISIN, day and source).
//! - 78: `advanzia_hold_matches` records transferred metadata by booking pair (#3355).
//! - 79: distinguish initial and later Advanzia category copies and mark inherited notes (#3355).
//! - 80: identify inherited Advanzia categories and record explicit clears on holds (#3355).
//! - 81: no change to the tables: marks vaults that can hold counter-booking rules (#3510). An
//!   older build would read one as a keyword rule, so it must not open or merge them.
//! - 82: `transaction_splits.tags_ms`, the edit stamp of one part's tags (#2773); NULL = the
//!   booking's `transactions.tags_ms`.
//! - 83: `hidden_part_tags`, the tags of entries a booking does not show at the moment (#3974).
//! - 84: `mandate_deletions.last_collected` and `collected_ms` (the deletion it belongs to): a
//!   deleted mandate that a merge brings back is still known as collected.
//! - 85: `document_sources` (#4111): further bank `source_url`s of a stored document whose
//!   content a fetch finds already stored (written from #4212 on); removed with the document,
//!   not merged.
//! - 86: investment roles (#3667): categories nobody gave a role whose bookings all count as
//!   investments, and those known by name as securities categories, get `role = 'investment'`
//!   with stamp 0 (`Vault::seed_investment_roles`, run by [`migrate_transaction`]).
//! - 87: explicit unknown balance on newly created accounts: `accounts.balance_unknown`
//!   (0 = a balance is known or preserved from before, 1 = no balance was ever reported).
//!
//! Schema changes are a new step at the end of [`STEPS`]; never edit an
//! existing step. After a bump, run
//! `cargo run -p girocrab-core --example make_fixture_vault` and commit the
//! new fixture (see `docs/ARCHITECTURE.md`).

use rusqlite::Connection;

use crate::error::{CoreError, CoreResult};

enum Step {
    Sql(&'static str),
    Hook(fn(&Connection) -> CoreResult<()>),
}

const STEPS: &[Step] = &[
    Step::Sql(BASELINE), // 1
    Step::Sql(""),       // 2–8: reached through probes before #206
    Step::Sql(""),
    Step::Sql(""),
    Step::Sql(""),
    Step::Sql(""),
    Step::Sql(""),
    Step::Sql(""),
    Step::Hook(repair_to_v8),                                  // 9
    Step::Hook(opening_balances),                              // 10
    Step::Sql(SYNC_LOG),                                       // 11
    Step::Hook(sepa_refs),                                     // 12
    Step::Hook(tangible_assets),                               // 13
    Step::Hook(security_transactions),                         // 14
    Step::Hook(item_refs),                                     // 15
    Step::Sql(crate::asset_classification::store::SCHEMA),     // 16: asset classification (#351)
    Step::Hook(crate::planned::planned_transfers),             // 17
    Step::Hook(crate::standing_orders::standing_orders_table), // 18
    Step::Hook(item_refs),                                     // 19 (repair, see above)
    Step::Hook(crate::mandates::mandates_tables),              // 20
    Step::Hook(crate::planned::planned_kind),                  // 21
    Step::Hook(crate::mandates::mandate_return_ack),           // 22
    Step::Hook(crate::tags::tags_tables),                      // 23
    Step::Sql(RULE_ACCOUNTS),                                  // 24
    Step::Sql(TX_AMOUNT_DATE),                                 // 25
    Step::Hook(holding_native_currency),                       // 26
    Step::Hook(builtin_roles),                                 // 27 (#678)
    Step::Hook(rule_tags),                                     // 28 (#580)
    Step::Sql(crate::depot_values::SCHEMA),                    // 29: depot value history
    Step::Sql(TX_DATE_ID_COVERING),                            // 30
    Step::Hook(document_seen),                                 // 31: read status of documents
    Step::Hook(account_notes),                                 // 32: account notes sync (#980)
    Step::Sql(crate::recipients::SCHEMA),                      // 33: hidden recipients (#978)
    Step::Hook(account_total_flag),                            // 34 (#337)
    Step::Sql(crate::merchants::custom::SCHEMA),               // 35: merchant settings (#1373)
    Step::Hook(account_bank_label),                            // 36 (#1467)
    Step::Hook(account_kind_groups),                           // 37 (#1003)
    Step::Hook(unarchive_cancelled_refreshes),                 // 38: repair (#998)
    Step::Hook(crate::planning::stable_split_ids),             // 39 (#714)
    Step::Sql(REFUND_LINKS),                                   // 40 (#714)
    Step::Hook(manual_date_stamp),                             // 41 (#714)
    Step::Hook(account_last_fetch),                            // 42 (#1716)
    Step::Hook(crate::planned::planned_settled),               // 43 (#1900)
    Step::Sql(""), // 44: offline-loan compatibility fence
    Step::Hook(crate::offline::loan_payments::migrate), // 45: mirrored payments retain their source
    Step::Sql(crate::crypto::SCHEMA), // 46: crypto holdings (#1836)
    Step::Sql(CATEGORY_SIBLING_LOOKUP), // 47
    Step::Hook(category_roles), // 48 (#931)
    Step::Hook(account_kind_owner_stamps), // 49 (#2164)
    Step::Hook(crate::connectors::merge_switched_duplicates), // 50: repair (#1715, #2114)
    Step::Sql(crate::document_links::SCHEMA), // 51: linked receipts (#590)
    Step::Hook(order_accounts), // 52 (#337)
    Step::Hook(booking_amount_stamp), // 53 (#337)
    Step::Hook(advanzia_hold_stamp), // 54 (#2284)
    Step::Hook(crate::crypto::unrounded_purchase_price), // 55 (#1836)
    Step::Hook(account_credit_limit), // 56 (#1143)
    Step::Hook(loan_link_parts), // 57 (#2345)
    Step::Hook(crate::connectors::merge_coded_duplicates), // 58: repair (#2610)
    Step::Sql(crate::loans::conditions::SCHEMA), // 59 (#2247)
    Step::Hook(account_available_credit), // 60 (#2626)
    Step::Hook(account_iban_stamp), // 61 (#2607)
    Step::Sql(crate::bank_balance::SCHEMA), // 62 (#2602)
    Step::Hook(income_roles), // 63 (#931)
    Step::Hook(account_card_balance_derived), // 64
    Step::Hook(restored_stamp), // 65: repair of step 50 (#2404)
    Step::Hook(bank_connection_origins), // 66 (#2864)
    Step::Sql(""), // 67: compatibility fence for same-name groups (#2627)
    Step::Hook(crate::tags::part_tags), // 68 (#2773)
    Step::Sql(TX_DATE_ID_AMOUNTS), // 69 (#3090)
    Step::Hook(crate::documents::sync::schema), // 70 (#2124)
    Step::Sql(crate::savings::SCHEMA), // 71: automatic interest for offline savings accounts (#1785)
    Step::Sql(crate::loans::match_rule::SCHEMA), // 72 (#3376)
    Step::Hook(crate::security_transactions::repair_trade_republic_vorabpauschale), // 73: repair (#3575)
    Step::Hook(crate::planned::planned_bank_order),                                 // 74
    Step::Hook(disable_saveback_starter_rule),                                      // 75 (#3247)
    Step::Sql(crate::security_symbols::SCHEMA), // 76: ticker symbol per ISIN
    Step::Sql(crate::security_prices::SCHEMA),  // 77: price per ISIN, day and source
    Step::Sql(crate::connectors::advanzia::matches::SCHEMA), // 78 (#3355)
    Step::Hook(crate::connectors::advanzia::matches::add_transfer_provenance), // 79 (#3355)
    Step::Hook(advanzia_category_provenance),   // 80 (#3355)
    Step::Sql(""),                              // 81: counter-booking rules (#3510)
    Step::Hook(crate::tags::part_stamps),       // 82 (#2773)
    Step::Sql(crate::tags::HIDDEN_PART_TAGS),   // 83 (#3974)
    Step::Hook(crate::mandates::deletions_keep_the_collection), // 84
    Step::Sql(crate::documents::SOURCES_SCHEMA), // 85 (#4111)
    Step::Sql(""), // 86: investment roles (#3667), see `migrate_transaction`
    Step::Hook(account_balance_unknown), // 87: unknown balance on new accounts
];

fn account_balance_unknown(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "balance_unknown")? {
        conn.execute_batch(
            "ALTER TABLE accounts ADD COLUMN balance_unknown INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

fn advanzia_category_provenance(conn: &Connection) -> CoreResult<()> {
    // Pre-merge Advanzia test vaults used versions 77–79 without the upstream price table.
    conn.execute_batch(crate::security_prices::SCHEMA)?;
    crate::connectors::advanzia::matches::add_category_provenance(conn)
}

const STEP_DISABLE_SAVEBACK_RULE: i64 = 75;

/// Schema version that gives categories of investments their role (#3667).
const STEP_INVESTMENT_ROLES: i64 = 86;

/// Finds untouched legacy "Saveback & Round up" starter rules with the given `enabled`
/// state (`1` inside step 75, `0` after the migration loop finishes). Uses only frozen
/// v75 columns so future schema steps never break v72->vN upgrades.
fn find_untouched_saveback_rules(conn: &Connection, enabled: i64) -> CoreResult<Vec<i64>> {
    let ids: Vec<i64> = conn
        .prepare(
            "SELECT r.id
               FROM rules r
               JOIN categories c ON c.id = r.category_id
              WHERE r.deleted_ms IS NULL
                AND r.name = 'Saveback & Round up'
                AND r.field = 'any'
                AND r.match_kind = 'keyword'
                AND r.pattern = 'Saveback|Round up'
                AND r.enabled = ?1
                AND r.case_sensitive = 0
                AND r.min_amount_cents IS NULL
                AND r.max_amount_cents IS NULL
                AND r.account_id IS NULL
                AND r.updated_ms = 0
                AND r.tag_uuids = ''
                AND r.merged_into IS NULL
                AND c.name = 'Saveback & Round up'
                AND c.builtin_role = 'Saveback & Round up'
                AND c.deleted_ms IS NULL
                AND NOT EXISTS (SELECT 1 FROM rule_accounts ra WHERE ra.rule_id = r.id)",
        )?
        .query_map([enabled], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

/// Step 75 (#3247): disables the untouched legacy "Saveback & Round up" starter rule
/// (`enabled = 0`, keeping `updated_ms = 0` and `deleted_ms IS NULL` so user edits on
/// other devices win on iCloud merge). Only runs frozen v75 SQL here; booking
/// re-evaluation (`Vault::refresh_rule_categories`) runs at the end of
/// `migrate_transaction` once all schema steps have completed so future steps 74+
/// cannot break v72->vN upgrades.
fn disable_saveback_starter_rule(conn: &Connection) -> CoreResult<()> {
    for id in find_untouched_saveback_rules(conn, 1)? {
        conn.execute("UPDATE rules SET enabled = 0 WHERE id = ?1", [id])?;
    }
    Ok(())
}

const CATEGORY_SIBLING_LOOKUP: &str = "
DROP INDEX IF EXISTS categories_unique_name;
CREATE INDEX IF NOT EXISTS categories_sibling_name
    ON categories(parent_id, name COLLATE NOCASE) WHERE deleted_ms IS NULL;
";

/// Step 63 (#931, ADR 0003): categories that took in more than they paid out start as income
/// (`Vault::seed_income_roles`), so the role works from the start once it has an effect. Stamp 0:
/// any choice on another device wins on sync.
fn income_roles(conn: &Connection) -> CoreResult<()> {
    crate::vault::Vault::seed_income_roles(conn, None)?;
    Ok(())
}

/// Step 48 (#931): user-editable financial role on categories (`categories.role`, NULL = inherit
/// from parent) and its sync stamp `role_ms`. Seeded from `builtin_role` with stamp 0 so any
/// explicit user choice on another device wins on sync. Idempotent.
///
/// Two purposes. `investment`, `loan` and `neutral` only where `builtin_role` decided the
/// previous classification (root's role, or any transfer ancestor), so rearranged trees keep
/// their flows: roots (also below a deleted parent, where the old walk stopped) and transfer
/// categories at any depth. `income` (root `Einnahmen`) and `salary` (`Gehalt`) are defaults
/// for later steps of #931 and change no classification yet; `Gehalt` gets `salary` unless a
/// live ancestor got `investment`, `loan` or `neutral`, because `salary` there would stop the
/// inheritance of that role.
///
/// Only live categories: a deleted one did not count before, and a role on a duplicate
/// combined into another must not inherit into its survivor unless chosen by the user.
fn category_roles(conn: &Connection) -> CoreResult<()> {
    for (col, def) in [("role", "TEXT"), ("role_ms", "INTEGER NOT NULL DEFAULT 0")] {
        if !has_column(conn, "main", "categories", col)? {
            conn.execute_batch(&format!("ALTER TABLE categories ADD COLUMN {col} {def};"))?;
        }
    }
    conn.execute_batch(
        "UPDATE categories SET role = 'investment'
          WHERE role IS NULL AND role_ms = 0 AND deleted_ms IS NULL
            AND (parent_id IS NULL OR parent_id NOT IN (SELECT id FROM categories WHERE deleted_ms IS NULL))
            AND builtin_role IN ('Sparen & Investieren', 'ETF-Sparpläne', 'Aktien');
         UPDATE categories SET role = 'loan'
          WHERE role IS NULL AND role_ms = 0 AND deleted_ms IS NULL
            AND (parent_id IS NULL OR parent_id NOT IN (SELECT id FROM categories WHERE deleted_ms IS NULL))
            AND builtin_role = 'Kredite & Darlehen';
         UPDATE categories SET role = 'neutral'
          WHERE role IS NULL AND role_ms = 0 AND deleted_ms IS NULL
            AND builtin_role IN ('Umbuchungen', 'import:transfers');
         UPDATE categories SET role = 'income'
          WHERE role IS NULL AND role_ms = 0 AND deleted_ms IS NULL
            AND (parent_id IS NULL OR parent_id NOT IN (SELECT id FROM categories WHERE deleted_ms IS NULL))
            AND builtin_role = 'Einnahmen';
         WITH RECURSIVE ancestors(id, ancestor, depth) AS (
             SELECT id, parent_id, 1 FROM categories WHERE builtin_role = 'Gehalt'
             UNION ALL
             SELECT a.id, p.parent_id, a.depth + 1
               FROM ancestors a
               JOIN categories p ON p.id = a.ancestor AND p.deleted_ms IS NULL
              WHERE a.depth < 32
         )
         UPDATE categories SET role = 'salary'
          WHERE role IS NULL AND role_ms = 0 AND deleted_ms IS NULL
            AND builtin_role = 'Gehalt'
            AND id NOT IN (
                SELECT a.id FROM ancestors a
                  JOIN categories p ON p.id = a.ancestor AND p.deleted_ms IS NULL
                 WHERE p.role IN ('investment', 'loan', 'neutral'));",
    )?;
    Ok(())
}

/// Step 41 (#714): `transactions.date_ms`, the edit stamp of a manual booking's date
/// (later also the bank's day of an Enable Banking booking, #4051).
/// Idempotent (repair paths run steps again).
fn manual_date_stamp(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "transactions", "date_ms")? {
        conn.execute_batch(
            "ALTER TABLE transactions ADD COLUMN date_ms INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Step 40 (#714): refund links between bookings or their split parts (`crate::refunds`).
const REFUND_LINKS: &str = "CREATE TABLE IF NOT EXISTS refund_links (
            id INTEGER PRIMARY KEY,
            refund_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
            refund_part TEXT NOT NULL DEFAULT '',
            original_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
            original_part TEXT NOT NULL DEFAULT '',
            refund_cents INTEGER NOT NULL,
            original_cents INTEGER NOT NULL,
            created_ms INTEGER NOT NULL,
            changed_ms INTEGER NOT NULL,
            deleted_ms INTEGER,
            moved INTEGER NOT NULL DEFAULT 0,
            moved_from_refund_id INTEGER REFERENCES transactions(id) ON DELETE SET NULL,
            moved_from_refund_part TEXT,
            moved_from_original_id INTEGER REFERENCES transactions(id) ON DELETE SET NULL,
            moved_from_original_part TEXT,
            moved_from_key TEXT NOT NULL DEFAULT '',
            unlink_id TEXT NOT NULL DEFAULT '',
            UNIQUE(refund_id, refund_part, original_id, original_part)
         );
         CREATE INDEX IF NOT EXISTS refund_links_original ON refund_links(original_id, deleted_ms);
         CREATE INDEX IF NOT EXISTS refund_links_moved_refund ON refund_links(moved_from_refund_id);
         CREATE INDEX IF NOT EXISTS refund_links_moved_original ON refund_links(moved_from_original_id);";

/// Step 32 (#980): the account note moves from the vault setting `account.note.<id>` (keyed by
/// this device's account id and never merged) to `accounts.note` with its edit stamp `note_ms`,
/// so it syncs like the account name. Moved notes get [`MOVED_NOTE_MS`]; a peer's snapshot from
/// an older build is migrated the same way before every merge. Idempotent.
///
/// [`MOVED_NOTE_MS`]: crate::user_groups::MOVED_NOTE_MS
fn account_notes(conn: &Connection) -> CoreResult<()> {
    for (col, def) in [
        ("note", "TEXT NOT NULL DEFAULT ''"),
        ("note_ms", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !has_column(conn, "main", "accounts", col)? {
            conn.execute_batch(&format!("ALTER TABLE accounts ADD COLUMN {col} {def};"))?;
        }
    }
    conn.execute(
        "UPDATE accounts SET note = (SELECT value FROM settings WHERE key = 'account.note.' || accounts.id),
                note_ms = ?1
          WHERE note = ''
            AND EXISTS (SELECT 1 FROM settings WHERE key = 'account.note.' || accounts.id AND value != '')",
        [crate::user_groups::MOVED_NOTE_MS],
    )?;
    conn.execute("DELETE FROM settings WHERE key GLOB 'account.note.*'", [])?;
    Ok(())
}

/// An archive the app (`set_account_archived`, also the account selection) or the MoneyMoney
/// import sets carries its time and its stamp from the same second. Step 38 takes an archive
/// whose time lies more than this before its stamp for one the import of v0.8.5 made.
pub(crate) const ARCHIVE_STAMP_GAP_MS: i64 = 2000;

/// The import of v0.8.5 archived an account wrongly (SQL condition on `accounts`): its time lies
/// more than [`ARCHIVE_STAMP_GAP_MS`] before its stamp. Not from 2026-12-28 on: since then an
/// archive someone chose has such a gap too, when it follows a stamp from a clock that is ahead
/// (`next_version_stamp`). Step 38 needs no such limit, it runs before any of those exist.
pub(crate) const WRONGLY_ARCHIVED: &str = "(archived_unix IS NOT NULL
    AND archived_unix * 1000 < archived_ms - 2000 AND archived_ms < 1798416000000)";

/// Step 38 (#998): the MoneyMoney import of v0.8.5 read `cancel_tsp` (when the last refresh of an
/// account was cancelled there, e.g. a TAN not confirmed) as "closed" and archived accounts that
/// are in use: they left the totals and syncs skipped them. Such an archive carries MoneyMoney's
/// earlier time next to the import's stamp (see [`ARCHIVE_STAMP_GAP_MS`]), and the vault merge
/// copies time and stamp as a pair. Only the import archived that way: accounts that still carry
/// its reference, and those with its bookings (`mm-…`, not the `mm-switch-…` marks of a switch):
/// a fetch took them over by IBAN in the meantime (the reference is gone, the archive stayed), or
/// the import merged into a bank account. One taken over without imported bookings stays; the next
/// import brings it back when its own MoneyMoney account reports it open.
/// The reactivation is stamped one millisecond after that wrong archive: the merge carries it to
/// devices that still hold the archive, an edit made after it (on any device) still wins, and two
/// devices that repair the same account stamp it alike, so neither takes the other's. Some of these
/// accounts are closed in MoneyMoney after all, which the vault cannot tell: `archive_unknown`
/// marks them, so the next import gives them MoneyMoney's state. The mark is part of the archive
/// state: it syncs with it (a device that gets such an account by merge gets the mark, #1591),
/// and any later archive choice ends it.
fn unarchive_cancelled_refreshes(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "archive_unknown")? {
        conn.execute_batch(
            "ALTER TABLE accounts ADD COLUMN archive_unknown INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    conn.execute(
        "UPDATE accounts SET archived_unix = NULL, archived_ms = archived_ms + 1, archive_unknown = 1
          WHERE archived_unix IS NOT NULL AND archived_unix * 1000 < archived_ms - ?1
            AND deleted_ms IS NULL
            AND (external_ref LIKE 'moneymoney-db:%'
                 OR EXISTS (SELECT 1 FROM transactions t
                             WHERE t.account_id = accounts.id AND t.external_id LIKE 'mm-%'
                               AND t.external_id NOT LIKE 'mm-switch-%'))",
        [ARCHIVE_STAMP_GAP_MS],
    )?;
    Ok(())
}

/// Step 31: `booking_documents.seen_at` (NULL = unread). The documents a vault has already count
/// as read: an update must not turn a whole archive into "new". The index the document list is
/// read from carries the column (it must not read through the PDFs), and a partial index finds
/// the unread ones for the badge. Idempotent.
fn document_seen(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "booking_documents", "seen_at")? {
        conn.execute_batch(
            "ALTER TABLE booking_documents ADD COLUMN seen_at INTEGER;
             UPDATE booking_documents SET seen_at = created_at;",
        )?;
    }
    conn.execute_batch(
        "DROP INDEX IF EXISTS booking_documents_info;
         CREATE INDEX booking_documents_info ON booking_documents(
             doc_date DESC, id DESC, booking_id, account_id, title, doc_type, mime_type, file_name,
             length(pdf_bytes), source_url, created_at, seen_at);
         CREATE INDEX IF NOT EXISTS booking_documents_unseen ON booking_documents(id) WHERE seen_at IS NULL;",
    )?;
    Ok(())
}

/// Step 28 (#580): rules may set tags (`tag_uuids`, a JSON array of tag uuids, so a
/// rename or a merge on any device keeps them) and may leave the category out. SQLite
/// can't drop a NOT NULL in place: the table is rebuilt from its own columns (whatever
/// earlier steps and repairs added), with its foreign keys, indexes and triggers.
fn rule_tags(conn: &Connection) -> CoreResult<()> {
    let nullable: bool = conn.query_row(
        "SELECT \"notnull\" = 0 FROM pragma_table_info('rules') WHERE name = 'category_id'",
        [],
        |r| r.get(0),
    )?;
    if !nullable {
        let cols: Vec<(String, String, bool, Option<String>, bool)> = conn
            .prepare("SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info('rules') ORDER BY cid")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? > 0)))?
            .collect::<Result<_, _>>()?;
        let fks: Vec<(String, String, String, String)> = conn
            .prepare("SELECT \"from\", \"table\", \"to\", on_delete FROM pragma_foreign_key_list('rules')")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        let others: Vec<String> = conn
            .prepare(
                "SELECT sql FROM sqlite_master WHERE tbl_name = 'rules'
                 AND type IN ('index', 'trigger') AND sql IS NOT NULL",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let defs: Vec<String> = cols
            .iter()
            .map(|(name, ty, notnull, default, pk)| {
                let mut d = format!("{name} {ty}");
                if *pk {
                    d.push_str(" PRIMARY KEY");
                }
                if *notnull && name != "category_id" {
                    d.push_str(" NOT NULL");
                }
                if let Some(v) = default {
                    d.push_str(&format!(" DEFAULT {v}"));
                }
                if let Some((_, table, to, on_delete)) = fks.iter().find(|f| &f.0 == name) {
                    d.push_str(&format!(" REFERENCES {table}({to}) ON DELETE {on_delete}"));
                }
                d
            })
            .collect();
        let names: Vec<&str> = cols.iter().map(|c| c.0.as_str()).collect();
        conn.execute_batch(&format!(
            "CREATE TABLE rules_v28 ({defs});
             INSERT INTO rules_v28({names}) SELECT {names} FROM rules;
             DROP TABLE rules;
             ALTER TABLE rules_v28 RENAME TO rules;",
            defs = defs.join(", "),
            names = names.join(", ")
        ))?;
        for sql in others {
            conn.execute_batch(&sql)?;
        }
    }
    if !has_column(conn, "main", "rules", "tag_uuids")? {
        conn.execute_batch("ALTER TABLE rules ADD COLUMN tag_uuids TEXT NOT NULL DEFAULT '';")?;
    }
    Ok(())
}

/// Step 26 (#625): native currency of a position and its price/value in it
/// (`NULL` / "" = same as the account). Idempotent like [`item_refs`].
fn holding_native_currency(conn: &Connection) -> CoreResult<()> {
    for (col, def) in [
        ("currency", "TEXT NOT NULL DEFAULT ''"),
        ("native_price_cents", "INTEGER"),
        ("native_purchase_price_cents", "INTEGER"),
        ("native_value_cents", "INTEGER"),
    ] {
        if !has_column(conn, "main", "holdings", col)? {
            conn.execute_batch(&format!("ALTER TABLE holdings ADD COLUMN {col} {def};"))?;
        }
    }
    Ok(())
}

/// Step 27: immutable built-in identity, separate from editable names. The
/// original German catalog keys are stable role identifiers, never user input.
fn builtin_roles(conn: &Connection) -> CoreResult<()> {
    // Development vaults may already carry one of the two columns. Repair
    // each table independently, without relabelling explicitly custom rows.
    let categories_need_roles = !has_column(conn, "main", "categories", "builtin_role")?;
    let groups_need_roles = !has_column(conn, "main", "account_groups", "builtin_role")?;
    if categories_need_roles {
        conn.execute_batch("ALTER TABLE categories ADD COLUMN builtin_role TEXT;")?;
    }
    if groups_need_roles {
        conn.execute_batch(
            "CREATE TABLE account_groups_roles (
                id INTEGER PRIMARY KEY, name TEXT NOT NULL,
                sf_symbol TEXT NOT NULL DEFAULT 'folder', sort_order INTEGER NOT NULL DEFAULT 0,
                builtin_role TEXT);
            INSERT INTO account_groups_roles(id,name,sf_symbol,sort_order)
                SELECT id,name,sf_symbol,sort_order FROM account_groups;
            DROP TABLE account_groups;
            ALTER TABLE account_groups_roles RENAME TO account_groups;
            CREATE UNIQUE INDEX account_groups_role ON account_groups(builtin_role)
                WHERE builtin_role IS NOT NULL;
            CREATE UNIQUE INDEX account_groups_custom_name ON account_groups(name)
                WHERE builtin_role IS NULL;",
        )?;
    }
    if categories_need_roles {
        // Legacy vaults have no provenance flag. Only recognise unchanged catalog
        // entries with the starter icon, colour and parent, never by name alone.
        for (name, symbol, color, kids) in crate::demo::STARTER_TREE {
            conn.execute(
                "UPDATE categories SET builtin_role=?1 WHERE name=?1 AND parent_id IS NULL
            AND sf_symbol=?2 AND color_hex=?3 AND name_ms=0",
                rusqlite::params![name, symbol, color],
            )?;
            for (kid, symbol) in *kids {
                conn.execute(
                    "UPDATE categories SET builtin_role=?1 WHERE name=?1
                AND parent_id IN (SELECT id FROM categories WHERE builtin_role=?2)
                AND sf_symbol=?3 AND color_hex=?4 AND name_ms=0",
                    rusqlite::params![kid, name, symbol, color],
                )?;
            }
        }
        // Former starter child (#3735): a category of the catalog in the vaults that have it.
        let (parent, _, (kid, symbol)) = crate::demo::FORMER_REFUND_CATEGORY;
        conn.execute(
            "UPDATE categories SET builtin_role=?1 WHERE name=?1
                AND parent_id IN (SELECT id FROM categories WHERE builtin_role=?2)
                AND sf_symbol=?3 AND color_hex='#2E9D6A' AND name_ms=0",
            rusqlite::params![kid, parent, symbol],
        )?;
        // Historical starter child removed from `STARTER_TREE` in #3247; keep stamping
        // its `builtin_role` so pre-v27 vaults still migrate cleanly through step 75.
        conn.execute(
            "UPDATE categories SET builtin_role='Saveback & Round up'
              WHERE name='Saveback & Round up'
                AND parent_id IN (SELECT id FROM categories WHERE builtin_role='Sparen & Investieren')
                AND sf_symbol='gift.fill' AND color_hex='#1F7A5C' AND name_ms=0",
            [],
        )?;
    }
    if groups_need_roles {
        // The sections as this step found them (frozen: `group_for` has changed since, #1003).
        for (name, symbol, order) in [
            ("Giro & Tagesgeld", "building.columns", 1),
            ("Kreditkarten", "creditcard", 2),
            ("Depots & ETFs", "chart.pie", 3),
            ("Darlehen & Kredite", "house", 4),
        ] {
            conn.execute("UPDATE account_groups SET builtin_role=?1 WHERE name=?1 AND sf_symbol=?2 AND sort_order=?3",
            rusqlite::params![name, symbol, order])?;
        }
        conn.execute(
            "UPDATE account_groups SET builtin_role='Importierte Konten'
        WHERE name='Importierte Konten' AND sf_symbol='archivebox' AND sort_order=90",
            [],
        )?;
    }
    if categories_need_roles {
        // Legacy imports used this distinctive icon/colour combination. Preserve
        // their transfer semantics without granting translation of the name.
        conn.execute(
            "UPDATE categories SET builtin_role='import:transfers'
        WHERE builtin_role IS NULL AND sf_symbol='tag' AND color_hex='#8E8E93'
        AND lower(name) IN ('umbuchung','umbuchungen','geldtransit','transfer','transfers')",
            [],
        )?;
    }
    Ok(())
}

/// Step 30. A count over a date range (`count_transactions` with a period, the list's
/// jump to a day) reads only the index: besides the date it checks `deleted_ms` and joins
/// accounts and categories. Without these columns it read every booking row in the range
/// (eleven years of a 44,000-booking vault: 31 ms → 8.5 ms).
const TX_DATE_ID_COVERING: &str = "
DROP INDEX IF EXISTS tx_date_id;
CREATE INDEX tx_date_id ON transactions(booking_date DESC, id DESC, deleted_ms, account_id, category_id);
";

/// Step 69. Read the ordered list and its sums without fetching each transaction.
const TX_DATE_ID_AMOUNTS: &str = "
DROP INDEX IF EXISTS tx_date_id;
CREATE INDEX tx_date_id ON transactions(booking_date DESC, id DESC, deleted_ms, account_id, category_id, amount_cents, currency);
";

/// Step 25. Not partial on `deleted_ms IS NULL`: SQLite then picked it for
/// plain scans of live bookings (`list_categories`), six times slower.
const TX_AMOUNT_DATE: &str = "
CREATE INDEX IF NOT EXISTS tx_amount_date ON transactions(amount_cents, booking_date);
";

/// Step 24 (#562): a rule can be restricted to several accounts.
const RULE_ACCOUNTS: &str = "
CREATE TABLE IF NOT EXISTS rule_accounts (
    rule_id    INTEGER NOT NULL REFERENCES rules(id)    ON DELETE CASCADE,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    PRIMARY KEY (rule_id, account_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS rule_accounts_account ON rule_accounts(account_id);
INSERT OR IGNORE INTO rule_accounts(rule_id, account_id)
    SELECT id, account_id FROM rules WHERE account_id IS NOT NULL;
";

/// Step 14 (#314): securities transactions (buy, sell, dividend, fee, tax …)
/// of a depot, beside the cash bookings: they never count as cash flow and
/// have no category. `UNIQUE(account_id, external_id)` is the merge key.
/// `cash_transaction_id` is the matching cash booking on a settlement account
/// (local id, set by `link_cash_bookings`, not merged). Also the position
/// fields the banks report besides the stock. Idempotent like the steps above.
/// Step 15 (#354): product ids of an order's items (Amazon ASIN), comma
/// separated, one entry per item in purpose order ("" entry = unknown).
/// "" = none. Idempotent like [`sepa_refs`].
fn item_refs(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "transactions", "item_refs")? {
        conn.execute_batch(
            "ALTER TABLE transactions ADD COLUMN item_refs TEXT NOT NULL DEFAULT '';",
        )?;
    }
    Ok(())
}

fn security_transactions(conn: &Connection) -> CoreResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS security_transactions (
            id                     INTEGER PRIMARY KEY,
            account_id             INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            external_id            TEXT    NOT NULL,
            booking_date           TEXT    NOT NULL,
            settlement_date        TEXT    NOT NULL DEFAULT '',
            isin                   TEXT    NOT NULL DEFAULT '',
            wkn                    TEXT    NOT NULL DEFAULT '',
            name                   TEXT    NOT NULL DEFAULT '',
            direction              TEXT    NOT NULL DEFAULT 'other', -- buy | sell | dividend | fee | tax | other
            quantity               REAL    NOT NULL DEFAULT 0,
            price_cents            INTEGER NOT NULL DEFAULT 0,
            currency               TEXT    NOT NULL DEFAULT 'EUR',
            value_cents            INTEGER NOT NULL DEFAULT 0,
            fees_cents             INTEGER NOT NULL DEFAULT 0,
            taxes_cents            INTEGER NOT NULL DEFAULT 0,
            accrued_interest_cents INTEGER NOT NULL DEFAULT 0,
            fx_rate                REAL,
            booking_text           TEXT    NOT NULL DEFAULT '',
            cash_transaction_id    INTEGER REFERENCES transactions(id) ON DELETE SET NULL,
            changed_ms             INTEGER NOT NULL DEFAULT 0,
            deleted_ms             INTEGER,
            UNIQUE(account_id, external_id)
        );
        CREATE INDEX IF NOT EXISTS security_transactions_account
            ON security_transactions(account_id, booking_date, deleted_ms);
        CREATE INDEX IF NOT EXISTS security_transactions_isin
            ON security_transactions(isin, deleted_ms);",
    )?;
    for (col, def) in [
        ("prev_day_price_cents", "INTEGER"),
        ("prev_day_value_cents", "INTEGER"),
        ("profit_loss_purchase_cents", "INTEGER"),
        ("profit_loss_purchase_rel", "REAL"),
        ("profit_loss_prev_day_cents", "INTEGER"),
        ("profit_loss_prev_day_rel", "REAL"),
        ("custody_type", "TEXT NOT NULL DEFAULT ''"),
    ] {
        if !has_column(conn, "main", "holdings", col)? {
            conn.execute_batch(&format!("ALTER TABLE holdings ADD COLUMN {col} {def};"))?;
        }
    }
    Ok(())
}

/// Step 12: SEPA references of a booking, bank-independent (end-to-end id,
/// direct-debit mandate reference, creditor id). "" = unknown. Idempotent:
/// a vault rewound by a test or a development build may carry the columns.
fn sepa_refs(conn: &Connection) -> CoreResult<()> {
    for col in ["end_to_end_id", "mandate_id", "creditor_id"] {
        if !has_column(conn, "main", "transactions", col)? {
            conn.execute_batch(&format!(
                "ALTER TABLE transactions ADD COLUMN {col} TEXT NOT NULL DEFAULT '';"
            ))?;
        }
    }
    Ok(())
}

/// Step 13 (#87): Sachwerte – items, dated quantities and values, metal
/// prices. Idempotent: vaults of a development build of the feature already
/// carry the tables, maybe without later columns. Those builds numbered
/// this step 12, so such a vault never ran [`sepa_refs`]: run it here as well.
fn tangible_assets(conn: &Connection) -> CoreResult<()> {
    sepa_refs(conn)?;
    crate::assets::migrate(conn)
}

/// Step 11 (#238): the Abrufprotokoll. No foreign key: the log outlives a
/// deleted connection (its name is kept in the row). Not part of a vault merge.
const SYNC_LOG: &str = "
CREATE TABLE sync_log (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    ts_ms           INTEGER NOT NULL,
    connection_id   INTEGER,
    connection_name TEXT    NOT NULL DEFAULT '',
    source          TEXT    NOT NULL DEFAULT 'manual', -- manual | auto | statements
    outcome         TEXT    NOT NULL,                  -- ok | error | cancelled
    message         TEXT    NOT NULL DEFAULT '',       -- scrubbed, see sync_log.rs
    imported        INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX sync_log_ts ON sync_log(ts_ms);
";

/// Schema version of a vault written by this build.
pub(crate) const SCHEMA_VERSION: i64 = STEPS.len() as i64;

/// Step 10 (#212): balance computed from bookings (connector reports none)
/// plus the opening balance per account. Idempotent: vaults opened by a
/// development build of the feature already carry both at version 8 or 9.
fn opening_balances(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "balance_derived")? {
        conn.execute_batch(
            "ALTER TABLE accounts ADD COLUMN balance_derived INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS opening_balances (
            account_id    INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
            opening_date  TEXT    NOT NULL DEFAULT '', -- YYYY-MM-DD, start of the day; '' = before the first booking
            opening_cents INTEGER,                     -- i64 cents; NULL = cleared
            updated_ms    INTEGER NOT NULL DEFAULT 0   -- newest edit wins in a vault merge
        );",
    )?;
    Ok(())
}

/// Refuses a vault written by a newer build, before anything touches the file.
pub(crate) fn check_not_too_new(conn: &Connection) -> CoreResult<()> {
    let vault_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if vault_version > SCHEMA_VERSION {
        return Err(CoreError::SchemaTooNew {
            vault_version,
            app_version: SCHEMA_VERSION,
        });
    }
    Ok(())
}

/// Brings the vault to [`SCHEMA_VERSION`]; nothing changes if a step fails.
pub(crate) fn migrate(conn: &mut Connection) -> CoreResult<()> {
    check_not_too_new(conn)?;
    let done: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if done == SCHEMA_VERSION {
        return Ok(());
    }
    // SQLite's table-rebuild procedure requires foreign keys off outside the
    // transaction (step 27 removes the old UNIQUE(name) constraint). Restore
    // enforcement on both success and failure; validate before committing.
    let foreign_keys: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
    conn.pragma_update(None, "foreign_keys", false)?;
    let result = migrate_transaction(conn);
    conn.pragma_update(None, "foreign_keys", foreign_keys)?;
    result
}

fn migrate_transaction(conn: &mut Connection) -> CoreResult<()> {
    let tx = conn.transaction()?;
    // read again inside the transaction: another connection may have migrated meanwhile
    let done: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if done >= SCHEMA_VERSION {
        return Ok(());
    }
    for step in &STEPS[done as usize..] {
        match step {
            Step::Sql(sql) => tx.execute_batch(sql)?,
            Step::Hook(f) => f(&tx)?,
        }
    }
    // Post-migration booking refresh for step 75 (#3247): runs only once the DB is at
    // SCHEMA_VERSION so `Vault::load_rules` / `refresh_rule_categories` always see the
    // current columns even when future steps 74+ exist.
    if done < STEP_DISABLE_SAVEBACK_RULE {
        let disabled = find_untouched_saveback_rules(&tx, 0)?;
        if !disabled.is_empty() {
            // Skip any uncompilable user rule so migration can never block Vault::open.
            let mut rules = crate::vault::Vault::load_rules(&tx)?;
            rules.retain(|r| crate::rules::CompiledRule::compile(r.clone()).is_ok());
            for id in disabled {
                crate::vault::Vault::refresh_rule_categories(&tx, &rules, id, false)?;
            }
        }
    }
    // Step 86 (#3667, ADR 0003): categories whose bookings count as investments because of their
    // text, merchant or category name get the role that says so, before the role decides alone.
    // After step 75 moved its bookings: a role depends on all bookings of a category.
    if done < STEP_INVESTMENT_ROLES {
        crate::vault::Vault::seed_investment_roles(&tx)?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    let invalid: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)",
        [],
        |r| r.get(0),
    )?;
    if invalid {
        return Err(crate::error::CoreError::Database {
            message: "Schema migration would violate foreign keys".into(),
        });
    }
    tx.commit()?;
    Ok(())
}

/// Whether database `schema` (`main` or an attached one) has `table`; a
/// view of that name does not count.
pub(crate) fn has_table(conn: &Connection, schema: &str, table: &str) -> CoreResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_list(?1) WHERE schema = ?2 AND type = 'table')",
        [table, schema],
        |r| r.get(0),
    )?)
}

/// Whether `table` in database `schema` (`main` or an attached one) has `col`;
/// false if the table is missing.
pub(crate) fn has_column(
    conn: &Connection,
    schema: &str,
    table: &str,
    col: &str,
) -> CoreResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1, ?2) WHERE name = ?3)",
        [table, schema, col],
        |r| r.get(0),
    )?)
}

/// Step 9: the probe-based schema setup of schema 8, run once on every vault.
/// Each part checks what is there (never `user_version`), so it repairs a
/// vault left half-migrated by an older build and is a no-op on [`BASELINE`].
fn repair_to_v8(conn: &Connection) -> CoreResult<()> {
    // v5: loan_principal_cents -> initial_balance_cents (v1 had neither column)
    if !has_column(conn, "main", "accounts", "initial_balance_cents")? {
        if has_column(conn, "main", "accounts", "loan_principal_cents")? {
            conn.execute_batch(
                "ALTER TABLE accounts RENAME COLUMN loan_principal_cents TO initial_balance_cents;",
            )?;
        } else {
            conn.execute_batch("ALTER TABLE accounts ADD COLUMN initial_balance_cents INTEGER;")?;
        }
    }
    // v3: merchant_logo_cache(domain, image_bytes, updated_at, source) – a cache,
    // rebuilt only if it is missing or still has the v2 layout
    if !has_column(conn, "main", "merchant_logo_cache", "source")? {
        conn.execute_batch(
            "DROP TABLE IF EXISTS merchant_logo_cache;
             CREATE TABLE merchant_logo_cache (domain TEXT PRIMARY KEY, image_bytes BLOB,
                updated_at INTEGER NOT NULL DEFAULT (strftime('%s','now')), source TEXT NOT NULL DEFAULT '');",
        )?;
    }
    // v6: user notes + import fingerprint
    if !has_column(conn, "main", "transactions", "note")? {
        conn.execute_batch("ALTER TABLE transactions ADD COLUMN note TEXT NOT NULL DEFAULT '';")?;
    }
    if !has_column(conn, "main", "transactions", "import_fp")? {
        conn.execute_batch(
            "ALTER TABLE transactions ADD COLUMN import_fp TEXT NOT NULL DEFAULT '';",
        )?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS tx_import_fp ON transactions(account_id, import_fp) WHERE import_fp != '';",
    )?;
    // accounts.access_revoked (PSD2 access withdrawn)
    if !has_column(conn, "main", "accounts", "access_revoked")? {
        conn.execute_batch(
            "ALTER TABLE accounts ADD COLUMN access_revoked INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    // transactions.purpose_code / gvc / salary_flag (salary detection)
    for (col, def) in [
        ("purpose_code", "TEXT NOT NULL DEFAULT ''"),
        ("gvc", "TEXT NOT NULL DEFAULT ''"),
        ("salary_flag", "INTEGER"),
    ] {
        if !has_column(conn, "main", "transactions", col)? {
            conn.execute_batch(&format!("ALTER TABLE transactions ADD COLUMN {col} {def};"))?;
        }
    }
    // v4: encrypted documents (Beleg-Abruf & PostBox)
    conn.execute_batch(crate::documents::DOC_SCHEMA)?;
    if !has_column(conn, "main", "booking_documents", "exported_at")? {
        conn.execute_batch("ALTER TABLE booking_documents ADD COLUMN exported_at INTEGER;")?;
    }
    conn.execute_batch(crate::insights::OVERRIDE_SCHEMA)?;
    conn.execute_batch(crate::vault::HOLDINGS_SCHEMA)?;
    conn.execute_batch(crate::planning::PLANNING_SCHEMA)?;
    conn.execute_batch(crate::recurring::RECURRING_SCHEMA)?;
    // v7: user-defined account groups
    crate::user_groups::migrate(conn)?;
    // v8: sync keys, per-field edit stamps and soft deletes
    crate::sync_merge::migrate(conn)?;
    // manual loans (#36)
    conn.execute_batch(crate::loans::LOAN_SCHEMA)?;
    // after all column migrations: the indexes need the newest columns
    conn.execute_batch(crate::vault::PERF_INDEXES)?;
    Ok(())
}

/// Step 1: the schema of a new vault – identical (up to layout and comments)
/// to what schema 8 built step by step; `tests/fixtures/schema-v9.sql` pins it.
const BASELINE: &str = r#"
CREATE TABLE bank_connections (
    id              INTEGER PRIMARY KEY,
    connector       TEXT    NOT NULL,              -- ConnectorKind::as_str()
    display_name    TEXT    NOT NULL,
    login_name      TEXT    NOT NULL DEFAULT '',
    bank_code       TEXT    NOT NULL DEFAULT '',
    sf_symbol       TEXT    NOT NULL DEFAULT 'building.columns',
    state_json      TEXT    NOT NULL DEFAULT '{}',  -- connector state (FinTS system id, BPD, PSD2 session ...)
    last_sync_unix  INTEGER,
    created_unix    INTEGER NOT NULL DEFAULT (strftime('%s','now')),
    created_ms      INTEGER NOT NULL DEFAULT 0,
    deleted_ms      INTEGER                        -- NULL = live (sync tombstone)
);

CREATE TABLE account_groups (
    id          INTEGER PRIMARY KEY,
    name        TEXT    NOT NULL UNIQUE,
    sf_symbol   TEXT    NOT NULL DEFAULT 'folder',
    sort_order  INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE accounts (
    id              INTEGER PRIMARY KEY,
    connection_id   INTEGER REFERENCES bank_connections(id) ON DELETE SET NULL,
    group_id        INTEGER NOT NULL REFERENCES account_groups(id),
    external_ref    TEXT    NOT NULL DEFAULT '',   -- IBAN / bank account id / PSD2 uid
    name            TEXT    NOT NULL,
    bank_name       TEXT    NOT NULL DEFAULT '',
    owner           TEXT    NOT NULL DEFAULT '',
    iban            TEXT    NOT NULL DEFAULT '',
    account_number  TEXT    NOT NULL DEFAULT '',
    currency        TEXT    NOT NULL DEFAULT 'EUR',
    kind            TEXT    NOT NULL DEFAULT 'checking',
    balance_cents   INTEGER NOT NULL DEFAULT 0,    -- i64 cents
    balance_date    TEXT    NOT NULL DEFAULT '',
    sf_symbol       TEXT    NOT NULL DEFAULT 'building.columns',
    sort_order      INTEGER NOT NULL DEFAULT 0,
    initial_balance_cents INTEGER,                 -- original amount of a Darlehen (i64 cents)
    access_revoked  INTEGER NOT NULL DEFAULT 0,    -- bank / PSD2 consent no longer grants access
    user_group_uuid TEXT,                          -- user_groups.uuid (NULL = not placed)
    user_sort_order INTEGER NOT NULL DEFAULT 0,
    placement_ms    INTEGER NOT NULL DEFAULT 0,
    name_ms         INTEGER NOT NULL DEFAULT 0,
    color_hex       TEXT,
    color_ms        INTEGER NOT NULL DEFAULT 0,
    symbol_ms       INTEGER NOT NULL DEFAULT 0,
    archived_unix   INTEGER,
    archived_ms     INTEGER NOT NULL DEFAULT 0,
    created_ms      INTEGER NOT NULL DEFAULT 0,
    deleted_ms      INTEGER,
    UNIQUE (connection_id, external_ref)
);

CREATE TABLE categories (
    id            INTEGER PRIMARY KEY,
    parent_id     INTEGER REFERENCES categories(id) ON DELETE CASCADE,
    name          TEXT    NOT NULL,
    sf_symbol     TEXT    NOT NULL DEFAULT 'tag',
    color_hex     TEXT    NOT NULL DEFAULT '#8E8E93',
    budget_cents  INTEGER,                         -- optional monthly budget, i64 cents
    sort_order    INTEGER NOT NULL DEFAULT 0,
    uuid          TEXT,                            -- sync key
    name_ms       INTEGER NOT NULL DEFAULT 0,
    parent_ms     INTEGER NOT NULL DEFAULT 0,
    symbol_ms     INTEGER NOT NULL DEFAULT 0,
    color_ms      INTEGER NOT NULL DEFAULT 0,
    budget_ms     INTEGER NOT NULL DEFAULT 0,
    order_ms      INTEGER NOT NULL DEFAULT 0,
    deleted_ms    INTEGER,
    merged_into   TEXT                             -- tombstone of a combined category → survivor uuid
);

CREATE UNIQUE INDEX categories_unique_name
    ON categories(IFNULL(parent_id, 0), name) WHERE deleted_ms IS NULL;
CREATE UNIQUE INDEX categories_uuid ON categories(uuid);

CREATE TABLE rules (
    id                INTEGER PRIMARY KEY,
    name              TEXT    NOT NULL,
    category_id       INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    field             TEXT    NOT NULL DEFAULT 'any',
    match_kind        TEXT    NOT NULL DEFAULT 'keyword',   -- keyword | regex | expression
    pattern           TEXT    NOT NULL,
    case_sensitive    INTEGER NOT NULL DEFAULT 0,
    min_amount_cents  INTEGER,
    max_amount_cents  INTEGER,
    account_id        INTEGER REFERENCES accounts(id) ON DELETE CASCADE,
    priority          INTEGER NOT NULL DEFAULT 100,
    enabled           INTEGER NOT NULL DEFAULT 1,
    uuid              TEXT,                                 -- sync key
    updated_ms        INTEGER NOT NULL DEFAULT 0,
    deleted_ms        INTEGER,
    merged_into       TEXT
);

CREATE UNIQUE INDEX rules_uuid ON rules(uuid);

CREATE TABLE transactions (
    id                 INTEGER PRIMARY KEY,
    account_id         INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    external_id        TEXT    NOT NULL,           -- de-duplication key from the bank
    booking_date       TEXT    NOT NULL,           -- YYYY-MM-DD
    value_date         TEXT    NOT NULL DEFAULT '',
    amount_cents       INTEGER NOT NULL,           -- i64 cents, negative = debit
    currency           TEXT    NOT NULL DEFAULT 'EUR',
    counterparty       TEXT    NOT NULL DEFAULT '',
    counterparty_iban  TEXT    NOT NULL DEFAULT '',
    purpose            TEXT    NOT NULL DEFAULT '',
    booking_text       TEXT    NOT NULL DEFAULT '',
    category_id        INTEGER REFERENCES categories(id) ON DELETE SET NULL,
    category_source    TEXT    NOT NULL DEFAULT 'none',   -- none | rule | manual
    rule_id            INTEGER REFERENCES rules(id) ON DELETE SET NULL,
    checked            INTEGER NOT NULL DEFAULT 0,
    imported_unix      INTEGER NOT NULL DEFAULT (strftime('%s','now')),
    note               TEXT    NOT NULL DEFAULT '',        -- user note (MoneyMoney import / detail view)
    import_fp          TEXT    NOT NULL DEFAULT '',        -- MoneyMoney de-duplication fingerprint
    purpose_code       TEXT    NOT NULL DEFAULT '',        -- SEPA purpose code (SALA, PENS, …)
    gvc                TEXT    NOT NULL DEFAULT '',        -- German Geschäftsvorfallcode (153, …)
    salary_flag        INTEGER,                            -- NULL = auto, 1 = salary, 0 = not salary (user)
    category_ms        INTEGER NOT NULL DEFAULT 0,         -- per-field edit stamps (sync)
    note_ms            INTEGER NOT NULL DEFAULT 0,
    checked_ms         INTEGER NOT NULL DEFAULT 0,
    text_ms            INTEGER NOT NULL DEFAULT 0,
    splits_ms          INTEGER NOT NULL DEFAULT 0,
    deleted_ms         INTEGER,                            -- NULL = live
    UNIQUE (account_id, external_id)
);

CREATE INDEX tx_account_date ON transactions(account_id, booking_date DESC);
CREATE INDEX tx_category ON transactions(category_id);
CREATE INDEX tx_import_fp ON transactions(account_id, import_fp) WHERE import_fp != '';
-- counts filter `deleted_ms IS NULL`: these indexes must cover it
CREATE INDEX tx_rule ON transactions(rule_id, deleted_ms);
CREATE INDEX tx_account_category ON transactions(account_id, category_id, deleted_ms);
CREATE INDEX tx_account_checked ON transactions(account_id, checked, deleted_ms);
CREATE INDEX tx_date_id ON transactions(booking_date DESC, id DESC);
CREATE INDEX tx_salary_marked ON transactions(counterparty_iban) WHERE salary_flag = 1;

CREATE TABLE merchant_logo_cache (
    domain        TEXT PRIMARY KEY,
    image_bytes   BLOB,                            -- PNG/ICO; NULL/empty = nothing found (negative cache)
    updated_at    INTEGER NOT NULL DEFAULT (strftime('%s','now')),
    source        TEXT NOT NULL DEFAULT ''
);

CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    is_secret  INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE booking_documents (
    id          INTEGER PRIMARY KEY,
    booking_id  INTEGER REFERENCES transactions(id) ON DELETE SET NULL,
    account_id  INTEGER REFERENCES accounts(id) ON DELETE SET NULL,
    title       TEXT    NOT NULL DEFAULT '',
    doc_type    TEXT    NOT NULL DEFAULT 'beleg',   -- beleg | abrechnung | kontoauszug | postbox | steuer
    mime_type   TEXT    NOT NULL DEFAULT 'application/pdf',
    file_name   TEXT    NOT NULL DEFAULT '',
    pdf_bytes   BLOB    NOT NULL,
    source_url  TEXT    NOT NULL DEFAULT '',
    doc_date    TEXT    NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL DEFAULT (strftime('%s','now')),
    exported_at INTEGER                                -- copied to the mirror folder (GitHub #57)
);

CREATE UNIQUE INDEX booking_documents_source ON booking_documents(source_url) WHERE source_url != '';
CREATE INDEX booking_documents_booking ON booking_documents(booking_id);
CREATE INDEX booking_documents_account ON booking_documents(account_id);
CREATE INDEX booking_documents_info ON booking_documents(
    doc_date DESC, id DESC, booking_id, account_id, title, doc_type, mime_type, file_name,
    length(pdf_bytes), source_url, created_at);

CREATE TABLE merchant_domain_overrides (
    merchant_key TEXT PRIMARY KEY,
    domain       TEXT NOT NULL,
    updated_at   INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);

CREATE TABLE holdings (
    id                   INTEGER PRIMARY KEY,
    account_id           INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    isin                 TEXT    NOT NULL DEFAULT '',
    wkn                  TEXT    NOT NULL DEFAULT '',
    name                 TEXT    NOT NULL DEFAULT '',
    quantity             REAL    NOT NULL DEFAULT 0,
    current_price_cents  INTEGER NOT NULL DEFAULT 0,
    purchase_price_cents INTEGER NOT NULL DEFAULT 0,
    value_cents          INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX holdings_account ON holdings(account_id);

CREATE TABLE transaction_splits (
    id             INTEGER PRIMARY KEY,
    transaction_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    category_id    INTEGER REFERENCES categories(id) ON DELETE SET NULL,
    amount_cents   INTEGER NOT NULL,
    note           TEXT    NOT NULL DEFAULT ''
);

CREATE INDEX split_tx ON transaction_splits(transaction_id);
CREATE INDEX split_cat ON transaction_splits(category_id);

CREATE TABLE transfer_templates (
    id                   INTEGER PRIMARY KEY,
    name                 TEXT    NOT NULL,
    recipient_name       TEXT    NOT NULL,
    recipient_iban       TEXT    NOT NULL,
    recipient_bic        TEXT    NOT NULL DEFAULT '',
    default_amount_cents INTEGER,
    default_purpose      TEXT    NOT NULL DEFAULT ''
);

CREATE TABLE recurring_series (
    id            INTEGER PRIMARY KEY,
    series_key    TEXT    NOT NULL UNIQUE,
    status        TEXT    NOT NULL DEFAULT 'manual',   -- manual | ignored
    interval      TEXT    NOT NULL DEFAULT 'monthly',  -- monthly | quarterly | halfyearly | yearly | custom
    custom_dates  TEXT    NOT NULL DEFAULT '',         -- custom: comma-separated MM-DD
    created_at    INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);

CREATE TABLE user_groups (
    uuid             TEXT    PRIMARY KEY,
    name             TEXT    NOT NULL,
    sf_symbol        TEXT    NOT NULL DEFAULT 'folder',
    sort_order       INTEGER NOT NULL DEFAULT 0,
    include_in_total INTEGER NOT NULL DEFAULT 1,
    updated_ms       INTEGER NOT NULL DEFAULT 0,     -- last edit of any field
    name_ms          INTEGER NOT NULL DEFAULT 0,
    symbol_ms        INTEGER NOT NULL DEFAULT 0,
    total_ms         INTEGER NOT NULL DEFAULT 0,
    order_ms         INTEGER NOT NULL DEFAULT 0,
    deleted_ms       INTEGER,                      -- tombstone, kept for sync
    merged_into      TEXT,                         -- tombstone of a combined group → survivor
    parent_uuid      TEXT,                         -- subgroup of this group (NULL = top level)
    parent_ms        INTEGER NOT NULL DEFAULT 0,
    color_hex        TEXT,
    color_ms         INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE loan_terms (
    account_id           INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    anchor_date          TEXT    NOT NULL,           -- YYYY-MM-DD, Stand at the end of this day
    anchor_balance_cents INTEGER NOT NULL,           -- outstanding balance (positive, i64 cents)
    interest_rate_ppm    INTEGER,                    -- nominal rate p.a. in millionths (4.99 % = 49900)
    match_expr           TEXT    NOT NULL DEFAULT '' -- search expression that links bookings ('' = none)
);

CREATE TABLE loan_links (
    transaction_id  INTEGER PRIMARY KEY REFERENCES transactions(id) ON DELETE CASCADE,
    loan_account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    source          TEXT    NOT NULL DEFAULT 'manual'  -- manual | rule | excluded
);

CREATE INDEX loan_links_loan ON loan_links(loan_account_id);
"#;

/// Step 57 (#2345): optional split-part identity (`part_uuid`, '' = whole booking),
/// edit timestamp (`updated_ms`) for bidirectional sync-merge ordering, and composite
/// primary key `(transaction_id, part_uuid)` on `loan_links`. Rebuilds `loan_links`
/// identically for fresh and upgraded vaults. Idempotent.
fn loan_link_parts(conn: &Connection) -> CoreResult<()> {
    if has_column(conn, "main", "loan_links", "part_uuid")? {
        if !has_column(conn, "main", "loan_links", "updated_ms")? {
            conn.execute_batch(
                "ALTER TABLE loan_links ADD COLUMN updated_ms INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TABLE loan_links_v57 (
             transaction_id  INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
             part_uuid       TEXT    NOT NULL DEFAULT '',
             loan_account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
             source          TEXT    NOT NULL DEFAULT 'manual',
             updated_ms      INTEGER NOT NULL DEFAULT 0,
             PRIMARY KEY (transaction_id, part_uuid)
         );
         INSERT INTO loan_links_v57(transaction_id, part_uuid, loan_account_id, source, updated_ms)
             SELECT transaction_id, '', loan_account_id, source, 0 FROM loan_links;
         DROP TABLE loan_links;
         ALTER TABLE loan_links_v57 RENAME TO loan_links;
         CREATE INDEX loan_links_loan ON loan_links(loan_account_id);",
    )?;
    Ok(())
}

/// Step 53: field stamp for corrected imported order/refund amounts.
fn booking_amount_stamp(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "transactions", "amount_ms")? {
        conn.execute_batch(
            "ALTER TABLE transactions ADD COLUMN amount_ms INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Step 65 (#2404): the stamp a repaired booking carries, then the repair.
fn restored_stamp(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "transactions", "restored_ms")? {
        conn.execute_batch(
            "ALTER TABLE transactions ADD COLUMN restored_ms INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    crate::connectors::restore_separate_bookings(conn)
}

/// Step 54: distinguish reversible snapshot withdrawals from durable deletions.
fn advanzia_hold_stamp(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "transactions", "advanzia_hold_ms")? {
        conn.execute_batch(
            "ALTER TABLE transactions ADD COLUMN advanzia_hold_ms INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Step 52: classify existing Amazon evidence accounts without touching user total choices.
fn order_accounts(conn: &Connection) -> CoreResult<()> {
    let has_orders: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM accounts a JOIN bank_connections c ON c.id=a.connection_id WHERE c.connector='amazon-orders')", [], |r| r.get(0))?;
    if !has_orders {
        return Ok(());
    }
    let (name, symbol, order) = crate::connectors::group_for(crate::models::AccountKind::Order);
    let group = crate::vault::Vault::ensure_group(conn, name, symbol, order)?;
    conn.execute("UPDATE accounts SET kind='order', group_id=?1, sf_symbol=CASE WHEN sf_symbol='envelope.circle' AND symbol_ms=0 THEN 'shippingbox' ELSE sf_symbol END
        WHERE connection_id IN (SELECT id FROM bank_connections WHERE connector='amazon-orders')", [group])?;
    Ok(())
}

/// Step 34 (#337): per-account switch for the overall money totals, with its
/// sync stamp. The one-time refill puts the order connector's existing
/// accounts out of the totals (a Bestellkonto is a proof account, not a money
/// account); it runs only when this step introduces the column, so a vault a
/// development build already gave the column keeps every user decision.
fn account_total_flag(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "include_in_total")? {
        conn.execute_batch(
            "ALTER TABLE accounts ADD COLUMN include_in_total INTEGER NOT NULL DEFAULT 1;
             UPDATE accounts SET include_in_total = 0 WHERE id IN (
                SELECT a.id FROM accounts a JOIN bank_connections c ON c.id = a.connection_id
                 WHERE c.connector = 'amazon-orders');",
        )?;
    }
    if !has_column(conn, "main", "accounts", "total_ms")? {
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN total_ms INTEGER NOT NULL DEFAULT 0;")?;
    }
    Ok(())
}

/// Step 36 (#1467): what the sidebar shows in place of the bank name, with
/// its sync stamp; NULL keeps the bank name.
/// Step 47 (#1143): the credit line a card issuer reports (cents), shown next to the
/// balance. Device-local: every fetch refreshes it, so it is not part of the sync merge.
fn account_credit_limit(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "credit_limit_cents")? {
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN credit_limit_cents INTEGER;")?;
    }
    Ok(())
}

/// Step 60 (#2626): what the bank still lets the card spend (cents, may be negative over the
/// line), shown as „Verfügbar“. Device-local like the credit line; NULL = the bank gave none.
fn account_available_credit(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "available_credit_cents")? {
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN available_credit_cents INTEGER;")?;
    }
    Ok(())
}

/// Step 61 (#2607): edit stamp for an IBAN the user typed in (the bank delivers none, e.g.
/// the Trade Republic cash account), so it reaches the other devices like the owner.
fn account_iban_stamp(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "iban_ms")? {
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN iban_ms INTEGER NOT NULL DEFAULT 0;")?;
    }
    Ok(())
}

/// Step 64: marks a credit card's stored balance as derived from its open bookings
/// (`store_fetch`), rather than reported by the bank, so a later sync without a balance
/// refreshes only derived values and never overwrites a bank-reported balance. Device-local.
fn account_card_balance_derived(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "card_balance_derived")? {
        conn.execute_batch(
            "ALTER TABLE accounts ADD COLUMN card_balance_derived INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Keep each row's pre-upgrade key, including tombstones. An existing login is
/// the baseline, so a later user edit on either device outranks it.
fn bank_connection_keys(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "bank_connections", "login_ms")? {
        conn.execute_batch(
            "ALTER TABLE bank_connections ADD COLUMN login_ms INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    if !has_column(conn, "main", "bank_connections", "sync_key")? {
        conn.execute_batch("ALTER TABLE bank_connections ADD COLUMN sync_key TEXT")?;
    }
    // includes soft-deleted rows
    let mut read = conn.prepare(
        "SELECT id, connector, login_name, bank_code FROM bank_connections WHERE sync_key IS NULL",
    )?;
    let mut write = conn.prepare("UPDATE bank_connections SET sync_key = ?2 WHERE id = ?1")?;
    let rows = read
        .query_map([], |r| {
            let key = crate::sync_merge::key_of_connection(
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                &r.get::<_, String>(3)?,
            );
            Ok((r.get::<_, i64>(0)?, key))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, key) in rows {
        write.execute(rusqlite::params![id, key])?;
    }
    Ok(())
}

/// Freeze each pre-v66 row's key and creation stamp at upgrade. Copies agree,
/// while separate creations with different stamps remain distinguishable.
/// Identical legacy keys and stamps contain no evidence of independent creation.
fn bank_connection_origins(conn: &Connection) -> CoreResult<()> {
    bank_connection_keys(conn)?;
    if !has_column(conn, "main", "bank_connections", "sync_origins")? {
        conn.execute_batch(
            "ALTER TABLE bank_connections ADD COLUMN sync_origins TEXT NOT NULL DEFAULT '[]'",
        )?;
        // includes soft-deleted rows: stale snapshots must still match tombstones
        conn.execute_batch(
            "UPDATE bank_connections SET sync_origins =
            json_array('v65:' || created_ms || ':' || sync_key)",
        )?;
    }
    Ok(())
}

fn account_bank_label(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "bank_label")? {
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN bank_label TEXT;")?;
    }
    if !has_column(conn, "main", "accounts", "bank_label_ms")? {
        conn.execute_batch(
            "ALTER TABLE accounts ADD COLUMN bank_label_ms INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Step 49 (#2164): edit stamps for the account kind, owner and original loan
/// amount, so a change on one device reaches the others (the newer edit wins).
/// Idempotent like the other column steps. Development builds of this change
/// numbered it 47, so such a vault never ran [`CATEGORY_SIBLING_LOOKUP`]: run it
/// here as well (it is idempotent too).
fn account_kind_owner_stamps(conn: &Connection) -> CoreResult<()> {
    for col in ["kind_ms", "owner_ms", "initial_balance_ms"] {
        if !has_column(conn, "main", "accounts", col)? {
            conn.execute_batch(&format!(
                "ALTER TABLE accounts ADD COLUMN {col} INTEGER NOT NULL DEFAULT 0;"
            ))?;
        }
    }
    conn.execute_batch(CATEGORY_SIBLING_LOOKUP)?;
    Ok(())
}

/// Step 39 (#1716): when an account was last fetched on its own ("<Konto>
/// abrufen"). The login's `last_sync_unix` stays as it is then, so the other
/// accounts do not count as fresh; the account shows the later of the two.
fn account_last_fetch(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "accounts", "last_fetch_unix")? {
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN last_fetch_unix INTEGER;")?;
    }
    Ok(())
}

/// Step 37 (#1003): the sidebar's "by kind" view had one section for checking,
/// savings, time deposit, cash and payment accounts. Each kind now has its own
/// (`connectors::group_for`). The accounts of the old section move by `kind`
/// (the sections are fixed, nothing in them was editable), the other built-in
/// sections only take their new place in the order, and the old section goes.
fn account_kind_groups(conn: &Connection) -> CoreResult<()> {
    use rusqlite::OptionalExtension;
    // The sections of this step (frozen, like the step itself).
    fn section(kind: &str) -> (&'static str, &'static str, i32) {
        match kind {
            "savings" => ("Tagesgeld / Sparen", "banknote", 2),
            "time_deposit" => ("Festgeld", "lock", 3),
            "cash" => ("Bargeld", "eurosign.circle", 4),
            "payment_service" => ("Zahlungsdienste", "wallet.pass", 5),
            "credit_card" => ("Kreditkarten", "creditcard", 6),
            "brokerage" => ("Depots & ETFs", "chart.pie", 7),
            "loan" => ("Darlehen & Kredite", "house", 8),
            _ => ("Girokonten", "building.columns", 1),
        }
    }
    for kind in ["credit_card", "brokerage", "loan"] {
        let (name, _, order) = section(kind);
        conn.execute(
            "UPDATE account_groups SET sort_order = ?2 WHERE builtin_role = ?1",
            rusqlite::params![name, order],
        )?;
    }
    let old: Option<i64> = conn
        .query_row(
            "SELECT id FROM account_groups WHERE builtin_role = 'Giro & Tagesgeld'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(old) = old else {
        return Ok(());
    };
    let accounts: Vec<(i64, String)> = conn
        .prepare("SELECT id, kind FROM accounts WHERE group_id = ?1")?
        .query_map([old], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (id, kind) in accounts {
        let (name, symbol, order) = section(&kind);
        let group = crate::vault::Vault::ensure_group(conn, name, symbol, order)?;
        conn.execute(
            "UPDATE accounts SET group_id = ?2 WHERE id = ?1",
            rusqlite::params![id, group],
        )?;
    }
    conn.execute("DELETE FROM account_groups WHERE id = ?1", [old])?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn schema_at(version: usize) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        for step in &STEPS[..version] {
            match step {
                Step::Sql(sql) => conn.execute_batch(sql).unwrap(),
                Step::Hook(f) => f(&conn).unwrap(),
            }
        }
        conn.pragma_update(None, "user_version", version as i64)
            .unwrap();
        conn
    }

    /// Step 32 (#980): notes move from the settings onto their accounts; notes of accounts
    /// that no longer exist go, other settings stay.
    #[test]
    fn account_notes_move_from_settings_to_the_account() {
        let mut conn = schema_at(31);
        conn.execute_batch(
            "INSERT INTO account_groups(name) VALUES ('G');
             INSERT INTO accounts(id, group_id, external_ref, name)
                 SELECT 1, id, 'a', 'Giro' FROM account_groups WHERE name = 'G'
                 UNION ALL SELECT 2, id, 'b', 'Bar' FROM account_groups WHERE name = 'G';
             INSERT INTO settings(key, value) VALUES
                 ('account.note.1', 'Reisekasse'), ('account.note.99', 'weg'),
                 ('ui.uncategorized_name', 'Sonstiges');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let notes = |conn: &Connection| -> Vec<(String, String, i64)> {
            conn.prepare("SELECT name, note, note_ms FROM accounts ORDER BY id")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let expected = vec![
            ("Giro".to_string(), "Reisekasse".to_string(), 1),
            ("Bar".to_string(), String::new(), 0),
        ];
        assert_eq!(notes(&conn), expected);
        let keys: Vec<String> = conn
            .prepare("SELECT key FROM settings ORDER BY key")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(keys, ["ui.uncategorized_name"]);
        // idempotent: a second run changes nothing
        account_notes(&conn).unwrap();
        assert_eq!(notes(&conn), expected);
    }

    #[test]
    fn table_and_column_probes_stay_in_their_schema() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "ATTACH DATABASE ':memory:' AS other;
             CREATE TABLE other.tags (uuid TEXT);
             CREATE VIEW main.tags AS SELECT 1 AS uuid;",
        )
        .unwrap();
        assert!(has_table(&conn, "other", "tags").unwrap());
        assert!(!has_table(&conn, "main", "tags").unwrap());
        assert!(has_column(&conn, "other", "tags", "uuid").unwrap());
        assert!(!has_column(&conn, "other", "tags", "name").unwrap());
        assert!(!has_column(&conn, "main", "accounts", "uuid").unwrap());
    }

    #[test]
    fn failed_role_migration_rolls_back_and_restores_foreign_keys() {
        let mut conn = schema_at(25);
        conn.execute_batch(
            "PRAGMA foreign_keys=OFF;
            INSERT INTO accounts(group_id,external_ref,name) VALUES (999,'test','Test');
            PRAGMA foreign_keys=ON;",
        )
        .unwrap();
        assert!(migrate(&mut conn).is_err());
        assert!(!has_column(&conn, "main", "categories", "builtin_role").unwrap());
        assert!(!has_column(&conn, "main", "account_groups", "builtin_role").unwrap());
        assert_eq!(
            conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            25
        );
        assert!(
            conn.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, bool>(0))
                .unwrap()
        );
    }

    #[test]
    fn partial_development_migration_preserves_custom_provenance() {
        let mut conn = schema_at(25);
        conn.execute_batch("ALTER TABLE categories ADD COLUMN builtin_role TEXT;
            INSERT INTO categories(name,sf_symbol,color_hex) VALUES ('Freizeit','sparkles','#2F8F9D');").unwrap();
        migrate(&mut conn).unwrap();
        assert!(has_column(&conn, "main", "account_groups", "builtin_role").unwrap());
        assert_eq!(
            conn.query_row("SELECT builtin_role FROM categories", [], |r| r
                .get::<_, Option<String>>(0))
                .unwrap(),
            None
        );
    }

    #[test]
    fn roles_migrate_catalog_entries_but_not_custom_names() {
        let mut conn = schema_at(25);
        let (name, symbol, color, _) = crate::demo::STARTER_TREE
            .iter()
            .find(|r| r.0 == "Freizeit")
            .unwrap();
        conn.execute(
            "INSERT INTO categories(name,sf_symbol,color_hex) VALUES (?1,?2,?3)",
            rusqlite::params![name, symbol, color],
        )
        .unwrap();
        let builtin = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO categories(name,parent_id) VALUES ('Freizeit',?1)",
            [builtin],
        )
        .unwrap();
        let custom = conn.last_insert_rowid();
        conn.execute_batch("INSERT INTO account_groups(name,sf_symbol,sort_order) VALUES ('Kreditkarten','creditcard',2);
            INSERT INTO accounts(group_id,external_ref,name) VALUES (1,'test','Test');
            PRAGMA user_version=25;").unwrap();
        migrate(&mut conn).unwrap();
        let role = |conn: &Connection, id| {
            conn.query_row(
                "SELECT builtin_role FROM categories WHERE id=?1",
                [id],
                |r| r.get::<_, Option<String>>(0),
            )
            .unwrap()
        };
        assert_eq!(role(&conn, builtin).as_deref(), Some("Freizeit"));
        assert_eq!(role(&conn, custom), None);
        assert!(
            conn.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, bool>(0))
                .unwrap()
        );
        assert_eq!(
            conn.query_row("SELECT count(*) FROM accounts", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        // Reopening does not reassign provenance to subsequently created rows.
        migrate(&mut conn).unwrap();
        assert_eq!(role(&conn, custom), None);
    }

    #[test]
    fn migration_keeps_distinct_creation_origins_for_live_and_deleted_connections() {
        let mut conn = schema_at(65);
        let login = r#"team"one\login"#;
        for (created, deleted) in [(12_i64, None), (34, Some(56_i64))] {
            conn.execute(
                "INSERT INTO bank_connections(connector, display_name, login_name, bank_code, created_ms, deleted_ms)
                 VALUES ('fints:12345678', 'Bank', ?1, '12345678', ?2, ?3)",
                rusqlite::params![login, created, deleted],
            ).unwrap();
        }
        migrate(&mut conn).unwrap();
        let mut query = conn.prepare(
            "SELECT sync_key, sync_origins, deleted_ms FROM bank_connections ORDER BY created_ms"
        ).unwrap();
        let mut rows = query.query([]).unwrap();
        let expected_key = format!("fints:12345678|{login}|12345678");
        for (created, deleted) in [(12, None), (34, Some(56_i64))] {
            let row = rows.next().unwrap().unwrap();
            assert_eq!(row.get::<_, String>(0).unwrap(), expected_key);
            let json: String = row.get(1).unwrap();
            let origins: Vec<String> = serde_json::from_str(&json).unwrap();
            assert_eq!(origins, [format!("v65:{created}:{expected_key}")]);
            assert_eq!(row.get::<_, Option<i64>>(2).unwrap(), deleted);
        }
        assert!(rows.next().unwrap().is_none());
    }

    #[test]
    fn v62_connection_keys_preserve_normalized_logins_and_tombstones() {
        let mut conn = schema_at(62);
        conn.execute_batch(
            "INSERT INTO bank_connections(id, connector, display_name, login_name, bank_code, deleted_ms) VALUES
                (11, 'traderepublic', 'Depot', '0171 1234567', '', NULL),
                (15, 'fints:20041155', 'Bank', ' old ', '20041155', 50);",
        ).unwrap();
        migrate(&mut conn).unwrap();
        let rows = conn.prepare(
            "SELECT sync_key, login_name, login_ms, deleted_ms FROM bank_connections ORDER BY id",
        ).unwrap().query_map([], |r| Ok((
            r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<i64>>(3)?,
        ))).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(
            rows,
            [
                (
                    "traderepublic|+491711234567|".into(),
                    "0171 1234567".into(),
                    0,
                    None
                ),
                ("comdirect|old|".into(), " old ".into(), 0, Some(50)),
            ]
        );
    }

    #[test]
    fn schema_version_counts_the_steps() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        let v: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        assert_eq!(SCHEMA_VERSION, 87);
    }

    /// A vault written by schema 55 with a pair from the switch to camt whose
    /// MT940 purpose starts with the purpose code (#2278): opening it runs step
    /// 58, which merges the pair; the category set on the MT940 row moves.
    #[test]
    fn opening_an_older_vault_merges_a_pair_split_by_the_purpose_code() {
        let dir = crate::test_support::TempDir::new("switch-repair-coded");
        let path = dir.join("v55.girocrab");
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/vault-v55.girocrab"),
            &path,
        )
        .unwrap();
        let raw = || {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", format!("x'{}'", "47".repeat(32)))
                .unwrap();
            conn
        };
        let row = |conn: &Connection, external_id: &str, purpose: &str, code: &str| -> i64 {
            conn.query_row(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date,
                     amount_cents, counterparty, purpose, purpose_code)
                 SELECT MIN(id), ?1, '2026-12-01', '2026-11-30', -84512, 'Fixture-Bank',
                        ?2, ?3 FROM accounts
                 RETURNING id",
                rusqlite::params![external_id, purpose, code],
                |r| r.get(0),
            )
            .unwrap()
        };
        let (mt940, camt) = {
            let conn = raw();
            let mt940 = row(
                &conn,
                "c00000000000a2610",
                "OTHR Baufinanzierung, Leistungen zum 30.11.2026",
                "",
            );
            let camt = row(
                &conn,
                "camt:REF-2610",
                "Baufinanzierung, Leistungen zum 30.11.2026",
                "OTHR",
            );
            conn.execute(
                "UPDATE transactions SET category_id = (SELECT MIN(id) FROM categories),
                        category_ms = 1 WHERE id = ?1",
                [mt940],
            )
            .unwrap();
            (mt940, camt)
        };
        drop(crate::vault::Vault::open(path.to_string_lossy().into(), vec![0x47; 32]).unwrap());
        let conn = raw();
        let state = |id: i64| -> (bool, Option<i64>) {
            conn.query_row(
                "SELECT deleted_ms IS NOT NULL, category_id FROM transactions WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        let category: i64 = conn
            .query_row("SELECT MIN(id) FROM categories", [], |r| r.get(0))
            .unwrap();
        assert!(state(mt940).0, "the MT940 row goes");
        assert_eq!(state(camt), (false, Some(category)));
    }

    /// #2164: step 49 adds the three account stamps at 0 and leaves the category roles of
    /// step 48 alone; running it again changes nothing.
    #[test]
    fn account_stamps_step_adds_columns_at_zero() {
        let mut conn = schema_at(48);
        conn.execute_batch(
            "INSERT INTO categories(id, parent_id, name, role, role_ms)
             VALUES (1, NULL, 'Eigene', 'neutral', 700);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        for col in ["kind_ms", "owner_ms", "initial_balance_ms"] {
            assert!(has_column(&conn, "main", "accounts", col).unwrap(), "{col}");
            let dflt: String = conn
                .query_row(
                    "SELECT dflt_value FROM pragma_table_info('accounts') WHERE name = ?1",
                    [col],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(dflt, "0", "{col}");
        }
        let role: (String, i64) = conn
            .query_row(
                "SELECT role, role_ms FROM categories WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(role, ("neutral".into(), 700));
        account_kind_owner_stamps(&conn).unwrap();
    }

    /// #2164: development builds numbered the account stamps step 47. Their vault sits at
    /// version 47 without main's step 47, so step 49 drops the unique sibling-name index too.
    #[test]
    fn a_vault_of_the_old_step_47_numbering_loses_the_unique_category_index() {
        let mut conn = schema_at(46);
        account_kind_owner_stamps_without_lookup(&conn);
        conn.pragma_update(None, "user_version", 47_i64).unwrap();
        let index = |conn: &Connection, name: &str| -> bool {
            conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                [name],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
                > 0
        };
        assert!(index(&conn, "categories_unique_name"));
        migrate(&mut conn).unwrap();
        assert!(!index(&conn, "categories_unique_name"));
        assert!(index(&conn, "categories_sibling_name"));
    }

    /// What the old step 47 of the development builds did: only the three columns.
    fn account_kind_owner_stamps_without_lookup(conn: &Connection) {
        for col in ["kind_ms", "owner_ms", "initial_balance_ms"] {
            conn.execute_batch(&format!(
                "ALTER TABLE accounts ADD COLUMN {col} INTEGER NOT NULL DEFAULT 0;"
            ))
            .unwrap();
        }
    }

    /// #931: step 48 adds `categories.role` and `categories.role_ms` and seeds built-in
    /// categories from `builtin_role` with stamp 0, leaving custom categories `NULL`.
    #[test]
    fn category_roles_backfill_from_builtin_role() {
        let mut conn = schema_at(47);
        conn.execute_batch(
            "INSERT INTO categories(id, parent_id, name, builtin_role) VALUES
               (1, NULL, 'Sparen & Investieren', 'Sparen & Investieren'),
               (2, 1, 'ETF-Sparpläne', 'ETF-Sparpläne'),
               (3, NULL, 'Kredite & Darlehen', 'Kredite & Darlehen'),
               (4, NULL, 'Umbuchungen', 'Umbuchungen'),
               (5, NULL, 'Geldtransit', 'import:transfers'),
               (6, NULL, 'Einnahmen', 'Einnahmen'),
               (7, 6, 'Gehalt', 'Gehalt'),
               (8, NULL, 'Lebensmittel', 'Lebensmittel'),
               (9, NULL, 'Eigene Kategorie', NULL),
               (10, NULL, 'ETF-Sparpläne', 'ETF-Sparpläne'),
               (11, 4, 'Gehalt (unter Umbuchungen)', 'Gehalt'),
               (12, 9, 'Sparen (unter eigener Wurzel)', 'Sparen & Investieren'),
               (13, 9, 'Kredite (unter eigener Wurzel)', 'Kredite & Darlehen'),
               (14, 9, 'Umbuchungen (verschachtelt)', 'Umbuchungen'),
               (15, 1, 'Gehalt (unter Sparen)', 'Gehalt'),
               (16, 3, 'Gehalt (unter Kredite)', 'Gehalt'),
               (19, 9, 'Gehalt (unter eigener Wurzel)', 'Gehalt'),
               (20, 4, 'Lebender Zwischenordner', NULL),
               (21, 20, 'Gehalt (unter lebendem Zwischenordner)', 'Gehalt');
             INSERT INTO categories(id, parent_id, name, builtin_role, deleted_ms) VALUES
               (17, 4, 'Gelöschte Zwischenkategorie', NULL, 1);
             INSERT INTO categories(id, parent_id, name, builtin_role) VALUES
               (18, 17, 'Gehalt (unter gelöschter Zwischenkategorie)', 'Gehalt'),
               (22, 17, 'Kredite (unter gelöschtem Ordner)', 'Kredite & Darlehen');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let read = |id: i64| -> (Option<String>, i64) {
            conn.query_row(
                "SELECT role, role_ms FROM categories WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(read(1), (Some("investment".into()), 0));
        assert_eq!(read(2), (None, 0));
        assert_eq!(read(3), (Some("loan".into()), 0));
        assert_eq!(read(4), (Some("neutral".into()), 0));
        assert_eq!(read(5), (Some("neutral".into()), 0));
        assert_eq!(read(6), (Some("income".into()), 0));
        assert_eq!(read(7), (Some("salary".into()), 0));
        assert_eq!(read(8), (None, 0));
        assert_eq!(read(9), (None, 0));
        assert_eq!(read(10), (Some("investment".into()), 0));
        assert_eq!(read(11), (None, 0));
        assert_eq!(read(12), (None, 0));
        assert_eq!(read(13), (None, 0));
        assert_eq!(read(14), (Some("neutral".into()), 0));
        assert_eq!(read(15), (None, 0));
        assert_eq!(read(16), (None, 0));
        assert_eq!(read(18), (Some("salary".into()), 0));
        assert_eq!(read(19), (Some("salary".into()), 0));
        assert_eq!(read(20), (None, 0));
        assert_eq!(read(21), (None, 0));
        assert_eq!(read(22), (Some("loan".into()), 0));
        // Idempotent: re-running never overwrites an explicit role or an explicit
        // reset to inherit (`role = NULL, role_ms > 0`).
        conn.execute(
            "UPDATE categories SET role = 'consumption', role_ms = 500 WHERE id = 4",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE categories SET role = NULL, role_ms = 600 WHERE id = 1",
            [],
        )
        .unwrap();
        category_roles(&conn).unwrap();
        assert_eq!(read(4), (Some("consumption".into()), 500));
        assert_eq!(read(1), (None, 600));
    }

    /// Step 73 (#3575): a Trade Republic Vorabpauschale stored as a dividend (worth the charge
    /// plus the same charge as tax) becomes a tax worth the charge, read from the linked cash
    /// booking, else value less tax; one without a charge goes. A price the import derived from
    /// the value changes nothing. Real distributions, other depots and deleted rows stay as they
    /// are. Invented amounts.
    #[test]
    fn trade_republic_vorabpauschale_dividends_become_taxes() {
        let mut conn = schema_at(72);
        conn.execute_batch(
            "INSERT INTO account_groups(name) VALUES ('G');
             INSERT INTO bank_connections(id, connector, display_name) VALUES
               (1, 'traderepublic', 'TR'), (2, 'fints:12345678', 'Bank');
             INSERT INTO accounts(id, group_id, connection_id, external_ref, name) VALUES
               (1, 1, 1, 'tr:depot', 'Depot'), (2, 1, 2, 'D', 'Anderes Depot'),
               (3, 1, 1, 'tr:cash', 'Verrechnungskonto');
             INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents) VALUES
               (1, 3, 'charged', '2026-01-23', -415), (2, 3, 'derived', '2026-01-23', -415);
             INSERT INTO security_transactions(account_id, external_id, booking_date, isin,
                    direction, quantity, price_cents, value_cents, taxes_cents, booking_text,
                    cash_transaction_id, changed_ms, deleted_ms) VALUES
               (1, 'charged', '2026-01-23', 'IE00B4L5Y983', 'dividend', 0, 0, 830, 415,
                'vorabpauschale ausschüttung msci world', 1, 5, NULL),
               (1, 'derived', '2026-01-23', 'IE00BK5BQT80', 'dividend', 5, 83, 415, 0,
                'vorabpauschale ausschüttung msci acwi', 2, 5, NULL),
               (1, 'unlinked', '2026-01-23', 'IE00BKM4GZ66', 'dividend', 0, 0, 300, 150,
                'vorabpauschale ausschüttung msci em', NULL, 5, NULL),
               (1, 'free', '2026-01-23', 'IE00B3RBWM25', 'dividend', 0, 0, 0, 0,
                'vorabpauschale ausschüttung ftse all-world', NULL, 5, NULL),
               (1, 'paid', '2026-03-02', 'IE00B3RBWM25', 'dividend', 0, 0, 1200, 200,
                'ausschüttung ftse all-world', NULL, 5, NULL),
               (1, 'gone', '2026-01-23', 'IE00B0M62Q58', 'dividend', 0, 0, 300, 150,
                'vorabpauschale ausschüttung msci world', NULL, 5, 9),
               (2, 'other', '2026-01-23', 'IE00B4L5Y983', 'dividend', 0, 0, 830, 415,
                'vorabpauschale', NULL, 5, NULL);",
        )
        .unwrap();
        migrate_to_latest(&mut conn);
        let row = |id: &str| -> (String, i64, i64, bool, bool) {
            conn.query_row(
                "SELECT direction, value_cents, taxes_cents, changed_ms > 5, deleted_ms IS NOT NULL
                 FROM security_transactions WHERE external_id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap()
        };
        assert_eq!(row("charged"), ("tax".into(), 415, 0, true, false));
        assert_eq!(row("derived"), ("tax".into(), 415, 0, true, false));
        assert_eq!(row("unlinked"), ("tax".into(), 150, 0, true, false));
        assert_eq!(row("free"), ("tax".into(), 0, 0, true, true));
        assert_eq!(row("paid"), ("dividend".into(), 1200, 200, false, false));
        assert_eq!(row("gone"), ("dividend".into(), 300, 150, false, true));
        assert_eq!(row("other"), ("dividend".into(), 830, 415, false, false));
    }

    /// #931 step 63: on the update, an earning category nobody gave a role starts as income
    /// (stamp 0); a seeded role, a user's choice, a deleted category and the booking of a
    /// deleted booking do not change.
    #[test]
    fn income_roles_seed_earning_categories() {
        let mut conn = schema_at(62);
        conn.execute_batch(
            "INSERT INTO account_groups(name) VALUES ('G');
             INSERT INTO accounts(group_id, external_ref, name) VALUES (1, 'A', 'K');
             INSERT INTO categories(id, parent_id, name, role, role_ms, deleted_ms) VALUES
               (1, NULL, 'Nebenjob', NULL, 0, NULL),
               (2, NULL, 'Gewählt', 'consumption', 9, NULL),
               (3, NULL, 'Umbuchungen', 'neutral', 0, NULL),
               (4, NULL, 'Gelöscht', NULL, 0, 5),
               (5, NULL, 'Supermarkt', NULL, 0, NULL),
               (6, NULL, 'Nur gelöscht', NULL, 0, NULL);
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, category_id, deleted_ms) VALUES
               (1, 'a', '2026-01-01', 1000, 1, NULL),
               (1, 'b', '2026-01-01', 1000, 2, NULL),
               (1, 'c', '2026-01-01', 1000, 3, NULL),
               (1, 'd', '2026-01-01', 1000, 4, NULL),
               (1, 'e', '2026-01-01', -1000, 5, NULL),
               (1, 'f', '2026-01-01', 900, 5, NULL),
               (1, 'g', '2026-01-01', -1000, 6, NULL),
               (1, 'h', '2026-01-01', 2000, 6, 7);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let read = |id: i64| -> (Option<String>, i64) {
            conn.query_row(
                "SELECT role, role_ms FROM categories WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(read(1), (Some("income".into()), 0));
        assert_eq!(read(2), (Some("consumption".into()), 9));
        assert_eq!(read(3), (Some("neutral".into()), 0));
        assert_eq!(read(4), (None, 0));
        assert_eq!(read(5), (None, 0));
        assert_eq!(read(6), (None, 0));
    }

    /// #998: what the MoneyMoney import archived from `cancel_tsp` is active again and noted for
    /// the next import, also once a fetch took it over (its bookings show the import); an account
    /// the user archived, a deleted one, an archive from before the stamps and a bank account
    /// without imported bookings stay as they are.
    #[test]
    fn accounts_archived_for_a_cancelled_refresh_are_reactivated() {
        let mut conn = schema_at(37);
        conn.execute_batch(
            "INSERT INTO account_groups(name,sf_symbol,sort_order) VALUES ('Konten','building.columns',1);
             INSERT INTO accounts(group_id,external_ref,name,archived_unix,archived_ms,deleted_ms) VALUES
               (1,'moneymoney-db:1','Girokonto',1790000000,1790001000123,NULL),
               (1,'moneymoney-db:2','Alte Karte',1790002000,1790002000456,NULL),
               (1,'moneymoney-db:3','Gelöscht',1790000000,1790001000123,1790003000000),
               (1,'moneymoney-db:4','Früher archiviert',1700000000,0,NULL),
               (1,'DE89370400440532013000','Bankkonto',1790000000,1790001000123,NULL),
               (1,'DE02120300000000202051','Übernommen',1790000000,1790001000123,NULL),
               (1,'DE02500105170137075030','Umgestellt',1790000000,1790001000123,NULL);
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
                 SELECT id, 'mm-abc-1', '2026-01-01', -5 FROM accounts WHERE name = 'Übernommen';
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
                 SELECT id, 'mm-switch-pending-hold-1', '2026-01-01', -5 FROM accounts WHERE name = 'Umgestellt';",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        // (id, archived_unix, archived_ms)
        let row = |name: &str| {
            conn.query_row(
                "SELECT id, archived_unix, archived_ms FROM accounts WHERE name = ?1",
                [name],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, Option<i64>>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                },
            )
            .unwrap()
        };
        let (giro, archived, stamp) = row("Girokonto");
        assert_eq!(archived, None);
        // just after the wrong archive: the merge carries it, a later edit wins
        assert_eq!(stamp, 1790001000124);
        assert_eq!(row("Alte Karte").1, Some(1790002000));
        assert_eq!(row("Gelöscht").1, Some(1790000000));
        assert_eq!(row("Früher archiviert").1, Some(1700000000));
        assert_eq!(row("Bankkonto").1, Some(1790000000));
        // the mark of a switch is no imported booking
        assert_eq!(row("Umgestellt").1, Some(1790000000));
        // taken over by a fetch: the import's reference is gone, its bookings show it
        let (adopted, archived, _) = row("Übernommen");
        assert_eq!(archived, None);
        assert_eq!(
            crate::importers::moneymoney_db::archive_unknown(&conn).unwrap(),
            vec![giro, adopted]
        );
    }

    /// A vault that an early draft migrated as version 15 (scheduled transfers
    /// in place of the item references) gets `item_refs` back.
    #[test]
    fn vault_that_skipped_item_refs_is_repaired() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute_batch(
            "ALTER TABLE transactions DROP COLUMN item_refs; PRAGMA user_version = 15;",
        )
        .unwrap();
        assert!(!has_column(&conn, "main", "transactions", "item_refs").unwrap());
        migrate(&mut conn).unwrap();
        assert!(has_column(&conn, "main", "transactions", "item_refs").unwrap());
    }

    #[test]
    fn newer_version_is_refused_without_changes() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version = 99").unwrap();
        match migrate(&mut conn) {
            Err(CoreError::SchemaTooNew {
                vault_version: 99,
                app_version,
            }) => assert_eq!(app_version, SCHEMA_VERSION),
            other => panic!("expected SchemaTooNew, got {other:?}"),
        }
        let tables: i64 = conn
            .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tables, 0);
    }

    #[test]
    fn failed_step_leaves_the_vault_untouched() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 10; DROP TABLE sync_log; CREATE TABLE sync_log (x);",
        )
        .unwrap();
        assert!(migrate(&mut conn).is_err());
        let v: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 10);
    }

    fn migrate_to_latest(conn: &mut Connection) {
        migrate(conn).unwrap();
    }

    /// #1003: the accounts of the old "Giro & Tagesgeld" section move by kind,
    /// the other sections keep their accounts and only change place; the old
    /// section is gone, and sections without accounts are not created.
    #[test]
    fn account_kind_groups_split_the_old_section() {
        let mut conn = schema_at(36);
        for (name, symbol, order) in [
            ("Giro & Tagesgeld", "building.columns", 1),
            ("Kreditkarten", "creditcard", 2),
            ("Depots & ETFs", "chart.pie", 3),
        ] {
            conn.execute(
                "INSERT INTO account_groups(name, sf_symbol, sort_order, builtin_role) VALUES (?1, ?2, ?3, ?1)",
                rusqlite::params![name, symbol, order],
            )
            .unwrap();
        }
        let group = |name: &str| -> i64 {
            conn.query_row(
                "SELECT id FROM account_groups WHERE name = ?1",
                [name],
                |r| r.get(0),
            )
            .unwrap()
        };
        for (i, (kind, group_name)) in [
            ("checking", "Giro & Tagesgeld"),
            ("savings", "Giro & Tagesgeld"),
            ("time_deposit", "Giro & Tagesgeld"),
            ("cash", "Giro & Tagesgeld"),
            ("payment_service", "Giro & Tagesgeld"),
            ("credit_card", "Kreditkarten"),
            ("brokerage", "Depots & ETFs"),
        ]
        .into_iter()
        .enumerate()
        {
            conn.execute(
                "INSERT INTO accounts(group_id, external_ref, name, kind) VALUES (?1, ?2, ?2, ?3)",
                rusqlite::params![group(group_name), format!("a{i}"), kind],
            )
            .unwrap();
        }
        migrate_to_latest(&mut conn);
        let section_of = |kind: &str| -> (String, i32) {
            conn.query_row(
                "SELECT g.name, g.sort_order FROM accounts a JOIN account_groups g ON g.id = a.group_id
                 WHERE a.kind = ?1",
                [kind],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        for (kind, name, order) in [
            ("checking", "Girokonten", 1),
            ("savings", "Tagesgeld / Sparen", 2),
            ("time_deposit", "Festgeld", 3),
            ("cash", "Bargeld", 4),
            ("payment_service", "Zahlungsdienste", 5),
            ("credit_card", "Kreditkarten", 6),
            ("brokerage", "Depots & ETFs", 7),
        ] {
            assert_eq!(section_of(kind), (name.to_string(), order), "{kind}");
            let (expected, _, expected_order) =
                crate::connectors::group_for(crate::models::AccountKind::from_str(kind));
            assert_eq!((expected, expected_order), (name, order), "{kind}");
        }
        let names: Vec<String> = conn
            .prepare("SELECT name FROM account_groups ORDER BY sort_order")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(!names.iter().any(|n| n == "Giro & Tagesgeld"));
        assert!(!names.iter().any(|n| n == "Darlehen & Kredite"));
        assert_eq!(names.len(), 7);
    }

    /// A vault without the old section (new or empty) is left as it is.
    #[test]
    fn account_kind_groups_leave_a_vault_without_the_old_section() {
        let mut conn = schema_at(36);
        migrate_to_latest(&mut conn);
        let n: i64 = conn
            .query_row("SELECT count(*) FROM account_groups", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    /// Step 75 (#3247): disables the untouched legacy "Saveback & Round up" starter rule,
    /// re-evaluates only rule-placed bookings of that rule, preserves manual categories,
    /// leaves the category itself intact, and leaves user-edited rules alone.
    #[test]
    fn step_75_disables_untouched_saveback_starter_rule_and_preserves_manual_and_edited() {
        let mut conn = schema_at(72);
        crate::demo::seed_starter_on(&conn).unwrap();
        let invest_parent: i64 = conn
            .query_row(
                "SELECT id FROM categories WHERE name = 'Sparen & Investieren'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order, builtin_role, role)
             VALUES (?1, 'Saveback & Round up', 'gift.fill', '#1F7A5C', 3, 'Saveback & Round up', NULL)",
            [invest_parent],
        )
        .unwrap();
        let sb_cat = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO rules(name, category_id, field, match_kind, pattern, priority, enabled, updated_ms)
             VALUES ('Saveback & Round up', ?1, 'any', 'keyword', 'Saveback|Round up', 5, 1, 0)",
            [sb_cat],
        )
        .unwrap();
        let sb_rule = conn.last_insert_rowid();
        // Also insert an uncompilable user regex rule to prove step 75's post-migration
        // refresh skips corrupt rules instead of aborting Vault::open.
        conn.execute(
            "INSERT INTO rules(name, category_id, field, match_kind, pattern, priority, enabled, updated_ms)
             VALUES ('Kaputte Regex', ?1, 'any', 'regex', '[unclosed', 1000, 1, 500)",
            [sb_cat],
        )
        .unwrap();

        conn.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
            .unwrap();
        let grp = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind, currency, balance_cents)
             VALUES (?1, 'giro', 'Giro', 'checking', 'EUR', 0)",
            [grp],
        )
        .unwrap();
        let acc = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO accounts(group_id, external_ref, name, kind, currency, balance_cents, archived_unix)
             VALUES (?1, 'old-giro', 'Altes Giro', 'checking', 'EUR', 0, 1700000000)",
            [grp],
        )
        .unwrap();
        let archived_acc = conn.last_insert_rowid();
        // 1: Rewe card payment placed by old rule -> leaves Saveback & Round up for Supermarkt
        //    (existing positive category_ms = 777 is preserved without advancing)
        // 2: Core MSCI World Saveback execution placed by old rule -> moves to ETF-Sparpläne
        // 3: Trade Republic Saveback credit placed by old rule -> becomes uncategorized
        // 4: card payment placed manually in Saveback & Round up -> stays manual
        // 5: archived-account booking placed by old rule -> stays untouched
        conn.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents, currency,
                counterparty, purpose, booking_text, category_id, rule_id, category_source, category_ms)
             VALUES
                (?1, 'tx1', '2026-10-01', '2026-10-01', -3200, 'EUR', 'Rewe',
                 'Saveback · 1%: 0,32 €', 'Saveback · 1%: 0,32 €', ?2, ?3, 'rule', 777),
                (?1, 'tx2', '2026-10-02', '2026-10-02', -547, 'EUR', 'Core MSCI World',
                 'Saveback', 'Saveback', ?2, ?3, 'rule', 0),
                (?1, 'tx3', '2026-10-02', '2026-10-02', 547, 'EUR', 'Trade Republic',
                 'Saveback', 'Saveback', ?2, ?3, 'rule', 0),
                (?1, 'tx4', '2026-10-03', '2026-10-03', -1500, 'EUR', 'Bäcker',
                 'Saveback · 1%: 0,15 €', 'Saveback · 1%: 0,15 €', ?2, NULL, 'manual', 12345),
                (?4, 'tx5', '2026-10-04', '2026-10-04', -2000, 'EUR', 'Rewe',
                 'Saveback · 1%: 0,20 €', 'Saveback · 1%: 0,20 €', ?2, ?3, 'rule', 0)",
            rusqlite::params![acc, sb_cat, sb_rule, archived_acc],
        )
        .unwrap();

        migrate_to_latest(&mut conn);

        let (enabled, updated_ms, deleted_ms): (i64, i64, Option<i64>) = conn
            .query_row(
                "SELECT enabled, updated_ms, deleted_ms FROM rules WHERE id = ?1",
                [sb_rule],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((enabled, updated_ms, deleted_ms), (0, 0, None));

        // Category itself stays live.
        let cat_deleted: Option<i64> = conn
            .query_row(
                "SELECT deleted_ms FROM categories WHERE id = ?1",
                [sb_cat],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cat_deleted, None);

        let rows: Vec<(String, Option<String>, String, i64)> = conn
            .prepare(
                "SELECT t.counterparty, c.name, t.category_source, t.category_ms
                   FROM transactions t LEFT JOIN categories c ON c.id = t.category_id
                  ORDER BY t.id",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                ("Rewe".into(), Some("Supermarkt".into()), "rule".into(), 777),
                (
                    "Core MSCI World".into(),
                    Some("ETF-Sparpläne".into()),
                    "rule".into(),
                    0
                ),
                ("Trade Republic".into(), None, "none".into(), 0),
                (
                    "Bäcker".into(),
                    Some("Saveback & Round up".into()),
                    "manual".into(),
                    12345
                ),
                (
                    "Rewe".into(),
                    Some("Saveback & Round up".into()),
                    "rule".into(),
                    0
                ),
            ]
        );

        // User-edited rule (updated_ms > 0) must not be touched by step 75.
        let mut edited = schema_at(72);
        crate::demo::seed_starter_on(&edited).unwrap();
        let edited_parent: i64 = edited
            .query_row(
                "SELECT id FROM categories WHERE name = 'Sparen & Investieren'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        edited
            .execute(
                "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order, builtin_role, role)
                 VALUES (?1, 'Saveback & Round up', 'gift.fill', '#1F7A5C', 3, 'Saveback & Round up', NULL)",
                [edited_parent],
            )
            .unwrap();
        let edited_cat = edited.last_insert_rowid();
        edited
            .execute(
                "INSERT INTO rules(name, category_id, field, match_kind, pattern, priority, enabled, updated_ms)
                 VALUES ('Saveback & Round up', ?1, 'any', 'keyword', 'Saveback|Round up', 5, 1, 999)",
                [edited_cat],
            )
            .unwrap();
        migrate_to_latest(&mut edited);
        let still_enabled: i64 = edited
            .query_row(
                "SELECT enabled FROM rules WHERE name = 'Saveback & Round up'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(still_enabled, 1);

        // Renamed category with untouched rule must not be touched by step 75.
        let mut renamed = schema_at(72);
        crate::demo::seed_starter_on(&renamed).unwrap();
        let renamed_parent: i64 = renamed
            .query_row(
                "SELECT id FROM categories WHERE name = 'Sparen & Investieren'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        renamed
            .execute(
                "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order, builtin_role, role)
                 VALUES (?1, 'Mein Saveback', 'gift.fill', '#1F7A5C', 3, 'Saveback & Round up', NULL)",
                [renamed_parent],
            )
            .unwrap();
        let renamed_cat = renamed.last_insert_rowid();
        renamed
            .execute(
                "INSERT INTO rules(name, category_id, field, match_kind, pattern, priority, enabled, updated_ms)
                 VALUES ('Saveback & Round up', ?1, 'any', 'keyword', 'Saveback|Round up', 5, 1, 0)",
                [renamed_cat],
            )
            .unwrap();
        migrate_to_latest(&mut renamed);
        let renamed_enabled: i64 = renamed
            .query_row(
                "SELECT enabled FROM rules WHERE name = 'Saveback & Round up'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(renamed_enabled, 1);
    }

    /// Pre-#3247 untouched vault (legacy Saveback category + rule at priority 10, remaining
    /// starter rules shifted by +10) stays `is_untouched_starter == true` both before and
    /// after step 75, and becomes `false` once edited.
    #[test]
    fn legacy_saveback_starter_vault_stays_untouched_across_step_75() {
        let mut conn = schema_at(72);
        crate::demo::seed_starter_on(&conn).unwrap();
        crate::demo::add_former_refund_starter(&conn).unwrap();
        // no vault of that time has the rule for transfers (#3510)
        conn.execute("DELETE FROM rules WHERE match_kind = 'counter_booking'", [])
            .unwrap();
        let invest_parent: i64 = conn
            .query_row(
                "SELECT id FROM categories WHERE name = 'Sparen & Investieren'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order, builtin_role, role)
             VALUES (?1, 'Saveback & Round up', 'gift.fill', '#1F7A5C', 3, 'Saveback & Round up', NULL)",
            [invest_parent],
        )
        .unwrap();
        let sb_cat = conn.last_insert_rowid();
        conn.execute("UPDATE rules SET priority = priority + 10", [])
            .unwrap();
        conn.execute(
            "INSERT INTO rules(name, category_id, field, match_kind, pattern, priority, enabled, updated_ms)
             VALUES ('Saveback & Round up', ?1, 'any', 'keyword', 'Saveback|Round up', 10, 1, 0)",
            [sb_cat],
        )
        .unwrap();

        assert!(crate::demo::is_untouched_starter(&conn).unwrap());
        migrate_to_latest(&mut conn);
        assert!(crate::demo::is_untouched_starter(&conn).unwrap());

        conn.execute(
            "UPDATE rules SET updated_ms = 500 WHERE name = 'Saveback & Round up'",
            [],
        )
        .unwrap();
        assert!(!crate::demo::is_untouched_starter(&conn).unwrap());
    }

    /// A vault from before step 27 with the former category for refunds (#3735) gets its
    /// `builtin_role`, and with it the translated name.
    #[test]
    fn pre_v27_refund_category_is_recognised_as_a_starter_category() {
        let mut conn = schema_at(26);
        conn.execute_batch(
            "INSERT INTO categories(id, parent_id, name, sf_symbol, color_hex, sort_order) VALUES
                (1, NULL, 'Einnahmen', 'arrow.down.circle.fill', '#2E9D6A', 0),
                (2, 1, 'Erstattungen', 'arrow.uturn.backward.circle', '#2E9D6A', 2);",
        )
        .unwrap();
        migrate_to_latest(&mut conn);
        let sql = "SELECT builtin_role FROM categories WHERE id = 2";
        let role: Option<String> = conn.query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(role.as_deref(), Some("Erstattungen"));
    }

    /// Upgrades a vault whose starter rule gave a booking its category, with a user rule that
    /// sends it to `Robo`, and `robo_sql` for more bookings; the role of `Robo`.
    fn robo_role_after_step_75(
        counterparty: &str,
        purpose: &str,
        robo_sql: &str,
    ) -> Option<String> {
        let mut conn = schema_at(72);
        conn.execute_batch(&format!(
            "INSERT INTO categories(id, name, sf_symbol, color_hex, builtin_role) VALUES
                 (901, 'Saveback & Round up', 'tag', '', 'Saveback & Round up'),
                 (902, 'Robo', 'tag', '', NULL);
             INSERT INTO rules(id, name, category_id, field, match_kind, pattern, priority, enabled, updated_ms)
             VALUES
                 (901, 'Saveback & Round up', 901, 'any', 'keyword', 'Saveback|Round up', 5, 1, 0),
                 (902, 'Robo', 902, 'any', 'keyword', '{counterparty}', 1, 1, 500);
             INSERT INTO account_groups(id, name) VALUES (901, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name, kind, currency, balance_cents)
             VALUES (901, 901, 'giro', 'Giro', 'checking', 'EUR', 0);
             INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                 currency, counterparty, purpose, category_id, rule_id, category_source)
             VALUES (901, 'tx', '2026-10-02', '2026-10-02', -547, 'EUR', '{counterparty}',
                 '{purpose}', 901, 901, 'rule');
             {robo_sql}"
        ))
        .unwrap();
        migrate_to_latest(&mut conn);
        let sql = "SELECT t.category_id, c.role FROM transactions t
                   JOIN categories c ON c.id = t.category_id WHERE t.external_id = 'tx'";
        let (category, role) = conn
            .query_row(sql, [], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(category, 902);
        role
    }

    /// Bookings that leave the disabled starter rule for a category of the user still count as
    /// investments: step 86 sees the categories they moved to (#3667).
    #[test]
    fn investment_role_follows_bookings_moved_by_step_75() {
        assert_eq!(
            robo_role_after_step_75("Core MSCI World", "Saveback", "").as_deref(),
            Some("investment")
        );
    }

    /// A category of savings plans that step 75 gives a card payment is mixed: it gets no role,
    /// so the payment stays consumption (#4139 review).
    #[test]
    fn no_investment_role_for_a_category_step_75_makes_mixed() {
        let savings_plan = "INSERT INTO transactions(account_id, external_id, booking_date,
                 value_date, amount_cents, currency, counterparty, purpose, category_id)
             VALUES (901, 'plan', '2026-10-01', '2026-10-01', -5000, 'EUR', 'Core MSCI World',
                 'Sparplan', 902);";
        // the rate note of a card payment, not the saveback itself
        let role = robo_role_after_step_75("Rewe", "Saveback · 1%: 0,25 €", savings_plan);
        assert_eq!(role, None);
    }

    /// Pre-v27 vault migrating through step 27 (`builtin_roles`) to latest still gets
    /// `builtin_role = 'Saveback & Round up'` stamped and its legacy rule disabled by step 75.
    #[test]
    fn pre_v27_saveback_category_migrates_through_step_27_and_step_75() {
        let mut conn = schema_at(26);
        conn.execute(
            "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order)
             VALUES (NULL, 'Sparen & Investieren', 'chart.line.uptrend.xyaxis.circle.fill', '#1F7A5C', 10)",
            [],
        )
        .unwrap();
        let parent = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order)
             VALUES (?1, 'Saveback & Round up', 'gift.fill', '#1F7A5C', 3)",
            [parent],
        )
        .unwrap();
        let sb_cat = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO rules(name, category_id, field, match_kind, pattern, priority, enabled)
             VALUES ('Saveback & Round up', ?1, 'any', 'keyword', 'Saveback|Round up', 10, 1)",
            [sb_cat],
        )
        .unwrap();

        migrate_to_latest(&mut conn);

        let builtin_role: Option<String> = conn
            .query_row(
                "SELECT builtin_role FROM categories WHERE id = ?1",
                [sb_cat],
                |r| r.get(0),
            )
            .unwrap();
        let enabled: i64 = conn
            .query_row(
                "SELECT enabled FROM rules WHERE name = 'Saveback & Round up'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(builtin_role.as_deref(), Some("Saveback & Round up"));
        assert_eq!(enabled, 0);
    }
}
