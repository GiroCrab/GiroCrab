//! Tests with fake MoneyMoney databases (real column layout, invented data,
//! SQLCipher-encrypted with a test password).

use super::*;
use crate::iban::{normalize_iban, validate_iban};
use crate::models::{BookingFilter, CategorySource, MatchKind};
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) const PW: &str = "Test-Passwort 'mit' Anführungszeichen";

/// The relevant MoneyMoney tables with their real columns.
const SCHEMA: &str = r#"
CREATE TABLE account_groups (rowid INTEGER PRIMARY KEY, name TEXT, perspective TEXT, group_key INTEGER, sort INTEGER, icon TEXT, expanded INTEGER, sidebar INTEGER, userdata BLOB);
CREATE TABLE accounts (rowid INTEGER PRIMARY KEY, bank_key INTEGER, account TEXT, subaccount TEXT, bankcode TEXT, portfolio INTEGER, iban TEXT, bic TEXT, currency TEXT, name TEXT, owner TEXT, kind INTEGER, type INTEGER, sort INTEGER, icon TEXT, balances BLOB, pending_balances BLOB, overdraft_limit REAL, available_funds REAL, initial_balance REAL, cub INTEGER, cub_tsp INTEGER, recipient_key INTEGER, refresh_tsp INTEGER, balance_tsp INTEGER, transaction_tsp INTEGER, payment_tsp INTEGER, error_tsp INTEGER, cancel_tsp INTEGER, statements INTEGER, refresh_actions INTEGER, refresh INTEGER, userdata BLOB, cred TEXT, transientdata BLOB, perspective TEXT, group_key INTEGER, error TEXT, web_ops BLOB);
CREATE TABLE balances (account_key INTEGER, currency TEXT, timestamp INTEGER, initial_balance REAL, PRIMARY KEY (account_key, currency, timestamp DESC));
CREATE TABLE banks (rowid INTEGER PRIMARY KEY, country TEXT, bankcode TEXT, username TEXT, customer TEXT, credential TEXT, name TEXT, server TEXT, protocol REAL, tanmethod TEXT, tanmedium TEXT, systemid TEXT, tanmethods TEXT, bpd BLOB, upd BLOB, spa INTEGER, spa_tsp INTEGER, local_storage TEXT, pubkey BLOB, privkey BLOB, userdata BLOB);
CREATE TABLE categories (rowid INTEGER PRIMARY KEY, name TEXT, type INTEGER, perspective TEXT, group_key INTEGER, sort INTEGER, color TEXT, rules TEXT, apply_to_account TEXT, currency TEXT, is_valid_sum INTEGER, userdata BLOB);
CREATE TABLE category_groups (rowid INTEGER PRIMARY KEY, name TEXT, perspective TEXT, group_key INTEGER, sort INTEGER, color TEXT, expanded INTEGER, currency TEXT, userdata BLOB);
CREATE TABLE payments (rowid INTEGER PRIMARY KEY, version REAL, uuid BLOB, tombstone INTEGER, type INTEGER, sender INTEGER, recipient INTEGER, name TEXT, purpose TEXT, amount REAL, currency TEXT, category INTEGER, scheduled_or_transmitted INTEGER, standing_order_end INTEGER, "transaction" INTEGER, template_group INTEGER, data BLOB);
CREATE TABLE pins (bank_key INTEGER PRIMARY KEY, pin TEXT);
CREATE TABLE recipients (local_account_key INTEGER, name TEXT, owner TEXT, account TEXT, subaccount TEXT, bankcode TEXT, iban TEXT, bic TEXT, type INTEGER);
CREATE TABLE securities (rowid INTEGER PRIMARY KEY, account_key INTEGER, ident TEXT, isin TEXT, wpn TEXT, symbol TEXT, quantity REAL, quantity_cur TEXT, amount REAL, amount_cur TEXT, ocmt REAL, ocmt_cur TEXT, purchase REAL, purchase_cur TEXT, price REAL, price_cur TEXT, exch REAL, trade_date INTEGER, trade_tsp INTEGER, purchase_tsp INTEGER, market TEXT, comment TEXT, userdata BLOB, visited INTEGER, deleted INTEGER, asset_class INTEGER);
CREATE TABLE template_groups (rowid INTEGER PRIMARY KEY, version REAL, uuid BLOB, tombstone INTEGER, data BLOB);
CREATE TABLE statements (rowid INTEGER PRIMARY KEY, account_key INTEGER, name TEXT, directory TEXT, filename TEXT, created_tsp INTEGER, fetched_tsp INTEGER, orderid INTEGER, userorder INTEGER, imported INTEGER, visited INTEGER, deleted INTEGER, number TEXT, year TEXT, identifier BLOB, digest TEXT);
CREATE TABLE transactions (rowid INTEGER PRIMARY KEY, local_account_key INTEGER, account TEXT, bankcode TEXT, amount REAL, currency TEXT, timestamp INTEGER, value_timestamp INTEGER, pn TEXT, eref TEXT, mref TEXT, kref TEXT, cred TEXT, dept TEXT, rtcd TEXT, rtrn TEXT, ocmt REAL, ocmt_cur TEXT, chgs REAL, chgs_cur TEXT, coam REAL, coam_cur TEXT, oamt REAL, oamt_cur TEXT, exch REAL, abwe TEXT, abwa TEXT, seq TEXT, comment TEXT, attachment TEXT, booked INTEGER, nopretty INTEGER, unformatted_type TEXT, unformatted_name TEXT, unformatted_purpose TEXT, identifier TEXT, name TEXT, a1490107618 TEXT, visited INTEGER, checkmark INTEGER, splitted INTEGER, split_key INTEGER, reverse_key INTEGER, category_key INTEGER);
"#;

// Invented data only (public example IBANs, fictional names).
const DATA: &str = r#"
INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
  (1, 'DE', '20041111', '1234567', '1234567', 'GEHEIM-1', 'comdirect', 'SYS', 'LS'),
  (2, 'DE', '52090000', 'VRNK4711', 'VRNK4711', 'GEHEIM-2', 'Volksbank Kassel Göttingen', 'SYS', 'LS'),
  (3, 'DE', '12345678', 'max.m', '', 'GEHEIM-3', 'Sparkasse Musterstadt', 'SYS', 'LS');
INSERT INTO pins (bank_key, pin) VALUES (1, '11111'), (2, '22222'), (3, '33333');
INSERT INTO account_groups (rowid, name, group_key, sort) VALUES (1, 'Privat', 0, 1);
INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
  (1, 1, '0532013000', '20041111', 0, 'DE89 3704 0044 0532 0130 00', 'EUR', 'Girokonto', 'Max Mustermann', 0, 0, 1, 50.0, 1, 'GEHEIM'),
  (2, 1, '4711', '20041111', 0, '', 'EUR', 'Visa-Karte', 'Max Mustermann', 0, 3, 2, 0, 1, 'GEHEIM'),
  (3, 1, '9999', '20041111', 1, '', 'EUR', 'Depot', 'Max Mustermann', 0, 7, 3, 0, 0, 'GEHEIM'),
  (4, 3, '1000', '12345678', 0, '', 'USD', 'Dollar-Konto', 'Max Mustermann', 0, 0, 4, 10.5, 0, 'GEHEIM');
INSERT INTO balances (account_key, currency, timestamp, initial_balance) VALUES
  (1, 'EUR', 1104580800, 80.0),
  (1, 'EUR', 1577880000, 100.0);
INSERT INTO category_groups (rowid, name, group_key, sort) VALUES
  (1, 'Haushalt', 0, 1), (2, 'Wohnen', 0, 2), (3, 'Nebenkosten', 2, 1);
INSERT INTO categories (rowid, name, type, group_key, sort) VALUES
  (1, '', 0, 0, 0),
  (2, 'Supermarkt', 1, 1, 1),
  (3, 'Gehalt', 1, 0, 2),
  (4, 'Strom', 1, 3, 1),
  (5, 'Steuern / Büro', 1, 0, 3);
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, pn, eref, mref, cred, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (1, 1, 'DE02120300000000202051', 'BYLADEM1001', 2500.0, 'EUR', 1104580800, 1104580800, 'X', '', '', '', 'erstes Gehalt', 1, 'GUTSCHRIFT', 'Gehalt Januar', 'Arbeitgeber GmbH', 1, 0, 1, 3),
  (2, 1, 'DE02100100100006820101', 'PBNKDEFFXXX', -45.67, 'EUR', 1772712000, 1772712000, '', 'E2E-1', 'MANDAT-1', 'DE98ZZZ09999999999', '', 1, 'LASTSCHRIFT', 'Einkauf Filiale 12', 'REWE Markt', 0, 0, 2, 2),
  (3, 1, '12345', '10010010', -12.3, 'EUR', 1772798400, 0, '', '', '', '', '', 1, 'KARTENZAHLUNG', 'Brötchen', 'Bäckerei Schmidt', 0, 0, 3, 1),
  (4, 1, '', '', -9.99, 'EUR', 1772971200, 0, '', '', '', '', '', 0, 'VORMERKUNG', 'Vorgemerkt', 'Streaming AG', 0, 0, 4, 1),
  (5, 1, '', '', -100.0, 'EUR', 1772884800, 0, '', '', '', '', '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Kaufhaus Muster', 0, 1, 5, 1),
  (6, 1, '', '', -60.0, 'EUR', 1772884800, 0, '', '', '', '', '', 1, 'KARTENZAHLUNG', 'Einkauf Lebensmittel', 'Kaufhaus Muster', 0, 0, 5, 2),
  (7, 1, '', '', -40.0, 'EUR', 1772884800, 0, '', '', '', '', '', 1, 'KARTENZAHLUNG', 'Einkauf Lampe', 'Kaufhaus Muster', 0, 0, 5, 4),
  (8, 2, '', '', -19.99, 'EUR', 1709208000, 0, '', '', '', '', 'Abo kündigen', 1, 'KARTENZAHLUNG', 'Monatsabo', 'Streaming AG', 0, 0, 8, 5),
  (9, 4, '', '', 25.255, 'USD', 1772712000, 0, '', '', '', '', '', 1, 'GUTSCHRIFT', 'Dividende', 'Muster Inc', 0, 0, 9, 1);
INSERT INTO recipients (local_account_key, name, iban) VALUES (1, 'Erika Mustermann', 'DE02120300000000202051');
-- Depot: balance only in the displayed-balance blob, positions in securities (one sold)
UPDATE accounts SET balances = CAST('12:12345.670000,3:EUR,' AS BLOB), balance_tsp = 1772884800 WHERE rowid = 3;
INSERT INTO securities (rowid, account_key, ident, isin, wpn, quantity, amount, amount_cur, purchase, price, trade_date, deleted) VALUES
  (1, 3, 'Muster World ETF', 'IE00B4L5Y983', 'A0RPWH', 12.5, 1000.0, 'EUR', 70.0, 80.0, 1772884800, 0),
  (2, 3, 'Liquidität', '', '', NULL, 345.67, 'EUR', NULL, NULL, 1772884800, 0),
  (3, 3, 'Verkauft AG', 'DE0000000001', '', 1, 1, 'EUR', 1, 1, 1772884800, 1);
"#;

fn temp(name: &str) -> PathBuf {
    crate::test_support::thread_temp_path(&format!("mmdb-{name}"))
}

pub(crate) fn fake_db_with(compat3: bool, extra: &str) -> String {
    crate::test_support::fast_password_hashing();
    let path = temp("src.sqlite");
    let c = Connection::open(&path).unwrap();
    c.execute_batch(&format!("PRAGMA key = '{}';", PW.replace('\'', "''")))
        .unwrap();
    if compat3 {
        c.execute_batch("PRAGMA cipher_compatibility = 3;").unwrap();
    }
    Vault::skip_disk_sync_in_tests(&c, "main");
    c.execute_batch(SCHEMA).unwrap();
    c.execute_batch(DATA).unwrap();
    c.execute_batch(extra).unwrap();
    path.to_string_lossy().to_string()
}

fn fake_db_unencrypted() -> String {
    let path = temp("plain-src.sqlite");
    let c = Connection::open(&path).unwrap();
    Vault::skip_disk_sync_in_tests(&c, "main");
    c.execute_batch(SCHEMA).unwrap();
    c.execute_batch(DATA).unwrap();
    path.to_string_lossy().to_string()
}

pub(crate) fn fake_db() -> String {
    fake_db_with(false, "")
}

/// An account under the Volksbank login, which has none in `DATA`: the import
/// sets up a login only for a bank with an imported account (#1437).
const VOLKSBANK_ACCOUNT: &str = "INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
  (5, 2, '4712', '52090000', 0, '', 'EUR', 'Volksbank-Konto', 'Max Mustermann', 0, 0, 5, 0, 1, 'GEHEIM');";

fn vault() -> Arc<Vault> {
    Vault::open(
        temp("vault.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap()
}

/// Options as the UI would send them: every account, suggested kind and target.
pub(crate) fn options_from(
    p: &MoneyMoneyDbPreview,
    connections: bool,
) -> MoneyMoneyDbImportOptions {
    MoneyMoneyDbImportOptions {
        accounts: p
            .accounts
            .iter()
            .map(|a| MoneyMoneyDbAccountChoice {
                mm_id: a.mm_id,
                import: true,
                kind: a.suggested_kind,
                target_account_id: a.existing_account_id,
            })
            .collect(),
        import_categories: true,
        import_notes: true,
        create_connections: connections,
        import_groups: true,
        import_statements: true,
        statements_dir: None,
        bank_choices: vec![],
        import_transfer_templates: true,
        extra_statement_files: vec![],
        category_edits: vec![],
    }
}

fn confirm_targets(v: &Vault, path: &str, options: &mut MoneyMoneyDbImportOptions) {
    let preview = v
        .preview_moneymoney_database(path.into(), PW.into(), None)
        .unwrap();
    for choice in &mut options.accounts {
        if let Some(account) = preview.accounts.iter().find(|a| a.mm_id == choice.mm_id) {
            choice.target_account_id = account.existing_account_id;
        }
    }
}

/// The Enable Banking option the preview offers for a bank, if any.
fn eb_option(p: &MoneyMoneyDbPreview, bank: i64) -> Option<MoneyMoneyDbConnectionOption> {
    p.banks
        .iter()
        .find(|b| b.mm_id == bank)?
        .connection_options
        .iter()
        .find(|o| o.via == MoneyMoneyDbConnectionVia::EnableBanking)
        .cloned()
}

/// (amount, category name, note) of the splits of booking `id`.
fn split_lines(v: &Vault, id: i64) -> Vec<(i64, String, String)> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare(
            "SELECT s.amount_cents, IFNULL(c.name, ''), s.note FROM transaction_splits s
               LEFT JOIN categories c ON c.id = s.category_id
              WHERE s.transaction_id = ?1 ORDER BY s.id",
        )
        .unwrap();
    q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn bookings(v: &Vault, account_id: i64) -> Vec<crate::models::Booking> {
    v.list_transactions(BookingFilter {
        account_ids: vec![account_id],
        ..Default::default()
    })
    .unwrap()
    .transactions
}

fn account_by_name(v: &Vault, name: &str) -> crate::models::Account {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == name)
        .unwrap()
}

fn account_by_id(v: &Vault, id: i64) -> crate::models::Account {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == id)
        .unwrap()
}

#[test]
fn amount_and_date_conversion_edge_cases() {
    assert_eq!(real_to_cents(1234.56), Some(123_456));
    assert_eq!(real_to_cents(-45.67), Some(-4567));
    assert_eq!(real_to_cents(0.285), Some(29)); // (0.285 * 100.0).round() would give 28
    assert_eq!(real_to_cents(-0.285), Some(-29));
    assert_eq!(real_to_cents(0.1 + 0.2), Some(30));
    assert_eq!(real_to_cents(-0.004), Some(0));
    assert_eq!(real_to_cents(-0.005), Some(-1));
    assert_eq!(real_to_cents(1e-9), Some(0));
    assert_eq!(real_to_cents(99_999_999.99), Some(9_999_999_999));
    assert_eq!(real_to_cents(f64::NAN), None);
    assert_eq!(real_to_cents(f64::INFINITY), None);
    assert_eq!(unix_to_date(1104580800).as_deref(), Some("2005-01-01"));
    assert_eq!(unix_to_date(1709208000).as_deref(), Some("2024-02-29"));
    // 12:00 UTC is the convention; the whole UTC day maps to the same date
    assert_eq!(
        unix_to_date(1104580800 - 12 * 3600).as_deref(),
        Some("2005-01-01")
    );
    assert_eq!(
        unix_to_date(1104580800 + 12 * 3600 - 1).as_deref(),
        Some("2005-01-01")
    );
    assert_eq!(unix_to_date(0).as_deref(), Some("1970-01-01"));
}

#[test]
fn wrong_password_and_missing_file() {
    let path = fake_db();
    let v = vault();
    let err = v
        .preview_moneymoney_database(path.clone(), "falsch".into(), None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Authentication { .. }));
    assert!(err.to_string().contains("Falsches Passwort"));
    assert!(!err.to_string().contains("falsch\""));
    let err = v
        .preview_moneymoney_database(path, String::new(), None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Authentication { .. }));
    let err = v
        .preview_moneymoney_database("/nonexistent/MoneyMoney.sqlite".into(), PW.into(), None)
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
    // an unencrypted SQLite file that is not MoneyMoney's
    let plain = temp("plain.sqlite");
    Connection::open(&plain)
        .unwrap()
        .execute_batch("CREATE TABLE x (a);")
        .unwrap();
    let err = v
        .preview_moneymoney_database(plain.to_string_lossy().to_string(), PW.into(), None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Authentication { .. }));
}

#[test]
fn unencrypted_database_opens_with_empty_password() {
    let path = fake_db_unencrypted();
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), String::new(), None)
        .unwrap();
    assert_eq!(p.accounts.len(), 4);
    // a password typed for an unencrypted file is ignored, not "wrong"
    let p = v
        .preview_moneymoney_database(path, PW.into(), None)
        .unwrap();
    assert_eq!(p.accounts.len(), 4);
}

#[test]
fn encrypted_database_without_password_explains_moneymoney_key() {
    // MoneyMoney encrypts with a key of its own when no database password
    // is set; an empty password must say so instead of "wrong password".
    let enc = fake_db();
    let err = vault()
        .preview_moneymoney_database(enc, String::new(), None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Authentication { .. }));
    let msg = err.to_string();
    assert!(
        msg.contains("(nicht in GiroCrab)") && msg.contains("Datenbank-Passwort"),
        "{msg}"
    );
    assert!(!msg.contains("Falsches Passwort"), "{msg}");
}

#[test]
fn plain_sqlite_header_detection() {
    let plain = fake_db_unencrypted();
    assert!(is_plain_sqlite(&plain));
    assert!(!is_plain_sqlite(&fake_db()));
    // too short / missing files are not plain SQLite
    let short = temp("short.sqlite");
    std::fs::write(&short, b"SQLite").unwrap();
    assert!(!is_plain_sqlite(&short.to_string_lossy()));
    assert!(!is_plain_sqlite("/nonexistent/MoneyMoney.sqlite"));
}

#[test]
fn older_cipher_compatibility_3_opens() {
    let path = fake_db_with(true, "");
    let p = vault()
        .preview_moneymoney_database(path, PW.into(), None)
        .unwrap();
    assert_eq!(p.accounts.len(), 4);
}

#[test]
fn source_file_bytes_unchanged_after_preview_and_import() {
    let path = fake_db();
    let before = std::fs::read(&path).unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, true))
        .unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, true))
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );
    // and the connection really is read-only
    let c = open_source(&path, &SecretString::new(PW.into())).unwrap();
    assert!(c.execute("DELETE FROM pins", []).is_err());
}

#[test]
fn preview_lists_accounts_banks_categories_and_totals() {
    let v = vault();
    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    let giro = p.accounts.iter().find(|a| a.mm_id == 1).unwrap();
    assert_eq!(giro.iban, "DE89370400440532013000");
    assert_eq!(giro.group_name, "Privat");
    assert_eq!(giro.bank_name, "comdirect");
    assert_eq!(giro.suggested_kind, AccountKind::Checking);
    // 4 = salary, REWE, bakery, the split booking (its parts + pending not counted)
    assert_eq!((giro.booking_count, giro.pending_count), (4, 1));
    assert_eq!(giro.first_date.as_deref(), Some("2005-01-01"));
    assert_eq!(giro.last_date.as_deref(), Some("2026-03-07"));
    // newest `balances` row (100,00, 2020-01-01) + booked bookings from that
    // date on (parent, not parts); the 2005 salary is part of the initial balance
    assert_eq!(giro.computed_balance_cents, 10_000 - 4567 - 1230 - 10_000);
    assert!(giro.balance_source.contains("Saldenverlauf"));
    let kind = |id: i64| {
        p.accounts
            .iter()
            .find(|a| a.mm_id == id)
            .unwrap()
            .suggested_kind
    };
    assert_eq!(kind(2), AccountKind::CreditCard);
    assert_eq!(kind(3), AccountKind::Brokerage);
    let usd = p.accounts.iter().find(|a| a.mm_id == 4).unwrap();
    assert_eq!(usd.currency, "USD");
    // accounts.initial_balance (10,50) + 25,255 → 25,26
    assert_eq!(usd.computed_balance_cents, 1050 + 2526);
    assert_eq!(
        p.category_paths,
        vec![
            "Gehalt",
            "Steuern / Büro",
            "Haushalt › Supermarkt",
            "Wohnen › Nebenkosten › Strom"
        ]
    );
    assert_eq!(
        (p.total_bookings, p.pending_bookings, p.split_parts),
        (6, 1, 0)
    );
    assert_eq!(p.notes_count, 2);
    assert_eq!(p.date_range_start.as_deref(), Some("2005-01-01"));
    let bank = |id: i64| p.banks.iter().find(|b| b.mm_id == id).unwrap();
    assert_eq!(bank(1).connector, Some(ConnectorKind::Comdirect));
    assert_eq!(bank(1).login_name, "1234567");
    assert_eq!(
        bank(2).connector,
        Some(ConnectorKind::VolksbankKasselGoettingen)
    );
    assert_eq!(bank(3).connector, None);
    assert_eq!(bank(1).account_count, 3);
    // the preview never stores anything
    assert!(v.list_accounts().unwrap().is_empty());
    assert!(v.list_bank_connections().unwrap().is_empty());
}

#[test]
fn import_categories_splits_pending_notes_and_balance() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!((r.accounts_created, r.accounts_merged), (4, 0));
    assert_eq!(
        (r.bookings_new, r.bookings_duplicates, r.pending_skipped),
        (6, 0, 1)
    );
    assert_eq!(r.notes_imported, 2);
    // Haushalt, Supermarkt, Gehalt, Wohnen, Nebenkosten, Strom, Steuern / Büro
    assert_eq!(r.categories_created, 7);
    assert_eq!(r.connections_created, 0);

    let giro = account_by_name(&v, "Girokonto");
    assert_eq!(giro.iban, "DE89370400440532013000");
    assert_eq!(giro.bank_name, "comdirect");
    assert_eq!(giro.balance_cents, 10_000 - 4567 - 1230 - 10_000);
    assert_eq!(giro.balance_date, "2026-03-07");
    let bs = bookings(&v, giro.id);
    assert_eq!(bs.len(), 4);
    let find = |name: &str, cents: i64| {
        bs.iter()
            .find(|b| b.counterparty == name && b.amount_cents == cents)
            .unwrap_or_else(|| panic!("{name} {cents}"))
    };
    // grouped category path
    let rewe = find("REWE Markt", -4567);
    assert_eq!(rewe.category_path, "Haushalt › Supermarkt");
    assert_eq!(rewe.counterparty_iban, "DE02100100100006820101");
    assert_eq!(rewe.booking_text, "LASTSCHRIFT");
    assert!(rewe.purpose.starts_with("Einkauf Filiale 12"));
    assert!(rewe.purpose.contains("MREF: MANDAT-1"));
    assert!(rewe.purpose.contains("CRED: DE98ZZZ09999999999"));
    assert!(rewe.purpose.contains("EREF: E2E-1"));
    assert_eq!(rewe.booking_date, "2026-03-05");
    // uncategorised in MoneyMoney → no MoneyMoney category
    let bakery = find("Bäckerei Schmidt", -1230);
    assert_ne!(bakery.category_source, CategorySource::Manual);
    assert_eq!(bakery.counterparty_iban, ""); // "12345" is no IBAN
    assert_eq!(bakery.value_date, "");
    // note
    let salary = find("Arbeitgeber GmbH", 250_000);
    assert_eq!(salary.note, "erstes Gehalt");
    assert_eq!(salary.category_path, "Gehalt");
    assert_eq!(salary.booking_date, "2005-01-01");
    // #877: the split booking is one booking, its parts are splits with their
    // categories and, as note, the purpose where it differs from the booking's
    let whole = find("Kaufhaus Muster", -10_000);
    assert_eq!(
        split_lines(&v, whole.id),
        vec![
            (-6000, "Supermarkt".into(), "Einkauf Lebensmittel".into()),
            (-4000, "Strom".into(), "Einkauf Lampe".into()),
        ]
    );
    assert!(
        !bs.iter()
            .any(|b| b.amount_cents == -6000 || b.amount_cents == -4000)
    );
    // pending not imported
    assert!(!bs.iter().any(|b| b.counterparty == "Streaming AG"));

    // category name containing " / " stays one category
    let visa = account_by_name(&v, "Visa-Karte");
    assert_eq!(visa.kind, AccountKind::CreditCard);
    let vb = bookings(&v, visa.id);
    assert_eq!(vb[0].category_path, "Steuern / Büro");
    assert_eq!(vb[0].note, "Abo kündigen");
    let groups = v.list_account_groups().unwrap();
    assert!(
        groups
            .iter()
            .any(|g| g.name == "Kreditkarten" && g.accounts.iter().any(|a| a.id == visa.id))
    );
    assert!(
        groups
            .iter()
            .any(|g| g.name == "Depots & ETFs" && g.accounts.iter().any(|a| a.name == "Depot"))
    );
    let usd = account_by_name(&v, "Dollar-Konto");
    assert_eq!(usd.currency, "USD");
    assert_eq!(bookings(&v, usd.id)[0].amount_cents, 2526);

    // #212: MoneyMoney's opening balances carry over undated (MoneyMoney has
    // no cut-off date) and keep driving the balance. The balance-history row
    // (100 € on 2020-01-01) is moved before the 2005 salary of 2500 €.
    assert!(giro.balance_derived);
    assert_eq!(
        (
            giro.opening_balance_cents,
            giro.opening_balance_date.as_str()
        ),
        (Some(10_000 - 250_000), "")
    );
    assert_eq!(giro.balance_cents, 10_000 - 4567 - 1230 - 10_000);
    assert_eq!(
        (usd.opening_balance_cents, usd.opening_balance_date.as_str()),
        (Some(1050), "")
    );
    assert_eq!(usd.balance_cents, 1050 + 2526);
    assert_eq!(visa.opening_balance_cents, None);
    assert_eq!(account_by_name(&v, "Depot").opening_balance_cents, None);
    v.calibrate_account_opening_balance(giro.id, 0).unwrap();
    let giro = account_by_name(&v, "Girokonto");
    assert_eq!(
        giro.opening_balance_cents,
        Some(4567 + 1230 + 10_000 - 250_000)
    );
    assert_eq!(giro.balance_cents, 0);
}

#[test]
fn reimport_is_idempotent() {
    let v = vault();
    let path = fake_db_with(false, VOLKSBANK_ACCOUNT);
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let first = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, true))
        .unwrap();
    let count = |v: &Vault| {
        let db = v.db().unwrap();
        let q = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        (
            q("SELECT count(*) FROM accounts"),
            q("SELECT count(*) FROM transactions"),
            q("SELECT count(*) FROM categories"),
            q("SELECT count(*) FROM bank_connections"),
            q("SELECT count(*) FROM settings WHERE key LIKE 'pin.conn.%'"),
        )
    };
    let after_first = count(&v);
    // second run with the options a fresh preview suggests …
    let p2 = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert!(p2.accounts.iter().all(|a| a.existing_account_id.is_some()));
    assert!(
        p2.banks[..2]
            .iter()
            .all(|b| b.existing_connection_id.is_some())
    );
    let second = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p2, true))
        .unwrap();
    // … and a third one that still says "new account" everywhere
    assert!(
        v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
            .is_err()
    );
    assert_eq!((second.accounts_created, second.accounts_merged), (0, 5));
    assert_eq!(
        (second.bookings_new, second.bookings_duplicates),
        (0, first.bookings_new)
    );
    assert_eq!(
        (second.categories_created, second.connections_created),
        (0, 0)
    );
    assert_eq!(second.connections_existing, 2);
    assert_eq!(count(&v), after_first);
    assert_eq!(
        account_by_name(&v, "Girokonto").balance_cents,
        10_000 - 4567 - 1230 - 10_000
    );
}

/// Imports `path` into a fresh vault; the Girokonto's id.
fn import_giro(v: &Vault, path: &str, categories: bool) -> i64 {
    import_with(v, path, |o| o.import_categories = categories);
    account_by_name(v, "Girokonto").id
}

/// The result's booking issues as (account, date, amount, name, kind).
fn issues(
    r: &MoneyMoneyDbImportResult,
) -> Vec<(&str, &str, Option<i64>, &str, MoneyMoneyDbIssueKind)> {
    r.booking_issues
        .iter()
        .map(|i| {
            assert_eq!(i.currency, "EUR");
            (
                i.account.as_str(),
                i.booking_date.as_str(),
                i.amount_cents,
                i.name.as_str(),
                i.kind,
            )
        })
        .collect()
}

/// The kinds of the result's booking issues.
fn issue_kinds(r: &MoneyMoneyDbImportResult) -> Vec<MoneyMoneyDbIssueKind> {
    r.booking_issues.iter().map(|i| i.kind).collect()
}

/// Preview + import of `path` with the UI's options, adjusted by `tweak`.
fn import_with(
    v: &Vault,
    path: &str,
    tweak: impl FnOnce(&mut MoneyMoneyDbImportOptions),
) -> MoneyMoneyDbImportResult {
    try_import_with(v, path, tweak).unwrap()
}

/// [`import_with`] for an import that may be refused.
fn try_import_with(
    v: &Vault,
    path: &str,
    tweak: impl FnOnce(&mut MoneyMoneyDbImportOptions),
) -> CoreResult<MoneyMoneyDbImportResult> {
    let p = v
        .preview_moneymoney_database(path.into(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    tweak(&mut o);
    v.import_moneymoney_database(path.into(), PW.into(), o)
}

/// The Girokonto's only booking of `cents`.
fn one_booking(v: &Vault, account: i64, cents: i64) -> crate::models::Booking {
    let mut bs: Vec<_> = bookings(v, account)
        .into_iter()
        .filter(|b| b.amount_cents == cents)
        .collect();
    assert_eq!(bs.len(), 1, "{cents}");
    bs.remove(0)
}

#[test]
fn bank_adopts_the_split_booking() {
    let v = vault();
    let giro = import_giro(&v, &fake_db(), true);
    let whole = one_booking(&v, giro, -10_000);
    let db = v.db().unwrap();
    // the bank delivers the whole amount, which no single part had (#877)
    assert!(
        crate::importers::moneymoney_import::adopt_import(
            &db,
            giro,
            "bank-9",
            "2026-03-07",
            -10_000,
            "",
            "Kaufhaus Muster",
            "Einkauf",
            "KARTENZAHLUNG"
        )
        .unwrap()
    );
    drop(db);
    let after = one_booking(&v, giro, -10_000);
    assert_eq!(after.id, whole.id);
    assert_eq!(split_lines(&v, whole.id).len(), 2);
}

#[test]
fn split_booking_goes_onto_a_bank_booking_already_there() {
    let v = vault();
    let acc = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Girokonten", "building.columns", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, iban, currency, kind, balance_cents)
             VALUES (?1, 'abc-123', 'Mein Giro', 'DE89370400440532013000', 'EUR', 'checking', 0)",
            [gid],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (?1, 'bank-2', '2026-03-07', -10000, 'Kaufhaus Muster', 'Einkauf')",
            [id],
        )
        .unwrap();
        id
    };
    let path = fake_db();
    let import = || import_with(&v, &path, |o| o.accounts.retain(|c| c.mm_id == 1));
    import();
    let whole = one_booking(&v, acc, -10_000);
    assert_eq!(whole.external_id, "bank-2");
    assert_eq!(
        split_lines(&v, whole.id)
            .iter()
            .map(|l| (l.0, l.1.as_str()))
            .collect::<Vec<_>>(),
        vec![(-6000, "Supermarkt"), (-4000, "Strom")]
    );
    // splits the user removed are not brought back
    v.set_transaction_splits(whole.id, vec![]).unwrap();
    import();
    assert_eq!(one_booking(&v, acc, -10_000).id, whole.id);
    assert!(split_lines(&v, whole.id).is_empty());
}

/// An account imported before #877: the split booking's parts as bookings of their own
/// (`counterparty`, `purpose` per part) instead of the whole booking. Returns their ids.
fn pre_877_parts(v: &Vault, giro: i64, parts: &[(&str, i64, &str, &str)]) -> Vec<i64> {
    let whole = bookings(v, giro)
        .into_iter()
        .find(|b| b.amount_cents == -10_000 && b.split_count > 0)
        .unwrap();
    let db = v.db().unwrap();
    db.execute("DELETE FROM transactions WHERE id = ?1", [whole.id])
        .unwrap();
    parts
        .iter()
        .map(|(ext, cents, name, purpose)| {
            db.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
                 VALUES (?1, ?2, '2026-03-07', ?3, ?4, ?5)",
                params![giro, ext, cents, name, purpose],
            )
            .unwrap();
            db.last_insert_rowid()
        })
        .collect()
}

const OLD_PARTS: &[(&str, i64, &str, &str)] = &[
    ("mm-a-0", -6000, "Kaufhaus Muster", "Einkauf Lebensmittel"),
    ("mm-b-0", -4000, "Kaufhaus Muster", "Einkauf Lampe"),
];

/// #877: a new import of the database folds the parts an earlier import brought over as
/// bookings into the split booking, with what the user set on them since.
#[test]
fn reimport_folds_the_parts_of_an_earlier_import() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    let own = v
        .create_category("Geschenke".into(), None, String::new(), String::new())
        .unwrap();
    v.set_transaction_category(ids[1], Some(own)).unwrap();
    v.update_transaction_note(ids[0], "Wocheneinkauf".into())
        .unwrap();
    let reimport = || import_with(&v, &path, |_| {});
    let r = reimport();
    assert_eq!(r.bookings_new, 1);
    assert!(r.booking_issues.is_empty());
    let whole = one_booking(&v, giro, -10_000);
    // checked only when every part was
    assert!(!whole.checked);
    assert_eq!(
        split_lines(&v, whole.id),
        vec![
            (
                -6000,
                String::new(),
                "Wocheneinkauf · Einkauf Lebensmittel".into()
            ),
            (-4000, "Geschenke".into(), "Einkauf Lampe".into()),
        ]
    );
    let left = bookings(&v, giro);
    assert!(!left.iter().any(|b| ids.contains(&b.id)));
    let check = r
        .account_checks
        .iter()
        .find(|c| c.name == "Girokonto")
        .unwrap();
    assert_eq!(check.found_bookings, check.mm_bookings, "{check:?}");
    // a further import changes nothing and has nothing to report
    let again = reimport();
    assert_eq!(again.bookings_new, 0);
    assert!(
        again.booking_issues.is_empty(),
        "{:?}",
        again.booking_issues
    );
    assert_eq!(bookings(&v, giro).len(), left.len());
    assert_eq!(split_lines(&v, whole.id).len(), 2);
}

/// #877: the split booking an import adds for old parts is checked when every part was.
#[test]
fn reimport_checks_the_folded_booking_when_every_part_was() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    for id in pre_877_parts(&v, giro, OLD_PARTS) {
        v.set_transaction_checked(id, true).unwrap();
    }
    assert_eq!(import_with(&v, &path, |_| {}).bookings_new, 1);
    assert!(one_booking(&v, giro, -10_000).checked);
}

/// Only some parts checked: the folded booking stays unchecked; the parts' check
/// marks are not handed over one by one.
#[test]
fn reimport_leaves_the_folded_booking_unchecked_when_one_part_was_not() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    v.set_transaction_checked(ids[0], true).unwrap();
    assert_eq!(import_with(&v, &path, |_| {}).bookings_new, 1);
    assert!(!one_booking(&v, giro, -10_000).checked);
}

/// #877: the bank already delivered the whole booking next to the old parts (the
/// duplicate): it becomes the split booking and the parts go.
#[test]
fn reimport_folds_old_parts_into_the_bank_booking() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    bank_duplicate(&v, giro);
    let reimport = || import_with(&v, &path, |_| {});
    assert_eq!(reimport().bookings_new, 0);
    let whole = one_booking(&v, giro, -10_000);
    assert_eq!(whole.external_id, "bank-2");
    assert_eq!(split_lines(&v, whole.id).len(), 2);
    assert!(!bookings(&v, giro).iter().any(|b| ids.contains(&b.id)));
    // the next import finds the split booking itself
    let r = reimport();
    assert_eq!(r.bookings_new, 0);
    assert_eq!(one_booking(&v, giro, -10_000).id, whole.id);
    let check = r
        .account_checks
        .iter()
        .find(|c| c.name == "Girokonto")
        .unwrap();
    assert_eq!(check.found_bookings, check.mm_bookings, "{check:?}");
}

/// The whole booking as the bank delivered it next to the old parts. Returns its id.
fn bank_duplicate(v: &Vault, giro: i64) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
         VALUES (?1, 'bank-2', '2026-03-07', -10000, 'Kaufhaus Muster', 'Einkauf')",
        [giro],
    )
    .unwrap();
    db.last_insert_rowid()
}

/// #877: tags, linked receipts and check marks of the old parts go to the split booking.
#[test]
fn reimport_carries_tags_receipts_and_checkmarks_of_old_parts() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    let bank = bank_duplicate(&v, giro);
    let tag = v.create_tag("Urlaub".into(), String::new()).unwrap();
    v.set_booking_tags(ids[0], vec![tag.id]).unwrap();
    v.attach_document_link(ids[1], "https://archiv.example/7".into(), "Bon".into())
        .unwrap();
    for &id in &ids {
        v.set_transaction_checked(id, true).unwrap();
    }
    import_with(&v, &path, |_| {});
    let whole = one_booking(&v, giro, -10_000);
    assert_eq!(whole.id, bank);
    assert!(whole.checked);
    let db = v.db().unwrap();
    let tags: Vec<i64> = db
        .prepare("SELECT tag_id FROM transaction_tags WHERE transaction_id = ?1")
        .unwrap()
        .query_map([bank], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(tags, vec![tag.id]);
    let links: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM document_links WHERE booking_id = ?1 AND deleted_ms IS NULL",
            [bank],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(links, 1);
}

/// #877: without MoneyMoney's categories and notes the fold still keeps what is in
/// GiroCrab already: the old parts' categories and notes become the splits.
#[test]
fn reimport_folds_old_parts_without_categories_and_notes() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    let own = v
        .create_category("Geschenke".into(), None, String::new(), String::new())
        .unwrap();
    v.set_transaction_category(ids[1], Some(own)).unwrap();
    v.update_transaction_note(ids[0], "Wocheneinkauf".into())
        .unwrap();
    let r = import_with(&v, &path, |o| {
        o.import_categories = false;
        o.import_notes = false;
    });
    assert_eq!(r.bookings_new, 1);
    let whole = one_booking(&v, giro, -10_000);
    let lines = split_lines(&v, whole.id);
    assert_eq!(
        lines
            .iter()
            .map(|l| (l.0, l.1.as_str()))
            .collect::<Vec<_>>(),
        vec![(-6000, ""), (-4000, "Geschenke")]
    );
    assert!(lines[0].2.starts_with("Wocheneinkauf"), "{lines:?}");
    assert!(!bookings(&v, giro).iter().any(|b| ids.contains(&b.id)));
    let check = r
        .account_checks
        .iter()
        .find(|c| c.name == "Girokonto")
        .unwrap();
    assert_eq!(check.found_bookings, check.mm_bookings, "{check:?}");
}

/// #877: a category the user set on the bank's booking gives way to the parts, as in
/// the card portal repair (#1662): a split booking shows its parts.
#[test]
fn reimport_folds_into_a_bank_booking_categorised_by_hand() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    let bank = bank_duplicate(&v, giro);
    let own = v
        .create_category("Kaufhaus".into(), None, String::new(), String::new())
        .unwrap();
    v.set_transaction_category(bank, Some(own)).unwrap();
    import_with(&v, &path, |_| {});
    let whole = one_booking(&v, giro, -10_000);
    assert_eq!(whole.id, bank);
    assert_eq!(whole.category_id, None);
    assert_eq!(split_lines(&v, bank).len(), 2);
    assert!(!bookings(&v, giro).iter().any(|b| ids.contains(&b.id)));
}

/// #877: next to a bank booking the user deleted or split, the old parts stay what
/// they were: rows of the import, found again by the account check.
#[test]
fn reimport_keeps_old_parts_next_to_a_deleted_or_split_bank_booking() {
    let cases: [(&str, fn(&Vault, i64)); 2] = [
        ("deleted", |v, id| {
            v.db()
                .unwrap()
                .execute("UPDATE transactions SET deleted_ms = 1 WHERE id = ?1", [id])
                .unwrap();
        }),
        ("split", |v, id| {
            let part = |amount_cents| crate::models::TransactionSplitInput {
                uuid: None,
                category_id: None,
                amount_cents,
                note: String::new(),
            };
            v.set_transaction_splits(id, vec![part(-1000), part(-9000)])
                .unwrap();
        }),
    ];
    for (case, change) in cases {
        let v = vault();
        let path = fake_db();
        let giro = import_giro(&v, &path, true);
        let ids = pre_877_parts(&v, giro, OLD_PARTS);
        let bank = bank_duplicate(&v, giro);
        change(&v, bank);
        let r = import_with(&v, &path, |_| {});
        assert_eq!(r.bookings_new, 0, "{case}");
        assert_eq!(
            issue_kinds(&r),
            vec![MoneyMoneyDbIssueKind::BookingChanged],
            "{case}"
        );
        let live = bookings(&v, giro);
        assert!(
            ids.iter().all(|id| live.iter().any(|b| b.id == *id)),
            "{case}"
        );
        let check = r
            .account_checks
            .iter()
            .find(|c| c.name == "Girokonto")
            .unwrap();
        assert_eq!(check.found_bookings, check.mm_bookings, "{case}: {check:?}");
        if case == "split" {
            let lines: Vec<i64> = split_lines(&v, bank).iter().map(|l| l.0).collect();
            assert_eq!(lines, vec![-1000, -9000]);
        }
    }
}

/// A booking of its own in MoneyMoney with the first part's date, amount and name, but
/// with an IBAN (#877).
const NAMESAKE: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (43, 1, 'DE02120300000000202051', '', -60.0, 'EUR', 1772884800, 0, '', 1, 'LASTSCHRIFT', 'Kundenkarte', 'Kaufhaus Muster', 0, 0, 0, 1);
"#;

/// #877: an old part that another row of the import takes for its booking (by name,
/// one side without an IBAN) is that row's: it is not folded away.
#[test]
fn reimport_leaves_a_part_another_row_takes() {
    let path = fake_db_with(false, NAMESAKE);
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let namesake = bookings(&v, giro)
        .into_iter()
        .find(|b| b.purpose.contains("Kundenkarte"))
        .unwrap();
    v.db()
        .unwrap()
        .execute("DELETE FROM transactions WHERE id = ?1", [namesake.id])
        .unwrap();
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    let r = import_with(&v, &path, |_| {});
    assert_eq!(issue_kinds(&r), vec![MoneyMoneyDbIssueKind::OldPartsTaken]);
    let live = bookings(&v, giro);
    assert!(live.iter().any(|b| b.id == ids[0]));
    assert!(!live.iter().any(|b| b.amount_cents == -10_000));
}

/// Bookings of their own in MoneyMoney with a part's date and amount (#877).
const LOOKALIKES: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (40, 1, '', '', -60.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Brot', 'Markt X', 0, 0, 0, 1),
  (41, 1, '', '', -40.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Milch', 'Markt Y', 0, 0, 0, 1),
  (42, 1, '', '', -100.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Gutschein', 'Kaufhaus Muster', 0, 0, 0, 1);
"#;

/// #877: bank bookings a switch of the fetch way marked (`mm-switch-…`) are never taken
/// for the parts of a split booking, and neither are bookings MoneyMoney no longer has
/// once the split booking itself is here.
#[test]
fn reimport_takes_no_stranger_for_a_part() {
    // marked by a switch, with a part's date and amount: the split booking comes whole
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let whole = one_booking(&v, giro, -10_000);
    let db = v.db().unwrap();
    db.execute("DELETE FROM transactions WHERE id = ?1", [whole.id])
        .unwrap();
    // one named like the split booking's parts
    for (ext, cents, name) in [
        ("mm-switch-k1", -6000, "Kaufhaus Muster"),
        ("mm-switch-k2", -4000, "Karte 2"),
    ] {
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (?1, ?2, '2026-03-07', ?3, ?4, 'Kartenzahlung')",
            params![giro, ext, cents, name],
        )
        .unwrap();
    }
    drop(db);
    import_with(&v, &path, |_| {});
    let live = bookings(&v, giro);
    assert_eq!(
        live.iter()
            .filter(|b| b.external_id.starts_with("mm-switch-k"))
            .count(),
        2
    );
    assert_eq!(split_lines(&v, one_booking(&v, giro, -10_000).id).len(), 2);

    // the split booking imported before (without its splits), bookings with the parts'
    // date and amount gone from MoneyMoney since: they stay
    let v = vault();
    import_with(&v, &fake_db_with(false, LOOKALIKES), |o| {
        o.import_categories = false
    });
    let giro = account_by_name(&v, "Girokonto").id;
    let strangers: Vec<i64> = bookings(&v, giro)
        .iter()
        .filter(|b| b.counterparty.starts_with("Markt "))
        .map(|b| b.id)
        .collect();
    assert_eq!(strangers.len(), 2);
    assert!(import_with(&v, &path, |_| {}).booking_issues.is_empty());
    let live: Vec<i64> = bookings(&v, giro).iter().map(|b| b.id).collect();
    assert!(strangers.iter().all(|id| live.contains(id)));
}

/// #877: a booking that is a row of the import itself is never taken for a part: not
/// when the split booking's own parts were never imported (added in MoneyMoney later;
/// the split booking comes back whole),
/// and a look-alike of the whole booking does not stop old parts from being kept.
#[test]
fn reimport_never_takes_an_imported_booking_for_a_part() {
    let path = fake_db_with(false, LOOKALIKES);
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let strangers: Vec<i64> = bookings(&v, giro)
        .iter()
        .filter(|b| b.counterparty.starts_with("Markt "))
        .map(|b| b.id)
        .collect();
    assert_eq!(strangers.len(), 2);
    // the split booking is missing and has no parts: the look-alikes stay
    let whole = bookings(&v, giro)
        .into_iter()
        .find(|b| b.amount_cents == -10_000 && b.split_count > 0)
        .unwrap();
    v.db()
        .unwrap()
        .execute("DELETE FROM transactions WHERE id = ?1", [whole.id])
        .unwrap();
    // parts that were never imported: the split booking comes back whole
    assert!(import_with(&v, &path, |_| {}).booking_issues.is_empty());
    let wholes: Vec<_> = bookings(&v, giro)
        .into_iter()
        .filter(|b| b.amount_cents == -10_000 && b.split_count == 2)
        .collect();
    assert_eq!(wholes.len(), 1);
    let live: Vec<i64> = bookings(&v, giro).iter().map(|b| b.id).collect();
    assert!(strangers.iter().all(|id| live.contains(id)));

    // old parts that cannot be folded, and a look-alike of the whole booking
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    v.attach_document_to_booking(
        ids[0],
        "bon.pdf".into(),
        crate::documents::simple_pdf(&["Kassenbon".into()]),
    )
    .unwrap();
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0);
    assert_eq!(issue_kinds(&r), vec![MoneyMoneyDbIssueKind::OldPartsLinked]);
    let wholes: Vec<_> = bookings(&v, giro)
        .into_iter()
        .filter(|b| b.amount_cents == -10_000)
        .collect();
    assert_eq!(wholes.len(), 1, "only the look-alike");
    assert!(split_lines(&v, wholes[0].id).is_empty());
}

/// #877: old parts stay as they are (and the whole booking is not imported next to them)
/// when one has a stored document or a loan link, the user deleted or split one, or one
/// is gone for good.
#[test]
fn reimport_keeps_old_parts_it_cannot_fold() {
    use MoneyMoneyDbIssueKind::{OldPartsChanged, OldPartsIncomplete, OldPartsLinked};
    let cases: [(&str, MoneyMoneyDbIssueKind, fn(&Vault, i64)); 5] = [
        // gone for good: the part is not imported again, the user learns of it
        ("purged", OldPartsIncomplete, |v, id| {
            v.db()
                .unwrap()
                .execute("DELETE FROM transactions WHERE id = ?1", [id])
                .unwrap();
        }),
        ("loan", OldPartsLinked, |v, id| {
            v.db()
                .unwrap()
                .execute(
                    "INSERT INTO loan_links(transaction_id, loan_account_id, source)
                     SELECT ?1, account_id, 'manual' FROM transactions WHERE id = ?1",
                    [id],
                )
                .unwrap();
        }),
        ("document", OldPartsLinked, |v, id| {
            v.attach_document_to_booking(
                id,
                "bon.pdf".into(),
                crate::documents::simple_pdf(&["Kassenbon".into()]),
            )
            .unwrap();
        }),
        ("deleted", OldPartsChanged, |v, id| {
            v.db()
                .unwrap()
                .execute("UPDATE transactions SET deleted_ms = 1 WHERE id = ?1", [id])
                .unwrap();
        }),
        ("split", OldPartsChanged, |v, id| {
            let part = |amount_cents| crate::models::TransactionSplitInput {
                uuid: None,
                category_id: None,
                amount_cents,
                note: String::new(),
            };
            v.set_transaction_splits(id, vec![part(-1000), part(-5000)])
                .unwrap();
        }),
    ];
    for (case, kind, change) in cases {
        let v = vault();
        let path = fake_db();
        let giro = import_giro(&v, &path, true);
        let ids = pre_877_parts(&v, giro, OLD_PARTS);
        change(&v, ids[0]);
        let live = |v: &Vault| {
            bookings(v, giro)
                .iter()
                .filter(|b| ids.contains(&b.id))
                .count()
        };
        let before = live(&v);
        let r = import_with(&v, &path, |_| {});
        assert_eq!(r.bookings_new, 0, "{case}");
        assert_eq!(
            issues(&r),
            vec![(
                "Girokonto",
                "2026-03-07",
                Some(-10_000),
                "Kaufhaus Muster",
                kind
            )],
            "{case}"
        );
        assert!(
            !bookings(&v, giro).iter().any(|b| b.amount_cents == -10_000),
            "{case}"
        );
        assert_eq!(live(&v), before, "{case}");
    }
}

/// #877: a looser text match takes a booking for a part only when no other MoneyMoney
/// booking has its date and amount; the exact text finds it next to such a stranger.
#[test]
fn reimport_folds_only_parts_it_can_tell_apart() {
    let stranger = ("mm-c-0", -4000, "Bäckerei Schmidt", "Brot");
    // changed texts and a stranger with the same date and amount: nothing is folded
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(
        &v,
        giro,
        &[
            ("mm-a-0", -6000, "KAUFHAUS MUSTER GMBH", "alt"),
            ("mm-b-0", -4000, "KAUFHAUS MUSTER GMBH", "alt"),
            stranger,
        ],
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0);
    assert_eq!(
        issue_kinds(&r),
        vec![MoneyMoneyDbIssueKind::OldPartsAmbiguous]
    );
    assert!(!bookings(&v, giro).iter().any(|b| b.amount_cents == -10_000));
    assert_eq!(
        bookings(&v, giro)
            .iter()
            .filter(|b| ids.contains(&b.id))
            .count(),
        3
    );
    // the parts' own texts: folded, the stranger stays
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let mut parts = OLD_PARTS.to_vec();
    parts.push(stranger);
    let ids = pre_877_parts(&v, giro, &parts);
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 1);
    assert!(r.booking_issues.is_empty());
    assert_eq!(split_lines(&v, one_booking(&v, giro, -10_000).id).len(), 2);
    let left: Vec<i64> = bookings(&v, giro)
        .iter()
        .map(|b| b.id)
        .filter(|id| ids.contains(id))
        .collect();
    assert_eq!(left, vec![ids[2]]);
}

/// A booked booking without a readable date or amount is not imported, and the result
/// says so; a pending one is left out as pending anyway.
#[test]
fn bookings_without_date_or_amount_are_reported() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (50, 1, '', '', -12.5, 'EUR', NULL, 0, '', 1, 'KARTENZAHLUNG', 'Ohne Datum', 'Kiosk', 0, 0, 0, 1),
  (51, 1, '', '', NULL, 'EUR', 1772884800, 0, '', 1, 'UEBERWEISUNG', 'Ohne Betrag', '', 0, 0, 0, 1),
  (52, 1, '', '', NULL, 'EUR', 1772884800, 0, '', 0, 'VORMERKUNG', 'Vorgemerkt', 'Kiosk', 0, 0, 0, 1);
"#;
    let path = fake_db_with(false, extra);
    let v = vault();
    let r = import_with(&v, &path, |_| {});
    assert_eq!(
        issues(&r),
        vec![
            (
                "Girokonto",
                "",
                Some(-1250),
                "Kiosk",
                MoneyMoneyDbIssueKind::MissingDateOrAmount
            ),
            (
                "Girokonto",
                "2026-03-07",
                None,
                "Ohne Betrag",
                MoneyMoneyDbIssueKind::MissingDateOrAmount
            ),
        ]
    );
    // the rest of the database has nothing to report
    assert!(
        import_with(&vault(), &fake_db(), |_| {})
            .booking_issues
            .is_empty()
    );
}

/// #877: what the user learns about old parts: one reason per split booking, the one that
/// keeps the parts (the bank's booking deleted), even when parts are left out as well;
/// a single old part next to the split booking imported now; nothing for bookings
/// MoneyMoney no longer has once the split booking is here.
#[test]
fn reimport_reports_old_parts_once() {
    let path = fake_db();
    let renamed = [
        ("mm-a-0", -6000, "KAUFHAUS MUSTER GMBH", "alt"),
        ("mm-b-0", -4000, "KAUFHAUS MUSTER GMBH", "alt"),
    ];
    let v = vault();
    let giro = import_giro(&v, &path, true);
    pre_877_parts(&v, giro, &renamed);
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose, deleted_ms)
         VALUES (?1, 'bank-2', '2026-03-07', -10000, 'KAUFHAUS MUSTER', 'Kartenzahlung', 1)",
        [giro],
    )
    .unwrap();
    drop(db);
    let r = import_with(&v, &path, |_| {});
    assert_eq!(issue_kinds(&r), vec![MoneyMoneyDbIssueKind::BookingChanged]);

    // only one old part, its text cleaned differently back then
    let v = vault();
    let giro = import_giro(&v, &path, true);
    pre_877_parts(&v, giro, &renamed[1..]);
    let r = import_with(&v, &path, |_| {});
    assert_eq!(
        issue_kinds(&r),
        vec![MoneyMoneyDbIssueKind::OldPartsIncomplete]
    );

    // one part missing, another with a stranger of its date and amount
    let v = vault();
    let giro = import_giro(&v, &path, true);
    pre_877_parts(
        &v,
        giro,
        &[renamed[1], ("mm-c-0", -4000, "Bäckerei Schmidt", "Brot")],
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(
        issue_kinds(&r),
        vec![MoneyMoneyDbIssueKind::OldPartsIncomplete]
    );

    // one old part deleted, the other gone for good: taken apart, the gone one left out
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    let db = v.db().unwrap();
    db.execute(
        "UPDATE transactions SET deleted_ms = 1 WHERE id = ?1",
        [ids[0]],
    )
    .unwrap();
    db.execute("DELETE FROM transactions WHERE id = ?1", [ids[1]])
        .unwrap();
    drop(db);
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0);
    assert_eq!(
        issue_kinds(&r),
        vec![MoneyMoneyDbIssueKind::OldPartsIncomplete]
    );

    // bookings the database no longer has, the split booking here (deleted even): nothing
    let v = vault();
    let giro = import_giro(&v, &fake_db_with(false, LOOKALIKES), true);
    let whole = bookings(&v, giro)
        .into_iter()
        .find(|b| b.amount_cents == -10_000 && b.split_count > 0)
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET deleted_ms = 1 WHERE id = ?1",
            [whole.id],
        )
        .unwrap();
    let r = import_with(&v, &path, |_| {});
    assert!(r.booking_issues.is_empty(), "{:?}", r.booking_issues);
}

/// #877: a split booking whose old parts fold and another whose old parts are left out
/// in the same import: the report names the second one.
#[test]
fn reimport_reports_the_split_booking_whose_parts_are_left_out() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (70, 1, '', '', -80.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Z', 0, 1, 70, 1),
  (71, 1, '', '', -50.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Obst', 'Markt Z', 0, 0, 70, 2),
  (72, 1, '', '', -30.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Brot', 'Markt Z', 0, 0, 70, 4);
"#;
    let path = fake_db_with(false, extra);
    let v = vault();
    let giro = import_giro(&v, &path, true);
    pre_877_parts(&v, giro, OLD_PARTS);
    let second = one_booking(&v, giro, -8000);
    let db = v.db().unwrap();
    db.execute("DELETE FROM transactions WHERE id = ?1", [second.id])
        .unwrap();
    // one old part deleted, the other gone for good
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose, deleted_ms)
         VALUES (?1, 'mm-z-0', '2026-03-07', -5000, 'Markt Z', 'Obst', 1)",
        [giro],
    )
    .unwrap();
    drop(db);
    let r = import_with(&v, &path, |_| {});
    assert_eq!(split_lines(&v, one_booking(&v, giro, -10_000).id).len(), 2);
    assert_eq!(
        issues(&r),
        vec![(
            "Girokonto",
            "2026-03-07",
            Some(-8000),
            "Markt Z",
            MoneyMoneyDbIssueKind::OldPartsIncomplete
        )]
    );
}

/// A split booking of parts of 0.00, or one whose parts are all pending, is nothing to
/// report; a booked one whose parts are 0.00 but its amount is not is; a pending one with
/// parts in two currencies is reported with its own amount, never a sum of them (#569).
#[test]
fn split_issues_never_sum_across_currencies() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (60, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Null', 'Markt N', 0, 1, 60, 1),
  (61, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Null', 'Markt N', 0, 0, 60, 2),
  (62, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Null', 'Markt N', 0, 0, 60, 4),
  (63, 1, '', '', -30.0, 'EUR', 1772884800, 0, '', 0, 'VORMERKUNG', 'Reise', 'Markt R', 0, 1, 63, 1),
  (64, 1, '', '', -20.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Reise', 'Markt R', 0, 0, 63, 1),
  (65, 1, '', '', -11.0, 'USD', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Reise', 'Markt R', 0, 0, 63, 1),
  (66, 1, '', '', -7.5, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Kiosk', 'Markt K', 0, 1, 66, 1),
  (67, 1, '', '', -7.5, 'EUR', 1772884800, 0, '', 0, 'VORMERKUNG', 'Kiosk', 'Markt K', 0, 0, 66, 1),
  (68, 1, '', '', -5.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest', 'Markt S', 0, 1, 68, 1),
  (69, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest', 'Markt S', 0, 0, 68, 2);
"#;
    let v = vault();
    let r = import_with(&v, &fake_db_with(false, extra), |_| {});
    // a booked split booking whose only part is pending comes over as it is
    one_booking(&v, account_by_name(&v, "Girokonto").id, -750);
    let got: Vec<_> = r
        .booking_issues
        .iter()
        .map(|i| (i.name.as_str(), i.amount_cents, i.kind))
        .collect();
    assert_eq!(
        got,
        vec![
            // only parts of 0.00, but the booking's own amount is not: it is lost
            (
                "Markt S",
                Some(-500),
                MoneyMoneyDbIssueKind::SplitSumDiffers
            ),
            (
                "Markt R",
                Some(-3000),
                MoneyMoneyDbIssueKind::SplitWithoutBooking
            )
        ]
    );
}

/// A split booking that is not imported is reported once, as itself: a pending one by
/// its own date, counterparty and amount (also when not every part comes), one without a
/// date by that
/// (not also its parts), also with no part to import; a pending one whose parts are all
/// 0.00 not at all.
#[test]
fn split_issues_name_the_booking_not_imported() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (70, 1, '', '', -20.0, 'EUR', 1772884800, 0, '', 0, 'VORMERKUNG', 'Bestellung', 'Händler P', 0, 1, 70, 1),
  (71, 1, '', '', -12.0, 'EUR', 1772971200, 0, '', 1, 'KARTENZAHLUNG', 'Teil', 'Teil P', 0, 0, 70, 2),
  (72, 1, '', '', -8.0, 'EUR', 1772971200, 0, '', 0, 'VORMERKUNG', 'Teil', 'Teil P', 0, 0, 70, 4),
  (73, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 0, 'VORMERKUNG', 'Null', 'Markt Z', 0, 1, 73, 1),
  (74, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Null', 'Markt Z', 0, 0, 73, 2),
  (75, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Null', 'Markt Z', 0, 0, 73, 4),
  (76, 1, '', '', -9.0, 'EUR', NULL, 0, '', 1, 'KARTENZAHLUNG', 'Ohne Datum', 'Markt D', 0, 1, 76, 1),
  (77, 1, '', '', -5.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Ohne Datum', 'Teil D', 0, 0, 76, 2),
  (78, 1, '', '', -3.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Ohne Datum', 'Teil D', 0, 0, 76, 4),
  (79, 1, '', '', -6.0, 'EUR', NULL, 0, '', 1, 'KARTENZAHLUNG', 'Ohne Datum', 'Markt V', 0, 1, 79, 1),
  (80, 1, '', '', -6.0, 'EUR', 1772884800, 0, '', 0, 'VORMERKUNG', 'Ohne Datum', 'Teil V', 0, 0, 79, 2),
  (81, 1, '', '', -2.0, 'EUR', NULL, 0, '', 1, 'KARTENZAHLUNG', 'Ohne Datum', 'Markt W', 0, 1, 81, 1),
  (82, 1, '', '', -2.0, 'EUR', 1772884800, 0, '', 0, 'VORMERKUNG', 'Ohne Datum', 'Teil W', 0, 0, 81, 2);
"#;
    let r = import_with(&vault(), &fake_db_with(false, extra), |_| {});
    assert_eq!(
        issues(&r),
        vec![
            (
                "Girokonto",
                "2026-03-07",
                Some(-2000),
                "Händler P",
                MoneyMoneyDbIssueKind::SplitWithoutBooking
            ),
            (
                "Girokonto",
                "",
                Some(-900),
                "Markt D",
                MoneyMoneyDbIssueKind::MissingDateOrAmount
            ),
            // also with no part to import (only a pending one)
            (
                "Girokonto",
                "",
                Some(-600),
                "Markt V",
                MoneyMoneyDbIssueKind::MissingDateOrAmount
            ),
            (
                "Girokonto",
                "",
                Some(-200),
                "Markt W",
                MoneyMoneyDbIssueKind::MissingDateOrAmount
            ),
        ]
    );
}

/// A booked split booking whose parts are all pending comes over as it is. Once
/// MoneyMoney has booked the parts, the next import turns that booking into the split
/// booking: there is exactly one of it, never the whole next to its parts, and the
/// account's balance does not move.
#[test]
fn reimport_splits_the_booking_whose_parts_were_pending() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (90, 1, '', '', -24.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Q', 0, 1, 90, 1),
  (91, 1, '', '', -14.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Obst', 'Markt Q', 0, 0, 90, 2),
  (92, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Brot', 'Markt Q', 0, 0, 90, 4);
"#;
    let path = fake_db_with(false, extra);
    let v = vault();
    let first = import_with(&v, &path, |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    // the pending parts stay out: the booking as it is, no split, nothing to report
    let whole = one_booking(&v, giro, -2400);
    assert!(split_lines(&v, whole.id).is_empty());
    assert!(
        first.booking_issues.is_empty(),
        "{:?}",
        first.booking_issues
    );
    let balance = 10_000 - 4567 - 1230 - 10_000 - 2400;
    assert_eq!(account_by_id(&v, giro).balance_cents, balance);

    // MoneyMoney books the parts
    let mm = Connection::open(&path).unwrap();
    mm.execute_batch(&format!("PRAGMA key = '{}';", PW.replace('\'', "''")))
        .unwrap();
    mm.execute_batch("UPDATE transactions SET booked = 1 WHERE rowid IN (91, 92)")
        .unwrap();
    drop(mm);

    let second = import_with(&v, &path, |_| {});
    assert_eq!(second.bookings_new, 0, "not the parts next to the whole");
    assert!(
        second.booking_issues.is_empty(),
        "{:?}",
        second.booking_issues
    );
    // the same booking, now as the split booking
    let after = one_booking(&v, giro, -2400);
    assert_eq!(after.id, whole.id);
    assert_eq!(
        split_lines(&v, after.id),
        vec![
            (-1400, "Supermarkt".into(), "Obst".into()),
            (-1000, "Strom".into(), "Brot".into()),
        ]
    );
    assert!(
        !bookings(&v, giro)
            .iter()
            .any(|b| [-1400, -1000].contains(&b.amount_cents))
    );
    assert_eq!(account_by_id(&v, giro).balance_cents, balance);
    let check = |r: &MoneyMoneyDbImportResult| {
        r.account_checks
            .iter()
            .find(|c| c.name == "Girokonto")
            .unwrap()
            .clone()
    };
    assert!(
        check(&first).ok && check(&second).ok,
        "{:?} {:?}",
        check(&first),
        check(&second)
    );
    // a further import changes nothing
    let n = bookings(&v, giro).len();
    assert_eq!(import_with(&v, &path, |_| {}).bookings_new, 0);
    assert_eq!(bookings(&v, giro).len(), n);
    assert_eq!(split_lines(&v, whole.id).len(), 2);
}

/// A split booking (rowid 90, −24.00 at "Markt Q") whose two parts (91, 92) are pending.
const PENDING_SPLIT: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (90, 1, '', '', -24.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Q', 0, 1, 90, 1),
  (91, 1, '', '', -14.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Obst', 'Markt Q', 0, 0, 90, 2),
  (92, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Brot', 'Markt Q', 0, 0, 90, 4);
"#;

/// Runs `sql` on the fake MoneyMoney database at `path`: to change it between imports.
fn change_db(path: &str, sql: &str) {
    let mm = Connection::open(path).unwrap();
    mm.execute_batch(&format!("PRAGMA key = '{}';", PW.replace('\'', "''")))
        .unwrap();
    mm.execute_batch(sql).unwrap();
}

/// Parts that do not form the split of their booking are not imported next to that
/// booking, which an earlier import took whole (its parts were pending). They wait
/// until they add up; then the booking becomes the split booking. The same when the
/// booking is pending in MoneyMoney meanwhile.
#[test]
fn parts_that_do_not_add_up_wait_next_to_the_whole_booking() {
    let path = fake_db_with(false, PENDING_SPLIT);
    let v = vault();
    let first = import_with(&v, &path, |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    let whole = one_booking(&v, giro, -2400).id;
    assert!(
        first.booking_issues.is_empty(),
        "{:?}",
        first.booking_issues
    );
    let n = bookings(&v, giro).len();
    let change = |ids: &str, sql: &str| {
        change_db(
            &path,
            &format!("UPDATE transactions SET {sql} WHERE rowid IN ({ids})"),
        )
    };
    let mismatch = (
        "Girokonto",
        "2026-03-07",
        Some(-2400),
        "Markt Q",
        MoneyMoneyDbIssueKind::SplitSumDiffers,
    );
    // the parts: bookings of their own before the fix
    let held = |r: &MoneyMoneyDbImportResult, issue| {
        assert_eq!(r.bookings_new, 0, "not the parts next to the whole");
        assert_eq!(issues(r), issue);
        let bs = bookings(&v, giro);
        assert_eq!(bs.len(), n, "{:?}", bs);
        assert_eq!(one_booking(&v, giro, -2400).id, whole);
        assert!(
            bs.iter()
                .all(|b| ![-1400, -1000, -400].contains(&b.amount_cents))
        );
        assert!(split_lines(&v, whole).is_empty());
    };

    // only one of the two parts is booked. Preview and import both keep it out.
    change("91", "booked = 1");
    let preview = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let account = preview.accounts.iter().find(|a| a.mm_id == 1).unwrap();
    assert_eq!(account.new_booking_count, 0);
    held(&import_with(&v, &path, |_| {}), vec![mismatch]);

    // both booked, but they do not add up
    change("92", "booked = 1, amount = -4.0");
    held(&import_with(&v, &path, |_| {}), vec![mismatch]);

    // the booking pending in MoneyMoney: its booked parts do not move in either
    change("90", "booked = 0");
    held(
        &import_with(&v, &path, |_| {}),
        vec![(
            "Girokonto",
            "2026-03-07",
            Some(-2400),
            "Markt Q",
            MoneyMoneyDbIssueKind::SplitWithoutBooking,
        )],
    );

    // they add up and the booking is booked: it becomes the split booking
    change("90", "booked = 1");
    change("92", "amount = -10.0");
    let last = import_with(&v, &path, |_| {});
    assert_eq!(last.bookings_new, 0);
    assert!(last.booking_issues.is_empty(), "{:?}", last.booking_issues);
    assert_eq!(bookings(&v, giro).len(), n);
    assert_eq!(one_booking(&v, giro, -2400).id, whole);
    assert_eq!(
        split_lines(&v, whole),
        vec![
            (-1400, "Supermarkt".into(), "Obst".into()),
            (-1000, "Strom".into(), "Brot".into()),
        ]
    );
}

/// A plain booking of the same day, amount and counterparty as the split booking of
/// [`PENDING_SPLIT`], with another purpose.
const TWIN: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (80, 1, '', '', -24.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Kaffee', 'Markt Q', 0, 0, 80, 1);
"#;

/// An account of its own in the database (rowid 6, found by its IBAN) with three split
/// bookings (90, 93, 96), both parts of each pending: the first with the end-to-end
/// reference `EREF-24`, the second at "Müller Markt", the third a day after its
/// counterparty-less bank booking.
const BANK_FORMS: &str = r#"
INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
  (6, 3, '0006789', '12345678', 0, 'DE91 1000 0000 0123 4567 89', 'EUR', 'Girokonto 2', 'Max Mustermann', 0, 0, 6, 0, 0, 'GEHEIM');
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, eref, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (90, 6, '', '', -24.0, 'EUR', 1772884800, 0, 'EREF-24', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Q', 0, 1, 90, 1),
  (91, 6, '', '', -14.0, 'EUR', 1772884800, 0, 'EREF-24', 0, 'KARTENZAHLUNG', 'Obst', 'Markt Q', 0, 0, 90, 2),
  (92, 6, '', '', -10.0, 'EUR', 1772884800, 0, 'EREF-24', 0, 'KARTENZAHLUNG', 'Brot', 'Markt Q', 0, 0, 90, 4),
  (93, 6, '', '', -36.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Müller Markt', 0, 1, 93, 1),
  (94, 6, '', '', -20.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Obst', 'Müller Markt', 0, 0, 93, 2),
  (95, 6, '', '', -16.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Brot', 'Müller Markt', 0, 0, 93, 4),
  (96, 6, '', '', 12.34, 'EUR', 1772884800, 0, '', 1, 'GUTSCHRIFT', 'Zinsen für März', 'Abschluss Zinsen Kto 1234', 0, 1, 96, 1),
  (97, 6, '', '', 7.0, 'EUR', 1772884800, 0, '', 0, 'GUTSCHRIFT', 'Zinsen', 'Abschluss Zinsen Kto 1234', 0, 0, 96, 2),
  (98, 6, '', '', 5.34, 'EUR', 1772884800, 0, '', 0, 'GUTSCHRIFT', 'Zinsen', 'Abschluss Zinsen Kto 1234', 0, 0, 96, 4);
"#;

/// A split booking (50, −60.00 at "Kaufhaus Muster", another purpose) with one part
/// booked and one pending: the day, amount and counterparty of the first old part
/// ([`OLD_PARTS`]).
const OLD_PARTS_SPLIT: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (50, 1, '', '', -60.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf Sonstiges', 'Kaufhaus Muster', 0, 1, 50, 2),
  (51, 1, '', '', -35.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Kaffee', 'Kaufhaus Muster', 0, 0, 50, 2),
  (52, 1, '', '', -25.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Kaffee', 'Kaufhaus Muster', 0, 0, 50, 4);
"#;

/// (amount, purpose) of the account's bookings, sorted.
fn amounts(v: &Vault, account: i64) -> Vec<(i64, String)> {
    let mut out: Vec<_> = bookings(v, account)
        .into_iter()
        .map(|b| (b.amount_cents, b.purpose.clone()))
        .collect();
    out.sort();
    out
}

/// Whether the booking of such parts is here is what the import's own matching says,
/// every existing booking once. A booking that is another row's – the twin T, imported
/// before – does not make the split booking W one that is here: W never came, so its
/// booked part is a booking of its own, as before.
#[test]
fn a_booking_of_another_row_does_not_hold_the_parts_of_a_booking_never_imported() {
    let v = vault();
    let path = fake_db_with(false, TWIN);
    import_with(&v, &path, |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    let before = amounts(&v, giro);
    assert!(before.contains(&(-2400, "Kaffee".into())), "{before:?}");
    // W turns up with one of its two parts booked
    change_db(
        &path,
        &format!("{PENDING_SPLIT} UPDATE transactions SET booked = 1 WHERE rowid = 91;"),
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 1, "W's booked part");
    let after = amounts(&v, giro);
    assert!(after.contains(&(-1400, "Obst".into())), "{after:?}");
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    assert_eq!(
        issues(&r),
        vec![(
            "Girokonto",
            "2026-03-07",
            Some(-2400),
            "Markt Q",
            MoneyMoneyDbIssueKind::SplitSumDiffers
        )]
    );
}

/// Two split bookings alike in every field (90 and 93, −24.00 at "Markt Q"): the first
/// booked with both parts pending, the second pending altogether.
const TWIN_SPLITS: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (90, 1, '', '', -24.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Q', 0, 1, 90, 1),
  (91, 1, '', '', -14.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Obst', 'Markt Q', 0, 0, 90, 2),
  (92, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Brot', 'Markt Q', 0, 0, 90, 4),
  (93, 1, '', '', -24.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Einkauf', 'Markt Q', 0, 1, 93, 1),
  (94, 1, '', '', -14.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Obst', 'Markt Q', 0, 0, 93, 2),
  (95, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Brot', 'Markt Q', 0, 0, 93, 4);
"#;

/// One booking in the account is one of two split bookings alike in every field, the
/// one imported before. The other never came: its booked part is a booking of its own.
#[test]
fn one_booking_here_is_one_of_two_split_bookings_alike() {
    let v = vault();
    let path = fake_db_with(false, TWIN_SPLITS);
    let giro = import_giro(&v, &path, true);
    let before = amounts(&v, giro);
    assert_eq!(
        before.iter().filter(|a| a.0 == -2400).count(),
        1,
        "{before:?}"
    );
    // the first one's part booked, the second one booked with one part
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid IN (91, 93, 94);",
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 1, "the part of the booking never imported");
    let after = amounts(&v, giro);
    assert_eq!(
        after.iter().filter(|a| a.0 == -1400).count(),
        1,
        "{after:?}"
    );
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
}

/// Both of them imported before, their parts pending: with one part of each booked,
/// neither comes next to its booking – one booking here for each of the two.
#[test]
fn two_split_bookings_alike_here_hold_the_parts_of_each() {
    let v = vault();
    let path = fake_db_with(false, TWIN_SPLITS);
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid = 93;",
    );
    let giro = import_giro(&v, &path, true);
    let before = amounts(&v, giro);
    assert_eq!(
        before.iter().filter(|a| a.0 == -2400).count(),
        2,
        "{before:?}"
    );
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid IN (91, 94);",
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0);
    assert_eq!(amounts(&v, giro), before);
}

/// The other way round: the split booking's whole was imported before, and a plain
/// booking alike by date, amount and counterparty turns up next to its booked part.
/// The plain row matches the booking here only without its purpose, the split booking
/// by its fingerprint: that booking is the split booking's, its part stays out, and
/// the plain booking comes as its own (#2740) – the check after the import agrees.
#[test]
fn a_look_alike_plain_booking_does_not_take_the_booking_of_the_split_booking() {
    let v = vault();
    let path = fake_db_with(false, PENDING_SPLIT);
    let giro = import_giro(&v, &path, true);
    let before = amounts(&v, giro);
    change_db(
        &path,
        &format!("{TWIN} UPDATE transactions SET booked = 1 WHERE rowid = 91;"),
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 1, "the plain booking, not the part");
    let after = amounts(&v, giro);
    assert!(after.contains(&(-2400, "Kaffee".into())), "{after:?}");
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    assert!(
        !after.contains(&(-1400, "Obst".into())),
        "the part next to its booking: {after:?}"
    );
    assert!(r.account_checks[0].ok, "{:?}", r.account_checks);
}

/// A split booking (rowid 93, −14.00 at "Markt Q", purpose "Obst") with one part
/// (94, −9.00) booked and one pending: alike the booked part 91 of [`PENDING_SPLIT`].
const PART_TWIN: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (93, 1, '', '', -14.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Obst', 'Markt Q', 0, 1, 93, 2),
  (94, 1, '', '', -9.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Obst', 'Markt Q', 0, 0, 93, 2),
  (95, 1, '', '', -5.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Obst', 'Markt Q', 0, 0, 93, 4);
"#;

/// A booking imported as the part of a split booking that is not here is that part's:
/// a split booking never imported that is alike it (same date, amount, counterparty and
/// purpose) does not take it, so its own booked part is imported (#2740).
#[test]
fn a_split_booking_never_imported_does_not_take_the_booking_of_a_part() {
    let v = vault();
    let path = fake_db_with(false, PENDING_SPLIT);
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid = 91;",
    );
    let giro = import_giro(&v, &path, true);
    let before = amounts(&v, giro);
    assert!(before.contains(&(-1400, "Obst".into())), "{before:?}");
    change_db(&path, PART_TWIN);
    let r = import_with(&v, &path, |_| {});
    assert_eq!(
        r.bookings_new, 1,
        "the booked part of the new split booking"
    );
    let after = amounts(&v, giro);
    assert!(after.contains(&(-900, "Obst".into())), "{after:?}");
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    assert!(r.account_checks[0].ok, "{:?}", r.account_checks);
}

/// Two more split bookings at "Markt Q" whose parts are not all booked: 70 (−34.00) with
/// a booked part 71 alike the whole of [`PENDING_SPLIT`] (−24.00 "Einkauf"), and 100
/// (−14.00, after it) alike its part 91 by date, amount and counterparty.
const SPLIT_CHAIN: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (70, 1, '', '', -34.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Q', 0, 1, 70, 1),
  (71, 1, '', '', -24.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Q', 0, 0, 70, 2),
  (72, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Brot', 'Markt Q', 0, 0, 70, 4),
  (100, 1, '', '', -14.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Gemüse', 'Markt Q', 0, 1, 100, 1),
  (101, 1, '', '', -8.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Gemüse', 'Markt Q', 0, 0, 100, 2),
  (102, 1, '', '', -6.0, 'EUR', 1772884800, 0, '', 0, 'KARTENZAHLUNG', 'Salat', 'Markt Q', 0, 0, 100, 4);
"#;

/// A split booking whose booking a part of another took is not here, so its own parts
/// take theirs, also from a split booking that matched one only by date, amount and
/// counterparty: importing the same database again adds nothing (#2740).
#[test]
fn a_chain_of_split_bookings_apart_adds_nothing_on_a_second_import() {
    let v = vault();
    let path = fake_db_with(false, PENDING_SPLIT);
    let giro = import_giro(&v, &path, true);
    change_db(
        &path,
        &format!("{SPLIT_CHAIN} UPDATE transactions SET booked = 1 WHERE rowid = 91;"),
    );
    import_with(&v, &path, |_| {});
    let before = amounts(&v, giro);
    let again = import_with(&v, &path, |_| {});
    assert_eq!(again.bookings_new, 0, "{:?}", amounts(&v, giro));
    assert_eq!(amounts(&v, giro), before);
}

/// A plain booking identical to the split booking of [`PENDING_SPLIT`] (rowid 97: same
/// date, amount, counterparty and purpose as 90, not split).
const WHOLE_TWIN: &str = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (97, 1, '', '', -24.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Q', 0, 0, 97, 1);
"#;

/// A booking that is a plain row's by fingerprint stays that row's, also when a split
/// booking earlier in the database has the same fingerprint: importing the same
/// database again adds nothing (#2740).
#[test]
fn a_plain_booking_alike_a_split_booking_is_not_imported_twice() {
    let v = vault();
    let path = fake_db_with(
        false,
        &format!(
            "{PENDING_SPLIT} {WHOLE_TWIN} UPDATE transactions SET booked = 1 WHERE rowid = 91;"
        ),
    );
    let giro = import_giro(&v, &path, true);
    let before = amounts(&v, giro);
    let again = import_with(&v, &path, |_| {});
    assert_eq!(again.bookings_new, 0, "{:?}", amounts(&v, giro));
    assert_eq!(amounts(&v, giro), before);
    assert!(again.account_checks[0].ok, "{:?}", again.account_checks);
}

/// The same for a part: a split booking earlier in the database with the fingerprint
/// of a part's booking does not take it, so the part is not imported twice and the
/// split booking's own booked part comes (#2740).
#[test]
fn a_part_s_booking_stays_the_part_s_against_an_earlier_split_booking() {
    let v = vault();
    let path = fake_db_with(false, PENDING_SPLIT);
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid = 91;",
    );
    let giro = import_giro(&v, &path, true);
    let before = amounts(&v, giro);
    // the alike split booking a day earlier in the database, the same booking date
    change_db(
        &path,
        &format!(
            "{PART_TWIN} UPDATE transactions SET timestamp = 1772881200 WHERE rowid IN (93, 94, 95);"
        ),
    );
    let r = import_with(&v, &path, |_| {});
    let after = amounts(&v, giro);
    assert_eq!(r.bookings_new, 1, "{after:?}");
    assert!(after.contains(&(-900, "Obst".into())), "{after:?}");
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    assert_eq!(
        after.iter().filter(|a| a.0 == -1400).count(),
        1,
        "{after:?}"
    );
}

/// A whole booking in the trash is here too (the import never brings a deleted booking
/// back): its parts do not come next to it either.
#[test]
fn parts_stay_out_next_to_a_whole_booking_in_the_trash() {
    let v = vault();
    let path = fake_db_with(false, PENDING_SPLIT);
    import_with(&v, &path, |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    let whole = one_booking(&v, giro, -2400).id;
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET deleted_ms = 1 WHERE id = ?1",
            [whole],
        )
        .unwrap();
    let before = amounts(&v, giro);
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid = 91;",
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0, "not the part next to the deleted whole");
    assert_eq!(amounts(&v, giro), before);
}

/// The bank's bookings the import took for three split bookings – by the end-to-end
/// reference, by the name apart from accents, as the counterparty-less twin within two
/// days – are those bookings, whichever pass found them: their parts stay out too.
#[test]
fn a_whole_booking_here_in_the_bank_s_form_holds_its_parts() {
    let v = vault();
    let acc = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Girokonten", "building.columns", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, iban, currency, kind, balance_cents)
             VALUES (?1, 'abc-123', 'Mein Giro', 'DE91100000000123456789', 'EUR', 'checking', 0)",
            [gid],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose, end_to_end_id) VALUES
              (?1, 'bank-eref', '2026-03-07', -2400, 'MARKT Q GMBH', 'Karte 0000', 'EREF-24'),
              (?1, 'bank-fold', '2026-03-07', -3600, 'Muller Markt', 'Karte 0000', ''),
              (?1, 'bank-zins', '2026-03-06', 1234, '', 'Abschluss Zinsen Kto 1234', '')",
            [id],
        )
        .unwrap();
        id
    };
    let path = fake_db_with(false, BANK_FORMS);
    let import = || import_with(&v, &path, |o| o.accounts.retain(|c| c.mm_id == 6));
    // their parts pending, the three bookings are the bank's
    assert_eq!(import().bookings_new, 0);
    let before = amounts(&v, acc);
    assert_eq!(before.len(), 3, "{before:?}");
    // one part of each booked: none of them next to the booking that stands in for its own
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid IN (91, 94, 97);",
    );
    let r = import();
    assert_eq!(r.bookings_new, 0);
    assert_eq!(amounts(&v, acc), before);
    // the cause stays the issue's kind: that the parts stayed out says the Abrufprotokoll
    assert_eq!(
        issue_kinds(&r),
        [
            MoneyMoneyDbIssueKind::SplitSumDiffers,
            MoneyMoneyDbIssueKind::SplitSumDiffers,
            MoneyMoneyDbIssueKind::SplitSumDiffers
        ]
    );
}

/// The import keeps bookings apart whose end-to-end references differ (#1995): a whole
/// booking that now has another reference than the booking here is not here. Its parts
/// come as bookings of their own, as for any booking never imported.
#[test]
fn a_whole_booking_apart_by_its_end_to_end_reference_is_not_here() {
    let v = vault();
    let path = fake_db_with(false, PENDING_SPLIT);
    change_db(
        &path,
        "UPDATE transactions SET eref = 'EREF-1' WHERE rowid = 90;",
    );
    import_with(&v, &path, |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    let before = amounts(&v, giro);
    assert!(
        before.contains(&(-2400, "Einkauf EREF: EREF-1".into())),
        "{before:?}"
    );
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid = 91;
         UPDATE transactions SET eref = 'EREF-2' WHERE rowid = 90;",
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(
        r.bookings_new, 1,
        "the part next to the booking with the other reference"
    );
    assert!(amounts(&v, giro).contains(&(-1400, "Obst".into())));
}

/// Old part bookings (an import before #877) belong to the rows that fold them, as in
/// the import: they are not taken for the booking of parts whose own booking never
/// came.
#[test]
fn old_part_bookings_do_not_hold_the_parts_of_a_booking_never_imported() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, OLD_PARTS);
    change_db(&path, OLD_PARTS_SPLIT);
    let r = import_with(&v, &path, |_| {});
    // the old parts are folded into their split booking, as always
    assert_eq!(
        r.bookings_new, 2,
        "the split booking whole and the booked part"
    );
    assert_eq!(split_lines(&v, one_booking(&v, giro, -10_000).id).len(), 2);
    assert!(!bookings(&v, giro).iter().any(|b| ids.contains(&b.id)));
    // the part of the booking that never came whole is a booking of its own
    assert_eq!(one_booking(&v, giro, -3500).purpose, "Kaffee");
    assert_eq!(
        issues(&r),
        vec![(
            "Girokonto",
            "2026-03-07",
            Some(-6000),
            "Kaufhaus Muster",
            MoneyMoneyDbIssueKind::SplitSumDiffers
        )]
    );
}

/// Parts that stay out are not "imported separately": the Abrufprotokoll says why. The
/// issue keeps its cause.
#[test]
fn held_parts_are_reported_as_such() {
    let v = vault();
    let path = fake_db_with(false, PENDING_SPLIT);
    import_with(&v, &path, |_| {});
    change_db(
        &path,
        "UPDATE transactions SET booked = 1 WHERE rowid = 91;",
    );
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0);
    assert_eq!(issue_kinds(&r), [MoneyMoneyDbIssueKind::SplitSumDiffers]);
    let log = v
        .list_sync_log(crate::sync_log::SyncLogFilter {
            connection_id: None,
            only_errors: false,
            search: None,
            limit: 0,
        })
        .unwrap();
    assert_eq!(log[0].outcome, crate::sync_log::SyncLogOutcome::Partial);
    let (_, note) = log[0].message.split_once(". ").unwrap();
    assert_eq!(
        note,
        "Eine Buchung weicht von den importierten Daten ab: «Girokonto», 2026-03-07, -24,00 EUR, «Markt Q»: Splitbuchung schon übernommen, Teile nicht zusätzlich importiert"
    );
    // a bug report keeps the reason, not the account, the name or the amount
    let public = crate::report_sanitizer::sanitize_report_text(note.into(), vec![]);
    assert_eq!(
        public,
        "Eine Buchung weicht von den importierten Daten ab: [REDACTED], 2026-03-07, [Betrag] EUR, [REDACTED]: Splitbuchung schon übernommen, Teile nicht zusätzlich importiert"
    );
}

#[test]
fn split_bookings_that_cannot_be_splits() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (20, 1, '', '', -50.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 1, 20, 1),
  (21, 1, '', '', -30.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 0, 20, 2),
  (22, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 0, 20, 4),
  (23, 1, '', '', -25.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Ein Teil', 'Markt B', 0, 1, 23, 1),
  (24, 1, '', '', -25.0, 'EUR', 1772884800, 0, 'Teilnotiz', 1, 'KARTENZAHLUNG', 'Ein Teil', 'Markt B', 0, 0, 23, 2),
  (25, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Ein Teil', 'Markt B', 0, 0, 23, 4);
"#;
    let path = fake_db_with(false, extra);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.split_parts, 2, "the parts that do not add up");
    let r = import_with(&v, &path, |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    // the user learns which split booking came over as parts, and why
    assert_eq!(
        issues(&r),
        vec![(
            "Girokonto",
            "2026-03-07",
            Some(-5000),
            "Markt A",
            MoneyMoneyDbIssueKind::SplitSumDiffers
        )]
    );
    // parts not adding up to the booking stay bookings of their own
    assert!(!bookings(&v, giro).iter().any(|b| b.amount_cents == -5000));
    assert!(split_lines(&v, one_booking(&v, giro, -3000).id).is_empty());
    one_booking(&v, giro, -1000);
    // a single part ≠ 0: the booking takes its category and note, no split
    let b = one_booking(&v, giro, -2500);
    assert!(split_lines(&v, b.id).is_empty());
    assert_eq!(b.category_path, "Haushalt › Supermarkt");
    assert_eq!(b.note, "Teilnotiz");
    // a second import adds nothing (not the part of 0 either)
    let n = bookings(&v, giro).len();
    assert_eq!(import_with(&v, &path, |_| {}).bookings_new, 0);
    assert_eq!(bookings(&v, giro).len(), n);
}

/// #877: parts of an earlier import whose texts were cleaned differently back then are
/// found by date and amount and folded too.
#[test]
fn reimport_folds_parts_whose_texts_changed() {
    let v = vault();
    let path = fake_db();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(
        &v,
        giro,
        &[
            ("mm-a-0", -6000, "KAUFHAUS MUSTER GMBH", "alt"),
            ("mm-b-0", -4000, "KAUFHAUS MUSTER GMBH", "alt"),
        ],
    );
    assert_eq!(import_with(&v, &path, |_| {}).bookings_new, 1);
    assert_eq!(split_lines(&v, one_booking(&v, giro, -10_000).id).len(), 2);
    assert!(!bookings(&v, giro).iter().any(|b| ids.contains(&b.id)));

    // next to the bank's booking with the same texts as the split booking: folded into it
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let renamed = [
        ("mm-a-0", -6000, "KAUFHAUS MUSTER GMBH", "alt"),
        ("mm-b-0", -4000, "KAUFHAUS MUSTER GMBH", "alt"),
    ];
    let ids = pre_877_parts(&v, giro, &renamed);
    let bank = bank_duplicate(&v, giro);
    assert_eq!(import_with(&v, &path, |_| {}).bookings_new, 0);
    assert_eq!(split_lines(&v, bank).len(), 2);
    assert!(!bookings(&v, giro).iter().any(|b| ids.contains(&b.id)));

    // the same bank booking, marked by a switch of the fetch way (with its fingerprint)
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let ids = pre_877_parts(&v, giro, &renamed);
    let fp = crate::importers::moneymoney_import::fingerprint(
        "2026-03-07",
        -10_000,
        "",
        "Kaufhaus Muster",
        "Einkauf",
    );
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose, import_fp)
             VALUES (?1, 'mm-switch-bank-2', '2026-03-07', -10000, 'Kaufhaus Muster', 'Einkauf', ?2)",
            params![giro, fp],
        )
        .unwrap();
    import_with(&v, &path, |_| {});
    assert!(!bookings(&v, giro).iter().any(|b| ids.contains(&b.id)));
    let whole = one_booking(&v, giro, -10_000);
    assert_eq!(whole.external_id, "mm-switch-bank-2");
    assert_eq!(split_lines(&v, whole.id).len(), 2);
}

#[test]
fn split_parts_inherit_currency_and_pending_rules() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (30, 1, '', '', -80.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Wocheneinkauf', 'Markt C', 0, 1, 30, 2),
  (31, 1, '', '', -50.0, 'EUR', 1772884800, 0, 'Notiz A', 1, 'KARTENZAHLUNG', 'Wocheneinkauf', 'Markt C', 0, 0, 30, 1),
  (32, 1, '', '', -30.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Batterien', 'Markt C', 0, 0, 30, 4),
  (33, 1, '', '', -20.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Devisen', 'Markt D', 0, 1, 33, 1),
  (34, 1, '', '', -12.0, 'USD', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Devisen', 'Markt D', 0, 0, 33, 1),
  (35, 1, '', '', -8.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Devisen', 'Markt D', 0, 0, 33, 1),
  (36, 1, '', '', -15.0, 'EUR', 1772884800, 0, '', 0, 'VORMERKUNG', 'Offen', 'Markt E', 0, 1, 36, 1),
  (37, 1, '', '', -9.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Offen', 'Markt E', 0, 0, 36, 1),
  (38, 1, '', '', -6.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Offen', 'Markt E', 0, 0, 36, 1);
"#;
    let path = fake_db_with(false, extra);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.split_parts, 4, "another currency, pending parent");
    let r = import_with(&v, &path, |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    assert_eq!(
        issues(&r),
        vec![
            (
                "Girokonto",
                "2026-03-07",
                Some(-2000),
                "Markt D",
                MoneyMoneyDbIssueKind::SplitCurrencyDiffers
            ),
            (
                "Girokonto",
                "2026-03-07",
                Some(-1500),
                "Markt E",
                MoneyMoneyDbIssueKind::SplitWithoutBooking
            ),
        ]
    );
    // the uncategorised part takes the booking's category, notes and texts kept
    let c = one_booking(&v, giro, -8000);
    assert_eq!(
        split_lines(&v, c.id),
        vec![
            (-5000, "Supermarkt".into(), "Notiz A".into()),
            (-3000, "Strom".into(), "Batterien".into()),
        ]
    );
    // a part in another currency: parts as bookings
    assert!(!bookings(&v, giro).iter().any(|b| b.amount_cents == -2000));
    one_booking(&v, giro, -1200);
    one_booking(&v, giro, -800);
    // pending split booking: its booked parts as bookings
    one_booking(&v, giro, -900);
    one_booking(&v, giro, -600);

    // without notes the part's own note is left out, its differing purpose stays
    let v = vault();
    import_with(&v, &path, |o| o.import_notes = false);
    let giro = account_by_name(&v, "Girokonto").id;
    let c = one_booking(&v, giro, -8000);
    assert_eq!(
        split_lines(&v, c.id),
        vec![
            (-5000, "Supermarkt".into(), String::new()),
            (-3000, "Strom".into(), "Batterien".into()),
        ]
    );
}

#[test]
fn split_booking_without_categories_has_no_splits() {
    let v = vault();
    let giro = import_giro(&v, &fake_db(), false);
    let whole = one_booking(&v, giro, -10_000);
    assert!(split_lines(&v, whole.id).is_empty());
    assert!(!bookings(&v, giro).iter().any(|b| b.amount_cents == -6000));
    // the parts' texts are kept in the booking's note
    assert_eq!(whole.note, "Einkauf Lebensmittel · Einkauf Lampe");
}

#[test]
fn split_notes_are_counted_like_the_preview() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (40, 1, '', '', -30.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Markt', 'Markt D', 0, 1, 40, 1),
  (41, 1, '', '', -20.0, 'EUR', 1772884800, 0, 'für Oma', 1, 'KARTENZAHLUNG', 'Markt', 'Markt D', 0, 0, 40, 2),
  (42, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Markt', 'Markt D', 0, 0, 40, 4);
"#;
    let path = fake_db_with(false, extra);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.notes_imported, p.notes_count);
    let giro = account_by_name(&v, "Girokonto").id;
    let lines = split_lines(&v, one_booking(&v, giro, -3000).id);
    assert_eq!(lines[0].2, "für Oma");
}

#[test]
fn a_bank_booking_like_a_part_does_not_take_the_split_apart() {
    let v = vault();
    let acc = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Girokonten", "building.columns", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, iban, currency, kind, balance_cents)
             VALUES (?1, 'abc-123', 'Mein Giro', 'DE89370400440532013000', 'EUR', 'checking', 0)",
            [gid],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        // fetched from the bank: another purchase, same day, name and amount as a part
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose)
             VALUES (?1, 'bank-3', '2026-03-07', -6000, 'Kaufhaus Muster', 'Einkauf Lebensmittel')",
            [id],
        )
        .unwrap();
        id
    };
    import_with(&v, &fake_db(), |o| o.accounts.retain(|c| c.mm_id == 1));
    let whole = one_booking(&v, acc, -10_000);
    assert_eq!(split_lines(&v, whole.id).len(), 2);
    assert_eq!(one_booking(&v, acc, -6000).external_id, "bank-3");
}

#[test]
fn iban_match_merges_into_existing_synced_account() {
    let v = vault();
    let conn_id = v
        .add_bank_connection(
            ConnectorKind::Comdirect,
            "comdirect".into(),
            "1234567".into(),
        )
        .unwrap();
    let existing = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Girokonten", "building.columns", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency, kind, balance_cents)
             VALUES (?1, ?2, 'abc-123', 'Mein Giro', 'DE89 3704 0044 0532 0130 00', 'EUR', 'checking', 123456)",
            params![conn_id, gid],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        // already fetched by the bank: the REWE booking without category
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, counterparty_iban, purpose)
             VALUES (?1, 'bank-1', '2026-03-05', -4567, 'REWE Markt', 'DE02100100100006820101', 'Einkauf Filiale 12')",
            [id],
        )
        .unwrap();
        id
    };
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let giro = p.accounts.iter().find(|a| a.mm_id == 1).unwrap();
    assert_eq!(giro.existing_account_id, Some(existing));
    assert_eq!(giro.existing_account_name.as_deref(), Some("Mein Giro"));
    assert_eq!(p.banks[0].existing_connection_id, Some(conn_id));
    let mut o = options_from(&p, true);
    o.accounts.retain(|c| c.mm_id == 1);
    let r = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert_eq!((r.accounts_created, r.accounts_merged), (0, 1));
    assert_eq!(
        (r.bookings_new, r.bookings_duplicates, r.bookings_enriched),
        (3, 1, 1)
    );
    // the Girokonto went into the synced account, which has its login: the
    // import links nothing to a comdirect login, so it sets none up (#1437)
    assert_eq!((r.connections_created, r.connections_existing), (0, 0));
    let acc = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == existing)
        .unwrap();
    // the bank's balance stays authoritative for synced accounts
    assert_eq!(acc.balance_cents, 123_456);
    assert_eq!(acc.name, "Mein Giro");
    let bs = bookings(&v, existing);
    assert_eq!(bs.len(), 4);
    let rewe = bs.iter().find(|b| b.counterparty == "REWE Markt").unwrap();
    assert_eq!(rewe.category_path, "Haushalt › Supermarkt");
    assert_eq!(v.list_accounts().unwrap().len(), 1);
}

#[test]
fn first_bank_sync_adopts_imported_account_by_iban() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let giro = account_by_name(&v, "Girokonto");
    let conn_id = v.list_bank_connections().unwrap()[0].id;
    let db = v.db().unwrap();
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "remote-1",
            "",
            "",
            "",
            AccountKind::Checking,
            &[]
        )
        .unwrap(),
        None
    );
    let adopted = adopt_account(
        &db,
        conn_id,
        "remote-1",
        "DE89 3704 0044 0532 0130 00",
        "",
        "",
        AccountKind::Checking,
        &[],
    )
    .unwrap();
    assert_eq!(adopted, Some(giro.id));
    let (c, e): (Option<i64>, String) = db
        .query_row(
            "SELECT connection_id, external_ref FROM accounts WHERE id = ?1",
            [giro.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((c, e.as_str()), (Some(conn_id), "remote-1"));
    // only once
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "remote-2",
            "DE89370400440532013000",
            "",
            "",
            AccountKind::Checking,
            &[]
        )
        .unwrap(),
        None
    );
}

#[test]
fn adopting_wallets_sharing_an_iban_follows_the_currency() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let conn_id = v.list_bank_connections().unwrap()[0].id;
    let db = v.db().unwrap();
    // two imported wallets under one IBAN, the USD one imported first
    let mut ids = Vec::new();
    for (n, cur) in [("1", "USD"), ("2", "EUR")] {
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, iban, currency)
             VALUES ((SELECT id FROM account_groups LIMIT 1), ?1, 'Wallet', 'GB51TCCL00000000000001', ?2)",
            params![format!("moneymoney-db:w{n}"), cur],
        )
        .unwrap();
        ids.push(db.last_insert_rowid());
    }
    let (usd, eur) = (ids[0], ids[1]);
    let iban = "GB51 TCCL 0000 0000 0000 01";
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "w:EUR",
            iban,
            "",
            "EUR",
            AccountKind::Checking,
            &[]
        )
        .unwrap(),
        Some(eur)
    );
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "w:USD",
            iban,
            "",
            "USD",
            AccountKind::Checking,
            &[]
        )
        .unwrap(),
        Some(usd)
    );
    // a third currency finds no wallet to take over
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "w:GBP",
            iban,
            "",
            "GBP",
            AccountKind::Checking,
            &[]
        )
        .unwrap(),
        None
    );
}

/// MoneyMoney import, then a new FinTS login of the same bank (#2283): the
/// imported account still on the import's own FinTS connection, which never
/// synced, is taken over by its IBAN instead of a second account.
#[test]
fn a_new_fints_login_takes_over_accounts_of_the_unsynced_import_connection() {
    let v = vault();
    let import = v
        .add_fints_connection(
            "10020030".into(),
            "https://fints.example".into(),
            "Testbank".into(),
            "imported".into(),
            String::new(),
        )
        .unwrap();
    let new = v
        .add_fints_connection(
            "10020030".into(),
            "https://fints.example".into(),
            "Testbank".into(),
            "new".into(),
            String::new(),
        )
        .unwrap();
    let db = v.db().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency)
         VALUES (?1, (SELECT id FROM account_groups LIMIT 1), 'moneymoney-db:dk1', 'Depotkonto',
                 'DE00 0000 0000 2000 0000 01', 'EUR')",
        params![import],
    )
    .unwrap();
    let imported = db.last_insert_rowid();
    assert_eq!(
        adopt_account(
            &db,
            new,
            "DE00000000002000000001",
            "DE00000000002000000001",
            "0200000001",
            "EUR",
            AccountKind::Checking,
            &[]
        )
        .unwrap(),
        Some(imported)
    );
}

/// Two imported accounts with the IBAN of the fetched one, equally near to
/// this fetch: neither is taken over (#2283).
#[test]
fn two_imported_accounts_with_one_iban_are_not_guessed() {
    let v = vault();
    let conn = v
        .add_fints_connection(
            "10020030".into(),
            "https://fints.example".into(),
            "Testbank".into(),
            "login".into(),
            String::new(),
        )
        .unwrap();
    let db = v.db().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
        [],
    )
    .unwrap();
    for n in 1..=2 {
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, iban, currency)
             VALUES ((SELECT id FROM account_groups LIMIT 1), ?1, 'Konto', 'DE00000000003000000001', 'EUR')",
            [format!("moneymoney-db:{n}")],
        )
        .unwrap();
    }
    assert_eq!(
        adopt_account(
            &db,
            conn,
            "DE00000000003000000001",
            "DE00000000003000000001",
            "",
            "EUR",
            AccountKind::Checking,
            &[]
        )
        .unwrap(),
        None
    );
}

/// A bank whose depot and depot cash account share one IBAN (the import
/// stores it on both): a depot, a cash account, both on the import's FinTS login.
fn depot_with_cash_account(v: &Vault) -> (i64, i64, i64) {
    let conn = v
        .add_fints_connection(
            "10020030".into(),
            "https://fints.example".into(),
            "Testbank".into(),
            "login".into(),
            String::new(),
        )
        .unwrap();
    let db = v.db().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
        [],
    )
    .unwrap();
    let mut ids = Vec::new();
    for (n, name, kind, number) in [
        (1, "Depot", "brokerage", "200000001"),
        (2, "Depotkonto", "checking", "0200000001"),
    ] {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, account_number, iban, currency)
             VALUES (?1, (SELECT id FROM account_groups LIMIT 1), ?2, ?3, ?4, ?5, 'DE00000000004000000001', 'EUR')",
            params![conn, format!("moneymoney-db:{n}"), name, kind, number],
        )
        .unwrap();
        ids.push(db.last_insert_rowid());
    }
    (conn, ids[0], ids[1])
}

/// MoneyMoney import of a depot and its cash account, which carry the same
/// IBAN, then the first FinTS fetch: the fetched cash account is taken over
/// by the imported cash account, not left as a twin because the imported
/// depot has the same IBAN.
#[test]
fn a_fetched_cash_account_takes_the_imported_one_when_the_depot_shares_its_iban() {
    let v = vault();
    let (conn, _depot, cash) = depot_with_cash_account(&v);
    let db = v.db().unwrap();
    assert_eq!(
        adopt_account(
            &db,
            conn,
            "DE00000000004000000001",
            "DE00000000004000000001",
            "0200000001",
            "EUR",
            AccountKind::Checking,
            &[]
        )
        .unwrap(),
        Some(cash)
    );
}

/// The same import: the fetched depot comes without an IBAN and is taken
/// over by the imported depot by its number, although that one carries the
/// IBAN of the cash account.
#[test]
fn a_fetched_depot_without_iban_takes_the_imported_depot_that_carries_one() {
    let v = vault();
    let (conn, depot, _cash) = depot_with_cash_account(&v);
    let db = v.db().unwrap();
    assert_eq!(
        adopt_account(
            &db,
            conn,
            "200000001-Depot",
            "",
            "200000001",
            "EUR",
            AccountKind::Brokerage,
            &["200000001"]
        )
        .unwrap(),
        Some(depot)
    );
}

/// The imported depot carries an IBAN and another number than the fetched
/// depot: it is not taken over by guess, only by its number.
#[test]
fn a_fetched_depot_never_guesses_an_imported_depot_with_iban() {
    let v = vault();
    let (conn, _depot, _cash) = depot_with_cash_account(&v);
    let db = v.db().unwrap();
    assert_eq!(
        adopt_account(
            &db,
            conn,
            "300000001-Depot",
            "",
            "300000001",
            "EUR",
            AccountKind::Brokerage,
            &["300000001"]
        )
        .unwrap(),
        None
    );
}

/// #2283 layout: the cash account imported as a depot, with the IBAN and the
/// same digits as the depot. The fetched depot takes the imported depot
/// without an IBAN, not neither of them.
#[test]
fn a_fetched_depot_prefers_the_imported_depot_without_iban_by_number() {
    let v = vault();
    let conn = v
        .add_fints_connection(
            "10020030".into(),
            "https://fints.example".into(),
            "Testbank".into(),
            "login".into(),
            String::new(),
        )
        .unwrap();
    let db = v.db().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
        [],
    )
    .unwrap();
    let mut ids = Vec::new();
    for (n, number, iban) in [
        (1, "200000001", ""),
        (2, "0200000001", "DE00000000004000000001"),
    ] {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, account_number, iban, currency)
             VALUES (?1, (SELECT id FROM account_groups LIMIT 1), ?2, 'Depot', 'brokerage', ?3, ?4, 'EUR')",
            params![conn, format!("moneymoney-db:{n}"), number, iban],
        )
        .unwrap();
        ids.push(db.last_insert_rowid());
    }
    assert_eq!(
        adopt_account(
            &db,
            conn,
            "200000001-Depot",
            "",
            "200000001",
            "EUR",
            AccountKind::Brokerage,
            &["200000001"]
        )
        .unwrap(),
        Some(ids[0])
    );
}

/// An imported account parked on a PSD2 connection that never synced is
/// taken over by a direct connector with the same IBAN; once the PSD2
/// connection synced, its accounts stay where they are.
#[test]
fn a_direct_connector_takes_over_accounts_of_an_unsynced_psd2_connection() {
    let v = vault();
    let psd2 = v
        .add_bank_connection(
            ConnectorKind::EnableBanking,
            "enablebanking:DE:Test Bank".into(),
            String::new(),
        )
        .unwrap();
    let direct = v
        .add_bank_connection(ConnectorKind::FordMoney, String::new(), "1000000099".into())
        .unwrap();
    let db = v.db().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO account_groups(name) VALUES ('Test')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency)
         VALUES (?1, (SELECT id FROM account_groups LIMIT 1), 'moneymoney-db:hb1', 'Test Card',
                 'DE00 0000 0000 1000 0000 01', 'EUR')",
        params![psd2],
    )
    .unwrap();
    let imported = db.last_insert_rowid();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency)
         VALUES (?1, (SELECT id FROM account_groups LIMIT 1), 'moneymoney-db:hb2', 'Test Savings',
                 'DE00000000001000000002', 'EUR')",
        params![psd2],
    )
    .unwrap();
    let second = db.last_insert_rowid();

    assert_eq!(
        adopt_account(
            &db,
            direct,
            "fordmoney:1",
            "DE00000000001000000001",
            "",
            "EUR",
            AccountKind::CreditCard,
            &[]
        )
        .unwrap(),
        Some(imported)
    );
    let (cid, ext): (i64, String) = db
        .query_row(
            "SELECT connection_id, external_ref FROM accounts WHERE id = ?1",
            [imported],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((cid, ext.as_str()), (direct, "fordmoney:1"));

    // After the PSD2 connection synced, its accounts are its own.
    db.execute(
        "UPDATE bank_connections SET last_sync_unix = 1 WHERE id = ?1",
        [psd2],
    )
    .unwrap();
    assert_eq!(
        adopt_account(
            &db,
            direct,
            "fordmoney:2",
            "DE00000000001000000002",
            "",
            "EUR",
            AccountKind::Savings,
            &[]
        )
        .unwrap(),
        None
    );
    let still: i64 = db
        .query_row(
            "SELECT connection_id FROM accounts WHERE id = ?1",
            [second],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(still, psd2);
}

/// comdirect: its own API stays the default, FinTS (bank code of the login)
/// is offered next to it and, when chosen, becomes the login's connection.
#[test]
fn comdirect_can_be_connected_via_fints() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let bank = p.banks.iter().find(|b| b.mm_id == 1).unwrap();
    assert_eq!(bank.connector, Some(ConnectorKind::Comdirect));
    let vias: Vec<_> = bank
        .connection_options
        .iter()
        .map(|o| (o.via, o.connector, o.key.as_str()))
        .collect();
    assert_eq!(
        vias,
        vec![
            (
                MoneyMoneyDbConnectionVia::OwnApi,
                ConnectorKind::Comdirect,
                "comdirect"
            ),
            (
                MoneyMoneyDbConnectionVia::FinTs,
                ConnectorKind::FinTsGeneric,
                "fints:20041111"
            ),
        ]
    );
    // no other bank gains an option
    let vb = p.banks.iter().find(|b| b.mm_id == 2).unwrap();
    assert_eq!(vb.connection_options.len(), 1);

    let mut o = options_from(&p, true);
    o.bank_choices = vec![MoneyMoneyDbBankChoice {
        mm_bank_id: 1,
        connection: Some(bank.connection_options[1].clone()),
    }];
    v.import_moneymoney_database(path, PW.into(), o).unwrap();
    let conns = v.list_bank_connections().unwrap();
    assert!(
        conns
            .iter()
            .all(|c| c.connector != ConnectorKind::Comdirect)
    );
    let fints = conns
        .iter()
        .find(|c| c.connector == ConnectorKind::FinTsGeneric)
        .expect("FinTS connection for comdirect");
    assert_eq!(fints.login_name, "1234567");
    assert_eq!(
        v.get_setting("fints.url.20041111".into())
            .unwrap()
            .as_deref(),
        Some(crate::connectors::fints_directory::COMDIRECT_FINTS_URL)
    );
    // the imported accounts hang on the FinTS login; the first sync adopts them
    let giro = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Girokonto")
        .unwrap();
    assert_eq!(giro.connection_id, Some(fints.id));
}

/// #1377: the import stores the FinTS endpoint as `fints.url.<blz>`. Without
/// this the connection settings show an empty URL field and the user has to
/// copy it from the DK list by hand. For a bank in GiroCrab's directory it is
/// the directory's address, as for a login added by hand, whatever
/// `banks.server` holds.
#[test]
fn fints_url_of_a_directory_bank_comes_from_the_directory() {
    // Sparkasse Rosenheim-Bad/Aibling (BLZ 71150000) is in the FinTS directory,
    // so it maps to `ConnectorKind::FinTsGeneric`.
    let extra = "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, server, systemid, local_storage) \
         VALUES (4, 'DE', '71150000', 'max.m', 'max.m', 'GEHEIM-4', 'Sparkasse Rosenheim', 'https://fints.example.org/fints30', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) \
         VALUES (5, 4, '4713', '71150000', 0, '', 'EUR', 'Sparkassen-Konto', 'Max Mustermann', 0, 0, 5, 0, 1, 'GEHEIM');";
    let path = fake_db_with(false, extra);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let bank = p.banks.iter().find(|b| b.mm_id == 4).unwrap();
    assert_eq!(bank.connector, Some(ConnectorKind::FinTsGeneric));
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    assert_eq!(
        v.get_setting("fints.url.71150000".into())
            .unwrap()
            .as_deref(),
        crate::connectors::fints_directory::url_for_blz("71150000"),
    );
}

/// A Postbank bank code the directory does not list: the address comes from
/// `banks.server`, but only for a login the import creates. The setting is per
/// bank code, so a login of that bank code that is already set up keeps its
/// address (here: none yet).
#[test]
fn fints_url_from_the_file_only_for_a_new_login() {
    const BLZ: &str = "80010090";
    assert!(crate::connectors::fints_directory::url_for_blz(BLZ).is_none());
    const MM_URL: &str = "https://fints.example.org/fints30";
    let extra = format!(
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, server, systemid, local_storage) \
         VALUES (4, 'DE', '{BLZ}', 'max.m', 'max.m', 'GEHEIM-4', 'Postbank', '{MM_URL}', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) \
         VALUES (5, 4, '4713', '{BLZ}', 0, '', 'EUR', 'Postbank-Konto', 'Max Mustermann', 0, 0, 5, 0, 1, 'GEHEIM');"
    );
    let url = |v: &Vault| v.get_setting(format!("fints.url.{BLZ}")).unwrap();

    let path = fake_db_with(false, &extra);
    let v = vault();
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name, bank_code)
             VALUES (?1, 'Postbank', 'erika', ?2)",
            [ConnectorKind::fints_key(BLZ), BLZ.to_string()],
        )
        .unwrap();
    }
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    assert_eq!(url(&v), None);

    let path = fake_db_with(false, &extra);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    assert_eq!(url(&v).as_deref(), Some(MM_URL));
}

/// A bogus or http URL in `banks.server` must not be written through. The
/// connector then falls back to the built-in FinTS directory at sync time.
#[test]
fn fints_server_url_is_rejected_when_not_https() {
    let extra = "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, server, systemid, local_storage) \
         VALUES (4, 'DE', '71150000', 'max.m', 'max.m', 'GEHEIM-4', 'Sparkasse Rosenheim', 'http://evil.example/fints', 'SYS', 'LS');";
    let path = fake_db_with(false, extra);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    assert_eq!(
        v.get_setting("fints.url.71150000".into()).unwrap(),
        None,
        "an http URL must not become a FinTS endpoint setting"
    );
}

#[test]
fn connections_for_supported_banks_only_and_never_a_pin() {
    let v = vault();
    let path = fake_db_with(false, VOLKSBANK_ACCOUNT);
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, true))
        .unwrap();
    assert_eq!((r.connections_created, r.banks_skipped_unsupported), (2, 1));
    let conns = v.list_bank_connections().unwrap();
    assert_eq!(conns.len(), 2);
    let comdirect = conns
        .iter()
        .find(|c| c.connector == ConnectorKind::Comdirect)
        .unwrap();
    assert_eq!(comdirect.login_name, "1234567");
    let vb = conns
        .iter()
        .find(|c| c.connector == ConnectorKind::VolksbankKasselGoettingen)
        .unwrap();
    assert_eq!(vb.login_name, "VRNK4711");
    for c in &conns {
        assert!(!v.connection_status(c.id).unwrap().has_pin);
    }
    // a second run changes nothing and still stores no PIN
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    assert_eq!(r.connections_created, 0);
    let db = v.db().unwrap();
    let n: i64 = db
        .query_row(
            "SELECT count(*) FROM settings WHERE key LIKE 'pin.conn.%' OR value IN ('11111', '22222', '33333')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn preview_names_the_accounts_the_import_owns() {
    // #1437: only an account imported into one of these (or a new one) links its login,
    // so the assistant plans the logins with them; a bank-synced account is not one
    let v = vault();
    let synced = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Giro & Tagesgeld", "building.columns", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, iban, currency, kind, balance_cents)
             VALUES (?1, 'abc-123', 'Mein Giro', 'DE89370400440532013000', 'EUR', 'checking', 0)",
            [gid],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert!(p.owned_account_ids.is_empty());
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    let p = v
        .preview_moneymoney_database(path, PW.into(), None)
        .unwrap();
    let giro = p.accounts.iter().find(|a| a.name == "Girokonto").unwrap();
    assert_eq!(giro.existing_account_id, Some(synced));
    assert!(!p.owned_account_ids.contains(&synced));
    // matched by IBAN only: "new account" would really be a new one
    assert_eq!(giro.reused_account_id, None);
    // imported before: "new account" reuses it, and it is the import's own
    let visa = account_by_name(&v, "Visa-Karte").id;
    let card = p.accounts.iter().find(|a| a.name == "Visa-Karte").unwrap();
    assert_eq!(card.reused_account_id, Some(visa));
    assert!(p.owned_account_ids.contains(&visa));
}

#[test]
fn no_login_for_a_bank_whose_accounts_are_all_closed() {
    // #1437: the Volksbank account is closed in MoneyMoney; comdirect has open ones
    let v = vault();
    let path = fake_db_with(
        false,
        &format!("{VOLKSBANK_ACCOUNT}\nUPDATE accounts SET refresh = 19 WHERE rowid IN (2, 5);"),
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let closed = |id: i64| p.accounts.iter().find(|a| a.mm_id == id).unwrap().closed;
    assert!(closed(2) && closed(5) && !closed(1));
    let r = import_with(&v, &path, |o| o.create_connections = true);
    assert_eq!(r.connections_created, 1);
    let account = account_by_name(&v, "Volksbank-Konto");
    assert!(account.archived_unix.is_some());
    assert_eq!(account.connection_id, None);
    // chosen in the UI anyway (e.g. for statements): set up
    let option = p
        .banks
        .iter()
        .find(|b| b.mm_id == 2)
        .unwrap()
        .connection_options[0]
        .clone();
    let r = import_with(&v, &path, |o| {
        o.create_connections = true;
        o.bank_choices = vec![MoneyMoneyDbBankChoice {
            mm_bank_id: 2,
            connection: Some(option),
        }];
    });
    assert_eq!(r.connections_created, 1);
}

#[test]
fn no_login_for_a_bank_without_imported_accounts() {
    // #1437: the Volksbank account is left out
    let v = vault();
    let r = import_with(&v, &fake_db_with(false, VOLKSBANK_ACCOUNT), |o| {
        o.create_connections = true;
        o.accounts.retain(|c| c.mm_id != 5);
    });
    assert_eq!(r.connections_created, 1);
    assert!(
        v.list_bank_connections()
            .unwrap()
            .iter()
            .all(|c| c.connector != ConnectorKind::VolksbankKasselGoettingen)
    );
}

#[test]
fn no_login_when_only_closed_accounts_of_a_bank_are_imported() {
    // #1437: comdirect's open accounts are left out, only its closed card comes
    let v = vault();
    let r = import_with(&v, &fake_db_with(false, CARD_CLOSED), |o| {
        o.create_connections = true;
        o.accounts.retain(|c| c.mm_id == 2);
    });
    assert_eq!(r.connections_created, 0);
    assert_eq!(account_by_name(&v, "Visa-Karte").connection_id, None);
}

#[test]
fn an_account_two_logins_went_into_links_only_the_first() {
    // the Girokonto (comdirect) and an account of another login both go into one account of an
    // earlier import: the first one links it, the other login gets no connection that stays empty
    let v = vault();
    let shared = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Giro & Tagesgeld", "building.columns", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, currency, kind, balance_cents)
             VALUES (?1, 'moneymoney-db:999:ffff', 'Gemeinsam', 'EUR', 'checking', 0)",
            [gid],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let path = fake_db_with(
        false,
        "INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
           VALUES (5, 2, '7777', '52090000', 0, '', 'EUR', 'Volksbank Giro', 'Max Mustermann', 0, 0, 5, 0, 1, 'GEHEIM');",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert!(
        p.banks
            .iter()
            .any(|b| b.mm_id == 2 && !b.connection_options.is_empty())
    );
    let mut o = options_from(&p, true);
    for c in o.accounts.iter_mut() {
        c.import = c.mm_id == 1 || c.mm_id == 5;
        if c.import {
            c.target_account_id = Some(shared);
        }
    }
    let r = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert_eq!(r.connections_created, 1);
    let connections = v.list_bank_connections().unwrap();
    assert_eq!(connections.len(), 1);
    // the Girokonto's comdirect login, not the Volksbank one
    assert_eq!(connections[0].login_name, "1234567");
    assert_eq!(
        v.list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.id == shared)
            .unwrap()
            .connection_id,
        Some(connections[0].id)
    );
}

/// An account of an earlier import, not under any login (`connected`: under a new one).
fn earlier_import(v: &Vault, connected: bool) -> i64 {
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Giro & Tagesgeld", "building.columns", 1).unwrap();
    let login = connected.then(|| {
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name) VALUES ('fints', 'Alte Bank', 'alt')",
            [],
        )
        .unwrap();
        db.last_insert_rowid()
    });
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, balance_cents)
         VALUES (?1, ?2, 'moneymoney-db:999:ffff', 'Gemeinsam', 'EUR', 'checking', 0)",
        params![login, gid],
    )
    .unwrap();
    db.last_insert_rowid()
}

#[test]
fn an_open_source_keeps_its_login_next_to_a_closed_one_into_the_same_account() {
    // the closed Girokonto and the open Visa-Karte of the comdirect login both go into one
    // account: the login is not all closed, so it gets its connection
    let v = vault();
    let shared = earlier_import(&v, false);
    import_with(
        &v,
        &fake_db_with(false, "UPDATE accounts SET refresh = 16 WHERE rowid = 1;"),
        |o| {
            o.create_connections = true;
            for c in o.accounts.iter_mut() {
                c.import = c.mm_id == 1 || c.mm_id == 2;
                c.target_account_id = Some(shared);
            }
        },
    );
    let connections = v.list_bank_connections().unwrap();
    assert_eq!(connections.len(), 1);
    assert_eq!(
        account_by_id(&v, shared).connection_id,
        Some(connections[0].id)
    );
}

#[test]
fn bookings_merged_into_an_account_under_another_login_leave_it_there() {
    // the Volksbank account's bookings go into an account of an earlier import that is under
    // another login: it stays there (a Volksbank fetch must not take it over), and the
    // Volksbank login gets no connection that stays empty
    let v = vault();
    let shared = earlier_import(&v, true);
    let login = account_by_id(&v, shared).connection_id;
    let path = fake_db_with(false, VOLKSBANK_ACCOUNT);
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.connected_account_ids, vec![shared]);
    let mut o = options_from(&p, true);
    for c in o.accounts.iter_mut() {
        c.import = c.mm_id == 5;
        c.target_account_id = Some(shared);
    }
    let r = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert_eq!(r.connections_created, 0);
    assert_eq!(v.list_bank_connections().unwrap().len(), 1);
    assert_eq!(account_by_id(&v, shared).connection_id, login);
}

#[test]
fn an_open_source_of_the_same_login_counts_for_an_account_under_another_login() {
    // the Girokonto, now under another login, comes back with its own MoneyMoney account
    // (closed there) and the open Visa-Karte of the same comdirect login: only its own
    // source moves it, but the Visa-Karte counts too, so the login is not all closed and
    // the account follows the direct default
    let v = vault();
    import_with(&v, &fake_db(), |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    let other = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name) VALUES ('fints', 'Andere', 'anders')",
            [],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        db.execute(
            "UPDATE accounts SET connection_id = ?1 WHERE id = ?2",
            params![id, giro],
        )
        .unwrap();
        id
    };
    import_with(
        &v,
        &fake_db_with(false, "UPDATE accounts SET refresh = 19 WHERE rowid = 1;"),
        |o| {
            o.create_connections = true;
            o.accounts.retain(|c| c.mm_id == 1 || c.mm_id == 2);
            for c in o.accounts.iter_mut() {
                c.target_account_id = Some(giro);
            }
        },
    );
    let now = account_by_id(&v, giro).connection_id;
    assert_ne!(now, Some(other));
    let login = v
        .list_bank_connections()
        .unwrap()
        .into_iter()
        .find(|c| Some(c.id) == now)
        .unwrap();
    assert_eq!(login.login_name, "1234567");
}

#[test]
fn reimport_moves_accounts_to_the_connection_chosen_now() {
    // imported with the bank's own connection, imported again with Enable Banking before
    // the first fetch: the accounts follow, the new connection is not left empty
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, true))
        .unwrap();
    let direct = account_by_name(&v, "Girokonto").connection_id.unwrap();
    let c24 = psd2_catalog()
        .into_iter()
        .find(|b| b.aspsp == "C24")
        .unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, true);
    o.bank_choices = vec![MoneyMoneyDbBankChoice {
        mm_bank_id: 1,
        connection: Some(MoneyMoneyDbConnectionOption {
            via: MoneyMoneyDbConnectionVia::EnableBanking,
            connector: ConnectorKind::EnableBanking,
            key: format!("enablebanking:{}:{}", c24.country, c24.aspsp),
            psd2_bank: Some(c24),
        }),
    }];
    let r = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert_eq!(r.psd2_connections.len(), 1);
    let eb = r.psd2_connections[0].connection_id;
    assert_ne!(eb, direct);
    assert!(!r.psd2_connections[0].accounts.is_empty());
    assert_eq!(account_by_name(&v, "Girokonto").connection_id, Some(eb));
}

/// Replaces the secret columns of `banks`, `accounts` and `pins.pin` by views
/// whose secret columns raise an error when evaluated. The importer must still
/// work – proving it never reads them (nor the `pins` table).
const TRAP: &str = r#"
ALTER TABLE banks RENAME TO banks_data;
CREATE VIEW banks AS SELECT rowid, country, bankcode, username, customer, json('x') AS credential, name, server,
  protocol, tanmethod, tanmedium, json('x') AS systemid, tanmethods, json('x') AS bpd, json('x') AS upd, spa, spa_tsp,
  json('x') AS local_storage, json('x') AS pubkey, json('x') AS privkey, json('x') AS userdata FROM banks_data;
ALTER TABLE accounts RENAME TO accounts_data;
CREATE VIEW accounts AS SELECT rowid, bank_key, account, subaccount, bankcode, portfolio, iban, bic, currency, name,
  owner, kind, type, sort, icon, balances, pending_balances, overdraft_limit, available_funds, initial_balance, cub,
  cub_tsp, recipient_key, refresh_tsp, balance_tsp, transaction_tsp, payment_tsp, error_tsp, cancel_tsp, statements,
  refresh_actions, refresh, json('x') AS userdata, json('x') AS cred, json('x') AS transientdata, perspective,
  group_key, error, json('x') AS web_ops FROM accounts_data;
ALTER TABLE pins RENAME TO pins_data;
CREATE VIEW pins AS SELECT bank_key, json('x') AS pin FROM pins_data;
"#;

#[test]
fn secret_columns_and_pins_are_never_read() {
    let path = fake_db_with(false, TRAP);
    // positive control: evaluating a trapped column fails
    let c = open_source(&path, &SecretString::new(PW.into())).unwrap();
    assert!(
        c.query_row("SELECT pin FROM pins LIMIT 1", [], |r| r
            .get::<_, String>(0))
            .is_err()
    );
    assert!(
        c.query_row("SELECT credential FROM banks LIMIT 1", [], |r| r
            .get::<_, String>(0))
            .is_err()
    );
    drop(c);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    // the pin column and the pins table stay untouched, with or without connections
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, true))
        .unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
}

#[test]
fn kind_override_on_reimport() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    for c in &mut o.accounts {
        c.import = c.mm_id == 2;
        c.kind = AccountKind::Checking;
    }
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), o.clone())
        .unwrap();
    assert_eq!((r.accounts_created, r.bookings_new), (1, 1));
    assert_eq!(
        account_by_name(&v, "Visa-Karte").kind,
        AccountKind::Checking
    );
    let kind_ms = || -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT kind_ms FROM accounts WHERE name = 'Visa-Karte'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    // changing the kind on a later run re-files the importer's own account;
    // the import is no edit and stamps nothing (#2164)
    o.accounts
        .iter_mut()
        .for_each(|c| c.kind = AccountKind::CreditCard);
    confirm_targets(&v, &path, &mut o);
    v.import_moneymoney_database(path.clone(), PW.into(), o.clone())
        .unwrap();
    let visa = account_by_name(&v, "Visa-Karte");
    assert_eq!(visa.kind, AccountKind::CreditCard);
    assert_eq!(kind_ms(), 0);
    // a kind picked in the app stays on a later run (#2164)
    v.set_account_kind(visa.id, AccountKind::Cash).unwrap();
    o.accounts
        .iter_mut()
        .for_each(|c| c.kind = AccountKind::Checking);
    v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert_eq!(account_by_name(&v, "Visa-Karte").kind, AccountKind::Cash);
    assert_eq!(v.list_accounts().unwrap().len(), 1);
}

#[test]
fn imported_accounts_are_linked_to_their_bank_login() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let comdirect = v.list_bank_connections().unwrap()[0].id;
    for name in ["Girokonto", "Visa-Karte", "Depot"] {
        assert_eq!(
            account_by_name(&v, name).connection_id,
            Some(comdirect),
            "{name}"
        );
    }
    // unsupported bank: no login, account stays on its own
    assert_eq!(account_by_name(&v, "Dollar-Konto").connection_id, None);
}

#[test]
fn opening_balance_applies_to_accounts_linked_to_a_bank_login() {
    // #212: the import shows the accounts under their bank login right away;
    // until a sync takes one over, its balance is still computed here.
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let giro = account_by_name(&v, "Girokonto");
    assert!(giro.connection_id.is_some());
    assert!(giro.balance_derived);
    assert_eq!(giro.opening_balance_cents, Some(10_000 - 250_000));
    v.calibrate_account_opening_balance(giro.id, 0).unwrap();
    assert_eq!(account_by_name(&v, "Girokonto").balance_cents, 0);
    // taken over by a sync: the bank's balance counts, not the Startsaldo
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET external_ref = 'bank:1' WHERE id = ?1",
            [giro.id],
        )
        .unwrap();
    assert!(!account_by_name(&v, "Girokonto").balance_derived);
}

#[test]
fn accounts_stay_unlinked_without_bank_logins() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert!(
        v.list_accounts()
            .unwrap()
            .iter()
            .all(|a| a.connection_id.is_none())
    );
}

#[test]
fn first_bank_sync_adopts_imported_card_without_iban_by_kind() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let visa = account_by_name(&v, "Visa-Karte");
    let conn_id = v.list_bank_connections().unwrap()[0].id;
    let db = v.db().unwrap();
    // a fetched account with an IBAN never takes over an account by kind
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "card-x",
            "DE02120300000000202051",
            "",
            "",
            AccountKind::CreditCard,
            &[]
        )
        .unwrap(),
        None
    );
    // the only card, also as a replacement card with a new number
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "card-1",
            "",
            "5232123456789999",
            "",
            AccountKind::CreditCard,
            &[]
        )
        .unwrap(),
        Some(visa.id)
    );
    // only once, and never for another login
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "card-2",
            "",
            "",
            "",
            AccountKind::CreditCard,
            &[]
        )
        .unwrap(),
        None
    );
    assert_eq!(
        adopt_account(
            &db,
            conn_id + 1,
            "dep-1",
            "",
            "",
            "",
            AccountKind::Brokerage,
            &[]
        )
        .unwrap(),
        None
    );
}

#[test]
fn only_cards_are_adopted_by_number() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let conn_id = v.list_bank_connections().unwrap()[0].id;
    let db = v.db().unwrap();
    // a second imported depot next to "Depot" (9999) on the same login
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
         SELECT connection_id, group_id, 'moneymoney-db:99:x', 'Depot 2', '1111', 'EUR', 'brokerage'
         FROM accounts WHERE name = 'Depot'",
        [],
    )
    .unwrap();
    // the same last four digits are no reason to take over a depot
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "dep-x",
            "",
            "99991111",
            "EUR",
            AccountKind::Brokerage,
            &[]
        )
        .unwrap(),
        None
    );
}

#[test]
fn card_numbers_prefer_complete_matches_and_never_guess_on_a_tie() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let conn_id = v.list_bank_connections().unwrap()[0].id;
    let db = v.db().unwrap();
    // more imported cards next to "Visa-Karte" (4711) on the same login
    let card = |name: &str, number: &str| -> i64 {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
             SELECT connection_id, group_id, 'moneymoney-db:' || ?1, ?1, ?2, 'EUR', 'credit_card'
             FROM accounts WHERE name = 'Visa-Karte'",
            params![name, number],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let full = card("Voll", "4000000000001234");
    card("Maskiert", "**** **** **** 1234");
    card("A", "XXXX XXXX XXXX 1234");
    card("C", "XXXX XXXX XXXX 9999");
    // the Visa card (4711) is fetched too, so C is the only card left to guess
    let fetched = [
        "4000000000001234",
        "5232000000001234",
        "5232000000008888",
        "5232000000004711",
    ];
    let take = |ext: &str, number: &str| {
        adopt_account(
            &db,
            conn_id,
            ext,
            "",
            number,
            "EUR",
            AccountKind::CreditCard,
            &fetched,
        )
        .unwrap()
    };
    // the complete number wins over the masked ones ending alike
    assert_eq!(take("card-full", fetched[0]), Some(full));
    // two masked cards fit: nothing is taken, not even the only other card
    assert_eq!(take("card-a", fetched[1]), None);
}

#[test]
fn a_masked_card_two_fetched_cards_fit_goes_to_neither() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let conn_id = v.list_bank_connections().unwrap()[0].id;
    let visa = account_by_name(&v, "Visa-Karte").id;
    let db = v.db().unwrap();
    db.execute(
        "UPDATE accounts SET account_number = '**** 1234' WHERE name = 'Visa-Karte'",
        [],
    )
    .unwrap();
    let fetched = ["4000000000001234", "5232000000001234"];
    for number in fetched {
        assert_eq!(
            adopt_account(
                &db,
                conn_id,
                number,
                "",
                number,
                "EUR",
                AccountKind::CreditCard,
                &fetched,
            )
            .unwrap(),
            None,
            "{number}"
        );
    }
    // with only one of them fetched, the card is taken over
    assert_eq!(
        adopt_account(
            &db,
            conn_id,
            "card-1",
            "",
            fetched[0],
            "EUR",
            AccountKind::CreditCard,
            &fetched[..1],
        )
        .unwrap(),
        Some(visa)
    );
}

#[test]
fn amazon_visa_filed_as_openbank_gets_its_connector_and_is_adopted() {
    // MoneyMoney files the Amazon Visa as "Openbank" (bank code 50034200) and
    // stores an IBAN for the card; an Open Bank current account stays unsupported.
    let extra = "
INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
  (20, 'DE', '50034200', 'card-login', '', 'GEHEIM-20', 'Openbank', 'SYS', 'LS'),
  (21, 'DE', '50034200', 'giro-login', '', 'GEHEIM-21', 'Openbank', 'SYS', 'LS');
INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
  (20, 20, '', '50034200', 0, 'DE12 5003 4200 0000 0000 01', 'EUR', 'Amazon Visa', 'Max Mustermann', 0, 3, 20, 0, 1, 'GEHEIM'),
  (21, 21, '', '50034200', 0, 'DE12 5003 4200 0000 0000 02', 'EUR', 'Girokonto', 'Max Mustermann', 0, 0, 21, 0, 1, 'GEHEIM');
";
    let v = vault();
    let path = fake_db_with(false, extra);
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let bank = |id| p.banks.iter().find(|b| b.mm_id == id).unwrap().connector;
    assert_eq!(bank(20), Some(ConnectorKind::AmazonVisa));
    assert_eq!(bank(21), None);
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let conn = v
        .list_bank_connections()
        .unwrap()
        .into_iter()
        .find(|c| c.connector == ConnectorKind::AmazonVisa)
        .unwrap();
    assert_eq!(conn.login_name, "card-login");
    let card = account_by_name(&v, "Amazon Visa");
    assert_eq!(card.connection_id, Some(conn.id));
    // the web login reports the card without an IBAN: still taken over, once
    let db = v.db().unwrap();
    assert_eq!(
        adopt_account(
            &db,
            conn.id,
            "amazon-1",
            "",
            "",
            "",
            AccountKind::CreditCard,
            &[]
        )
        .unwrap(),
        Some(card.id)
    );
    db.execute(
        "UPDATE accounts SET external_ref = 'amazon-1' WHERE id = ?1",
        [card.id],
    )
    .unwrap();
    assert_eq!(
        adopt_account(
            &db,
            conn.id,
            "amazon-2",
            "",
            "",
            "",
            AccountKind::CreditCard,
            &[]
        )
        .unwrap(),
        None
    );
}

fn amazon_visa_capture_body() -> &'static str {
    // The portal has the imported subscription plus one more purchase, but no IBAN.
    r#"{"elements":[
        {"id":"T1","date":"2024-02-29","description":"Streaming AG","amounts":[{"currency":"EUR","totalAmount":-19.99}]},
        {"id":"T2","date":"2024-03-01","description":"Shop","amounts":[{"currency":"EUR","totalAmount":-5.50}]}
    ],"cards":[{"currentBalance":-25.49}]}"#
}

fn sync_amazon_visa(v: &Arc<Vault>, login: i64) {
    v.clone()
        .import_portal_capture(login, vec![amazon_visa_capture_body().into()], "[]".into())
        .unwrap();
}

/// #2817: deleting the only card also deletes the login. Importing the same
/// database restores that login, so the portal reports the same account key.
fn reimported_amazon_visa() -> (Arc<Vault>, i64, i64) {
    let v = vault();
    let path = fake_db_with(
        false,
        "UPDATE banks SET name = 'Openbank', bankcode = '50034200', username = 'card-login' WHERE rowid = 2;
         UPDATE accounts SET bank_key = 2, bankcode = '50034200', bic = 'OPENDEFF',
            iban = 'DE12 5003 4200 0000 0000 01', account = '', name = 'Amazon Visa' WHERE rowid = 2;",
    );
    let import = || {
        import_with(&v, &path, |o| {
            o.create_connections = true;
            o.accounts.retain(|a| a.mm_id == 2);
        });
        let card = account_by_name(&v, "Amazon Visa");
        assert_eq!(card.connector, Some(ConnectorKind::AmazonVisa));
        assert_eq!(bookings(&v, card.id).len(), 1);
        (card.connection_id.unwrap(), card.id)
    };
    let (login, first) = import();
    sync_amazon_visa(&v, login);
    assert_eq!(v.list_accounts().unwrap().len(), 1);
    assert_eq!(bookings(&v, first).len(), 2);
    v.set_account_archived(first, true).unwrap();
    v.delete_account(first).unwrap();
    assert!(v.list_bank_connections().unwrap().is_empty());
    let (restored, card) = import();
    assert_eq!(restored, login);
    assert_ne!(card, first);
    (v, login, card)
}

#[test]
fn amazon_visa_portal_adopts_the_reimported_card_after_deletion() {
    let (v, login, card) = reimported_amazon_visa();
    sync_amazon_visa(&v, login);
    let accounts = v.list_accounts().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].id, card);
    assert_eq!(accounts[0].balance_cents, -2549);
    let txs = bookings(&v, card);
    assert_eq!(txs.len(), 2);
    assert_eq!((txs[0].amount_cents, txs[1].amount_cents), (-550, -1999));
}

#[test]
fn amex_portal_adopts_the_reimported_card_after_deletion() {
    let v = vault();
    let path = fake_db_with(
        false,
        "UPDATE banks SET name = 'American Express', bankcode = '', username = 'amex-login' WHERE rowid = 2;
         UPDATE accounts SET bank_key = 2, bankcode = '', account = 'xxxx-31003',
            name = 'Amex Aktiv', refresh = 3 WHERE rowid = 2;",
    );
    let import = || {
        import_with(&v, &path, |o| {
            o.create_connections = true;
            o.accounts.retain(|a| a.mm_id == 2);
        });
        let card = account_by_name(&v, "Amex Aktiv");
        assert_eq!(card.connector, Some(ConnectorKind::AmericanExpress));
        assert_eq!(bookings(&v, card.id).len(), 1);
        (card.connection_id.unwrap(), card.id)
    };
    // The single-card capture carries neither a card key nor a number.
    let sync = |login| {
        let body = r#"{"summary":{"total_balance":{"amount":"32,33"}},"transactions":[{"post_date":"2026-11-01","billing_amount":"12,34","description":"Shop","reference_number":"R1"}]}"#;
        v.clone()
            .import_portal_capture(login, vec![body.into()], "[]".into())
            .unwrap();
    };
    let (login, first) = import();
    sync(login);
    assert_eq!(v.list_accounts().unwrap().len(), 1);
    assert_eq!(bookings(&v, first).len(), 2);
    v.set_account_archived(first, true).unwrap();
    v.delete_account(first).unwrap();
    assert!(v.list_bank_connections().unwrap().is_empty());
    let (restored, card) = import();
    assert_eq!(restored, login);
    assert_ne!(card, first);
    sync(restored);
    let accounts = v.list_accounts().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].id, card);
    assert_eq!(bookings(&v, card).len(), 2);
}

#[test]
fn amazon_visa_portal_does_not_adopt_for_a_key_without_a_card_number() {
    let (v, login, card) = reimported_amazon_visa();
    let body = r#"{"elements":[{"id":"other","date":"2024-03-01","description":"Other","amounts":[{"currency":"EUR","totalAmount":-5.50}]}]}"#;
    v.clone()
        .import_portal_capture_cards(
            login,
            vec![body.into()],
            vec!["other-card".into()],
            vec![],
            "[]".into(),
        )
        .unwrap();
    assert_eq!(bookings(&v, card).len(), 1);
}

#[test]
fn amazon_visa_portal_skips_mismatched_or_switched_cards() {
    for change in [
        "UPDATE accounts SET iban = 'DE12 5003 4200 0000 0000 02' WHERE id = ?1",
        "UPDATE accounts SET account_number = CASE WHEN id = ?1 THEN 'xxxx-12345' ELSE 'xxxx-98765' END",
        "UPDATE accounts SET account_number = CASE WHEN id = ?1 THEN '5232 xxxx 1234' ELSE '4254 xxxx 1234' END",
        "UPDATE accounts SET currency = 'USD' WHERE id = ?1",
        "UPDATE accounts SET external_ref = 'moneymoney-db:switch:other' WHERE id = ?1",
    ] {
        let (v, login, card) = reimported_amazon_visa();
        v.db().unwrap().execute(change, [card]).unwrap();
        sync_amazon_visa(&v, login);
        assert_eq!(bookings(&v, card).len(), 1, "{change}");
    }
}

#[test]
fn amazon_visa_portal_does_not_guess_between_two_imported_cards() {
    let (v, login, card) = reimported_amazon_visa();
    let other = v.db().unwrap().query_row(
        "INSERT INTO accounts(connection_id, group_id, external_ref, currency, kind, name)
         SELECT connection_id, group_id, 'moneymoney-db:other', currency, kind, 'Other' FROM accounts WHERE id = ?1
         RETURNING id",
        [card],
        |r| r.get::<_, i64>(0),
    ).unwrap();
    // Without a card key, the import must fail closed instead of guessing an
    // existing account or creating a third account for an unidentified card.
    let account_snapshot = || {
        v.list_accounts()
            .unwrap()
            .into_iter()
            .map(|a| {
                (
                    a.id,
                    a.connection_id,
                    a.balance_cents,
                    a.balance_date,
                    a.credit_limit_cents,
                    a.available_credit_cents,
                )
            })
            .collect::<Vec<_>>()
    };
    let before = account_snapshot();
    assert_eq!(before.len(), 2);
    for body in [
        amazon_visa_capture_body(),
        r#"{"currentBalance":0,"availableAmount":1000,"currentAmountAuthorized":0,"limit":1000}"#,
        r#"{"elements":[{"id":"H1","date":"2024-03-01","description":"Shop","amounts":[{"currency":"EUR","totalAmount":-5.50}],"transactionStatusCode":"AUTHORIZED"}]}"#,
    ] {
        let result = crate::i18n::with_language(crate::i18n::Lang::De, || {
            v.clone()
                .import_portal_capture(login, vec![body.into()], "[]".into())
        });
        let Err(CoreError::InvalidInput { message }) = result else {
            panic!("ambiguous card import must be rejected");
        };
        assert_eq!(
            message,
            "Kartenzuordnung nicht eindeutig. Keine Daten übernommen."
        );
        assert_eq!(account_snapshot(), before);
        assert_eq!(bookings(&v, card).len(), 1);
        assert!(bookings(&v, other).is_empty());
    }
}

#[test]
fn amazon_visa_portal_leaves_another_logins_import_alone() {
    let (v, login, card) = reimported_amazon_visa();
    let other = v
        .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "other".into())
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET connection_id = ?1 WHERE id = ?2",
            params![other, card],
        )
        .unwrap();
    sync_amazon_visa(&v, login);
    assert_eq!(account_by_id(&v, card).connection_id, Some(other));
    assert_eq!(bookings(&v, card).len(), 1);
}

#[test]
fn starter_categories_are_replaced_in_an_empty_vault() {
    let v = vault();
    assert!(v.seed_starter_categories().unwrap() > 0);
    assert!(!v.list_rules().unwrap().is_empty());
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert!(p.replaces_starter_categories);
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let mut names: Vec<String> = v
        .list_categories(None, None)
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Gehalt",
            "Haushalt",
            "Nebenkosten",
            "Steuern / Büro",
            "Strom",
            "Supermarkt",
            "Wohnen"
        ]
    );
    assert!(v.list_rules().unwrap().is_empty());
}

#[test]
fn category_colors_are_taken_over_without_overwriting_own_ones() {
    let v = vault();
    let path = fake_db_with(
        false,
        "UPDATE category_groups SET color = '#ff9500' WHERE rowid = 1;  -- Haushalt
         UPDATE category_groups SET color = '#0a0' WHERE rowid = 2;     -- Wohnen (#rgb)
         UPDATE categories SET color = '#34C759ff' WHERE rowid = 2;     -- Supermarkt (#rrggbbaa)
         UPDATE categories SET color = '''#ff3b30''' WHERE rowid = 4;   -- Strom (quoted)
         UPDATE categories SET color = 'blau' WHERE rowid = 3;          -- Gehalt (invalid)
         INSERT INTO category_groups (rowid, name, group_key, sort, color)
           VALUES (9, 'Leer', 0, 9, '#123456');                         -- no categories",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    let color = |name: &str| {
        v.list_categories(None, None)
            .unwrap()
            .into_iter()
            .find(|c| c.name == name)
            .map(|c| c.color_hex)
    };
    assert_eq!(color("Haushalt").as_deref(), Some("#FF9500"));
    assert_eq!(color("Wohnen").as_deref(), Some("#00AA00"));
    assert_eq!(color("Supermarkt").as_deref(), Some("#34C759"));
    assert_eq!(color("Strom").as_deref(), Some("#FF3B30"));
    {
        // taken-over colours are stamped for the sync merge, grey ones not touched
        let db = v.db().unwrap();
        let ms = |name: &str| -> i64 {
            db.query_row(
                "SELECT color_ms FROM categories WHERE name = ?1 AND deleted_ms IS NULL",
                [name],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(
            ms("Strom") >= ms("Gehalt"),
            "colour stamp not older than creation"
        );
        assert!(ms("Strom") > 0);
    }
    assert_eq!(color("Gehalt").as_deref(), Some(DEFAULT_CATEGORY_COLOR));
    assert_eq!(
        color("Nebenkosten").as_deref(),
        Some(DEFAULT_CATEGORY_COLOR)
    );
    assert_eq!(color("Leer"), None, "empty groups are not created");

    // a colour chosen in GiroCrab survives a second import
    let strom = v
        .list_categories(None, None)
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Strom")
        .unwrap();
    v.update_category(
        strom.id,
        strom.name,
        strom.parent_id,
        strom.sf_symbol,
        "#5856D6".into(),
    )
    .unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(color("Strom").as_deref(), Some("#5856D6"));
    assert_eq!(color("Haushalt").as_deref(), Some("#FF9500"));
}

#[test]
fn mm_color_formats() {
    assert_eq!(mm_color("#ff9500").as_deref(), Some("#FF9500"));
    assert_eq!(mm_color(" '#FF9500' ").as_deref(), Some("#FF9500"));
    assert_eq!(mm_color("#abc").as_deref(), Some("#AABBCC"));
    assert_eq!(mm_color("#11223344").as_deref(), Some("#112233"));
    for bad in ["", "ff9500", "#ff95", "#gg9500", "rot", "#"] {
        assert_eq!(mm_color(bad), None, "{bad:?}");
    }
}

#[test]
fn starter_categories_stay_when_the_vault_has_bookings() {
    let v = vault();
    let starter = v.seed_starter_categories().unwrap() as usize;
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    // second run: the vault now has bookings, nothing is replaced
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert!(!p.replaces_starter_categories);
    let before = v.list_categories(None, None).unwrap().len();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(v.list_categories(None, None).unwrap().len(), before);

    let v = vault();
    v.seed_starter_categories().unwrap();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    // categories not wanted: the starter set stays
    let mut o = options_from(&p, false);
    o.import_categories = false;
    v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert_eq!(v.list_categories(None, None).unwrap().len(), starter);
}

/// Soft-deleted bookings without a category are no bookings: the vault counts as empty.
#[test]
fn deleted_bookings_do_not_count_as_existing() {
    let v = vault();
    v.seed_starter_categories().unwrap();
    {
        let db = v.db().unwrap();
        db.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (1, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'x', 'X');
             INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
             VALUES (1, 'e1', '2026-01-01', -5);",
        )
        .unwrap();
    }
    v.set_account_archived(1, true).unwrap();
    v.delete_account(1).unwrap();
    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    assert!(p.replaces_starter_categories);
}

/// #1992: an own category and rule in a vault without bookings keep the tree.
#[test]
fn own_categories_and_rules_keep_the_starter_tree() {
    let v = vault();
    v.seed_starter_categories().unwrap();
    let hobby = v
        .create_category("Hobby".into(), None, "tag".into(), "#808080".into())
        .unwrap();
    let kid = v
        .create_category(
            "Modellbau".into(),
            Some(hobby),
            "tag".into(),
            "#808080".into(),
        )
        .unwrap();
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO rules(name, category_id, pattern) VALUES ('Bastelbedarf', ?1, 'Bastel')",
            [kid],
        )
        .unwrap();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert!(!p.replaces_starter_categories);
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let db = v.db().unwrap();
    let n = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(
        n("SELECT count(*) FROM categories WHERE deleted_ms IS NOT NULL"),
        0
    );
    assert_eq!(
        n("SELECT count(*) FROM rules WHERE deleted_ms IS NOT NULL"),
        0
    );
    assert_eq!(
        n(
            "SELECT count(*) FROM rules r JOIN categories c ON c.id = r.category_id
           WHERE r.name = 'Bastelbedarf' AND c.name = 'Modellbau' AND c.deleted_ms IS NULL"
        ),
        1
    );
}

/// #1992: only the untouched starter seed may be replaced; any edit of it,
/// even one undone again, keeps the tree.
#[test]
fn edited_starter_data_is_not_replaced() {
    fn untouched_after(edit: impl Fn(&Vault, i64)) -> bool {
        let v = vault();
        v.seed_starter_categories().unwrap();
        let db = v.db().unwrap();
        let sql = "SELECT id FROM categories WHERE name = 'Supermarkt'";
        let id: i64 = db.query_row(sql, [], |r| r.get(0)).unwrap();
        drop(db);
        edit(&v, id);
        let db = v.db().unwrap();
        crate::demo::is_untouched_starter(&db).unwrap()
    }
    fn update(v: &Vault, id: i64, parent: bool, sym: &str, color: &str) {
        let db = v.db().unwrap();
        let sql = "SELECT parent_id FROM categories WHERE id = ?1";
        let p: Option<i64> = db.query_row(sql, [id], |r| r.get(0)).unwrap();
        drop(db);
        let p = p.filter(|_| parent);
        v.update_category(id, "Supermarkt".into(), p, sym.into(), color.into())
            .unwrap();
    }
    assert!(untouched_after(|_, _| {}));
    assert!(untouched_after(|v, id| update(
        v, id, true, "cart", "#B5474F"
    )));
    let edits: [(&str, &dyn Fn(&Vault, i64)); 7] = [
        ("icon", &|v, id| update(v, id, true, "tag", "#B5474F")),
        ("color", &|v, id| update(v, id, true, "cart", "#000000")),
        ("parent", &|v, id| update(v, id, false, "cart", "#B5474F")),
        ("undone", &|v, id| {
            update(v, id, true, "tag", "#B5474F");
            update(v, id, true, "cart", "#B5474F");
        }),
        ("budget", &|v, id| {
            v.set_category_budget(id, Some(100)).unwrap()
        }),
        ("deleted", &|v, id| v.delete_category(id).unwrap()),
        ("rule", &|v, _| {
            let sql = "UPDATE rules SET pattern = 'REWE' WHERE name = 'Supermärkte'";
            v.db().unwrap().execute(sql, []).unwrap();
        }),
    ];
    for (what, edit) in edits {
        assert!(!untouched_after(edit), "{what}");
    }
}

/// #1992: a second import of a source without bookings keeps the imported
/// tree (same row and uuid) and the edits made in between.
#[test]
fn repeated_import_without_bookings_keeps_category_identity() {
    let v = vault();
    v.seed_starter_categories().unwrap();
    let path = fake_db_with(false, "DELETE FROM transactions;");
    let run = || {
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
            .unwrap();
        p.replaces_starter_categories
    };
    let haushalt = || -> (i64, Option<i64>, String, String) {
        let sql = "SELECT id, parent_id, uuid, sf_symbol FROM categories
                    WHERE name = 'Haushalt' AND deleted_ms IS NULL";
        let db = v.db().unwrap();
        db.query_row(sql, [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
    };
    assert!(run(), "untouched starter tree in a vault without bookings");
    let (id, parent, uuid, _) = haushalt();
    v.update_category(
        id,
        "Haushalt".into(),
        parent,
        "sofa".into(),
        "#FF9500".into(),
    )
    .unwrap();
    assert!(!run(), "the imported tree is kept");
    assert_eq!(haushalt(), (id, parent, uuid, "sofa".to_string()));
}

#[test]
fn directory_banks_map_to_fints_keys() {
    // (bank code, name) -> stored connector key
    for (code, name, key) in [
        ("50010517", "ING", "fints:50010517"),
        ("43060967", "GLS Gemeinschaftsbank", "fints:43060967"),
        ("12030000", "DKB", "fints:12030000"),
        ("76030080", "Consorsbank", "fints:76030080"),
        ("10077777", "Norisbank", "fints:10077777"),
        ("66090800", "BBBank", "fints:66090800"),
        ("30060601", "apoBank", "fints:30060601"),
        ("83094495", "EthikBank", "fints:83094495"),
        ("10050000", "Berliner Sparkasse", "fints:10050000"),
        ("10070000", "Deutsche Bank", "fints:10070000"),
        ("70020270", "HypoVereinsbank", "fints:70020270"),
        ("1005 0000", "Berliner Sparkasse", "fints:10050000"),
    ] {
        let (kind, k) = connector_key_for(code, name).unwrap_or_else(|| panic!("{code}"));
        assert_eq!(kind, ConnectorKind::FinTsGeneric, "{code}");
        assert_eq!(k, key);
    }
    // dedicated connectors keep precedence over the directory
    assert_eq!(
        connector_key_for("20041111", "comdirect").unwrap().0,
        ConnectorKind::Comdirect
    );
    assert_eq!(
        connector_key_for("52090000", "Volksbank Kassel Göttingen")
            .unwrap()
            .1,
        "fints:52090000"
    );
    // unknown German bank code stays unsupported
    assert!(connector_key_for("12345678", "Sparkasse Musterstadt").is_none());
}

#[test]
fn generic_enable_banking_connection_is_stored_once() {
    let v = vault();
    let a = v
        .add_enable_banking_connection("N26".into(), "de".into(), "".into(), "".into())
        .unwrap();
    let b = v
        .add_enable_banking_connection("N26".into(), "DE".into(), "N26".into(), "".into())
        .unwrap();
    assert_eq!(a, b);
    assert!(
        v.add_enable_banking_connection("".into(), "DE".into(), "".into(), "".into())
            .is_err()
    );
    assert!(
        v.add_enable_banking_connection("N26".into(), "DEU".into(), "".into(), "".into())
            .is_err()
    );
    let c = v.list_bank_connections().unwrap();
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].connector, ConnectorKind::EnableBanking);
    assert_eq!(c[0].display_name, "N26");
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

fn pdf(text: &str) -> Vec<u8> {
    format!("%PDF-1.4\n{text}\n%%EOF").into_bytes()
}

/// A MoneyMoney database listing four documents (and a deleted one) the way
/// MoneyMoney does: bank folder, file name, date, upper-case SHA-256.
fn statements_db() -> String {
    let (a, b, c, d) = (pdf("A"), pdf("B"), pdf("C"), pdf("D"));
    fake_db_with(
        false,
        &format!(
            "INSERT INTO statements (rowid, account_key, name, directory, filename, created_tsp, deleted, digest) VALUES
               (1, 1, 'Girokonto', 'Musterbank', 'Kontoauszug_2026_001.pdf', 1767225600, 0, '{}'),
               (2, 1, 'Girokonto', 'Musterbank', 'Steuerbescheinigung_2025.pdf', 1767312000, 0, '{}'),
               (3, 1, 'Girokonto', 'Musterbank', 'Kreditkartenabrechnung_2026_01.pdf', 1767398400, 0, '{}'),
               (4, 1, 'Girokonto', 'Musterbank', 'Geloescht.pdf', 1767398400, 1, ''),
               (5, 2, 'Visa-Karte', 'Musterbank', 'Vertragsinformationen.pdf', 1767484800, 0, '{}');",
            sha256(&a),
            sha256(&b),
            sha256(&c),
            sha256(&d)
        ),
    )
}

fn docs(v: &Vault) -> Vec<(String, String, String, String)> {
    let mut out: Vec<_> = v
        .list_all_documents(crate::documents::DocumentFilter::default())
        .unwrap()
        .into_iter()
        .map(|d| (d.file_name, d.doc_type, d.doc_date, d.title))
        .collect();
    out.sort();
    out
}

#[test]
fn statements_are_imported_from_the_moneymoney_folder() {
    // <folder>/Database/MoneyMoney.sqlite + <folder>/Statements/<bank>/<file>
    let folder = temp("mm-folder");
    let bank = folder.join("Statements").join("Musterbank");
    std::fs::create_dir_all(&bank).unwrap();
    std::fs::create_dir_all(folder.join("Database")).unwrap();
    std::fs::rename(
        statements_db(),
        folder.join("Database").join("MoneyMoney.sqlite"),
    )
    .unwrap();
    std::fs::write(bank.join("Kontoauszug_2026_001.pdf"), pdf("A")).unwrap();
    // B is missing, C has other content than the database says, D is fine
    std::fs::write(bank.join("Kreditkartenabrechnung_2026_01.pdf"), pdf("X")).unwrap();
    std::fs::write(bank.join("Vertragsinformationen.pdf"), pdf("D")).unwrap();
    std::fs::write(bank.join("Fremd.pdf"), pdf("F")).unwrap();
    let path = folder.to_string_lossy().to_string();

    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert!(p.database_path.ends_with("MoneyMoney.sqlite"));
    assert!(p.statements_dir.as_deref().unwrap().ends_with("Statements"));
    assert_eq!((p.statement_count, p.statements_found), (4, 3));
    assert_eq!(p.statements_bytes, 3 * pdf("A").len() as u64);
    let giro = p.accounts.iter().find(|a| a.name == "Girokonto").unwrap();
    assert_eq!(giro.statement_count, 3, "the deleted one is not counted");

    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(
        (
            r.documents_imported,
            r.documents_missing,
            r.documents_mismatched,
            r.documents_unlisted
        ),
        (2, 1, 1, 1)
    );
    assert_eq!(
        docs(&v),
        vec![
            (
                "Kontoauszug_2026_001.pdf".to_string(),
                "kontoauszug".to_string(),
                "2026-01-01".to_string(),
                "Kontoauszug 2026 001".to_string()
            ),
            (
                "Vertragsinformationen.pdf".to_string(),
                "postbox".to_string(),
                "2026-01-04".to_string(),
                "Vertragsinformationen".to_string()
            ),
        ]
    );
    // linked to their accounts
    let giro_id = account_by_name(&v, "Girokonto").id;
    let of_giro = v
        .list_all_documents(crate::documents::DocumentFilter {
            account_id: Some(giro_id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(of_giro.len(), 1);

    // again: nothing twice; and without the option nothing at all
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!((r.documents_imported, r.documents_existing), (0, 2));
    let mut off = options_from(&p, false);
    off.import_statements = false;
    let r = v.import_moneymoney_database(path, PW.into(), off).unwrap();
    assert_eq!(
        (
            r.documents_imported,
            r.documents_existing,
            r.documents_missing
        ),
        (0, 0, 0)
    );
    assert_eq!(docs(&v).len(), 2);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_statement_already_fetched_from_the_bank_is_not_imported_again() {
    // #4111: the same PDF came in through a bank fetch, without an account
    let folder = temp("mm-folder-fetched");
    let bank = folder.join("Statements").join("Musterbank");
    std::fs::create_dir_all(&bank).unwrap();
    std::fs::create_dir_all(folder.join("Database")).unwrap();
    std::fs::rename(
        statements_db(),
        folder.join("Database").join("MoneyMoney.sqlite"),
    )
    .unwrap();
    std::fs::write(bank.join("Kontoauszug_2026_001.pdf"), pdf("A")).unwrap();
    std::fs::write(bank.join("Vertragsinformationen.pdf"), pdf("D")).unwrap();
    let path = folder.to_string_lossy().to_string();

    let v = vault();
    crate::documents::insert_doc(
        &v.db().unwrap(),
        None,
        None,
        "Kontoauszug",
        "kontoauszug",
        "application/pdf",
        "auszug.pdf",
        &pdf("A"),
        "bank:postbox:1",
        "2026-01-01",
    )
    .unwrap()
    .unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!((r.documents_imported, r.documents_existing), (1, 1));
    assert_eq!(
        r.documents_unlisted, 0,
        "the listed file is not counted as unlisted"
    );
    let all = v
        .list_all_documents(crate::documents::DocumentFilter::default())
        .unwrap();
    assert_eq!(all.len(), 2);
    let fetched = all
        .iter()
        .find(|d| d.source_url == "bank:postbox:1")
        .unwrap();
    assert_eq!(
        fetched.account_id,
        Some(account_by_name(&v, "Girokonto").id),
        "the copy gets the account of the import"
    );
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_moved_statement_already_in_the_vault_is_not_unlisted() {
    // #4111: as above, but the user moved and renamed PDF A: it is found by its checksum
    let folder = temp("mm-folder-fetched-moved");
    let bank = folder.join("Statements").join("Musterbank");
    let other = folder.join("Statements").join("Ablage");
    std::fs::create_dir_all(&bank).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::create_dir_all(folder.join("Database")).unwrap();
    std::fs::rename(
        statements_db(),
        folder.join("Database").join("MoneyMoney.sqlite"),
    )
    .unwrap();
    std::fs::write(other.join("Auszug_Januar.pdf"), pdf("A")).unwrap();
    std::fs::write(bank.join("Vertragsinformationen.pdf"), pdf("D")).unwrap();
    let path = folder.to_string_lossy().to_string();

    let v = vault();
    crate::documents::insert_doc(
        &v.db().unwrap(),
        None,
        None,
        "Kontoauszug",
        "kontoauszug",
        "application/pdf",
        "auszug.pdf",
        &pdf("A"),
        "bank:postbox:1",
        "2026-01-01",
    )
    .unwrap()
    .unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!((r.documents_imported, r.documents_existing), (1, 1));
    assert_eq!(r.documents_unlisted, 0, "the moved file is listed");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn statements_of_a_backup_come_from_a_separately_saved_folder() {
    // a single database file somewhere: documents are listed, but no files
    let path = statements_db();
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(
        (
            p.statement_count,
            p.statements_found,
            p.statements_dir.clone()
        ),
        (4, 0, None)
    );
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!((r.documents_imported, r.documents_missing), (0, 4));

    // later, with a manual backup of the PDFs: A renamed in a subfolder (found
    // by checksum), B by its name without the bank folder, C and D not saved
    let saved = temp("mm-saved");
    std::fs::create_dir_all(saved.join("alt")).unwrap();
    std::fs::write(saved.join("alt").join("scan 1.PDF"), pdf("A")).unwrap();
    std::fs::write(saved.join("Steuerbescheinigung_2025.pdf"), pdf("B")).unwrap();
    std::fs::write(saved.join("notiz.txt"), b"kein PDF").unwrap();
    let dir = saved.to_string_lossy().to_string();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), Some(dir.clone()))
        .unwrap();
    assert_eq!((p.statement_count, p.statements_found), (4, 2));
    let mut options = options_from(&p, false);
    options.statements_dir = Some(dir);
    let r = v
        .import_moneymoney_database(path, PW.into(), options)
        .unwrap();
    assert_eq!(
        (
            r.documents_imported,
            r.documents_missing,
            r.documents_mismatched,
            r.documents_unlisted
        ),
        (2, 2, 0, 0)
    );
    let d = docs(&v);
    assert_eq!(d.len(), 2);
    // the original file name and date come from the database
    assert_eq!(d[0].0, "Kontoauszug_2026_001.pdf");
    assert_eq!(
        (d[1].0.as_str(), d[1].1.as_str(), d[1].2.as_str()),
        ("Steuerbescheinigung_2025.pdf", "steuer", "2026-01-02")
    );
    let _ = std::fs::remove_dir_all(saved);
}

#[test]
fn brand_banks_with_pseudo_bank_code_map_to_their_connector() {
    assert_eq!(
        connector_for("10012345", "Trade Republic"),
        Some(ConnectorKind::TradeRepublic)
    );
    assert_eq!(connector_for("", "PayPal"), Some(ConnectorKind::PayPal));
    assert_eq!(connector_for("12345678", "Sparkasse Musterstadt"), None);
    assert_eq!(
        connector_for("20041111", "comdirect"),
        Some(ConnectorKind::Comdirect)
    );
    // bunq: MoneyMoney files it under its German bank code; the login is an
    // API key, never a stored PIN, so no PIN is carried over.
    assert_eq!(connector_for("37019000", "bunq"), Some(ConnectorKind::Bunq));
    assert_eq!(connector_for("", "bunq"), Some(ConnectorKind::Bunq));
    assert_eq!(connector_for("BUNQNL2A", ""), Some(ConnectorKind::Bunq));
    // logins of web services without a bank code, by their service name
    assert_eq!(
        connector_for("", "Monefit SmartSaver"),
        Some(ConnectorKind::Monefit)
    );
    assert_eq!(
        connector_for("", "Go and Grow"),
        Some(ConnectorKind::GoAndGrow)
    );
    assert_eq!(connector_for("", "Bondora"), Some(ConnectorKind::GoAndGrow));
    // banks without FinTS that GiroCrab reaches through its own login
    for (code, name) in [("10110600", "Quirin Privatbank"), ("", "quirion")] {
        assert_eq!(
            connector_for(code, name),
            Some(ConnectorKind::Quirion),
            "{name}"
        );
    }
    for (code, name) in [("70013000", "FNZ Bank"), ("", "ebase")] {
        assert_eq!(
            connector_for(code, name),
            Some(ConnectorKind::Fnz),
            "{name}"
        );
    }
    assert_eq!(connector_for("", "Bitpanda"), Some(ConnectorKind::Bitpanda));
}

/// Banks without FinTS that GiroCrab reaches through their own login (#2695):
/// by the bank code the bank search routes, else by a brand name of the bank
/// search (no bank code, or one shared with other brands).
#[test]
fn own_logins_are_recognised_by_bank_code_or_brand_name() {
    for (code, name, kind) in [
        ("20120700", "Hanseatic Bank", ConnectorKind::HanseaticBank),
        ("50025000", "Stellantis Bank", ConnectorKind::OpelDirektbank),
        ("37021548", "Ford Bank", ConnectorKind::FordMoney),
        ("25410200", "BHW Bausparkasse", ConnectorKind::Bhw),
        ("50021120", "FIL Fondsbank", ConnectorKind::Ffb),
        ("50012800", "Alte Leipziger", ConnectorKind::AlteLeipziger),
        (
            "62220000",
            "Schwäbisch Hall",
            ConnectorKind::SchwaebischHall,
        ),
        // Solaris holds the accounts of many brands
        ("11010100", "Kontist", ConnectorKind::Kontist),
        ("", "finpension", ConnectorKind::Finpension),
        ("", "Lufthansa AirPlus", ConnectorKind::AirPlus),
        ("", "BW-Bank Kreditkarte", ConnectorKind::BwBankCard),
        ("", "LBS Baden-Württemberg", ConnectorKind::LbsSued),
        ("", "LBS Süd", ConnectorKind::LbsSued),
        ("", "Advanzia Bank", ConnectorKind::Advanzia),
        ("", "Opel Bank", ConnectorKind::OpelDirektbank),
        ("", "Volkswagen Bank", ConnectorKind::VolkswagenBank),
        ("", "Go & Grow", ConnectorKind::GoAndGrow),
    ] {
        assert_eq!(connector_for(code, name), Some(kind), "{code} {name}");
    }
}

/// A product word or a namesake is no brand: such a login stays without a
/// connector rather than getting a wrong one (#2695).
#[test]
fn product_words_and_namesakes_get_no_own_login() {
    for (code, name) in [
        ("", "Tagesgeld"),
        ("", "Mastercard"),
        ("", "Geschäftskonto"),
        ("", "Bausparen"),
        ("11010100", "Solaris"),
        // the Austrian easybank is another bank (#2256)
        ("", "easybank"),
        ("", "Sparkasse Schwäbisch Hall-Crailsheim"),
        ("", "Bitcoin"),
        // another Landesbausparkasse with its own portal
        ("", "LBS Hessen-Thüringen"),
    ] {
        assert_eq!(connector_for(code, name), None, "{code} {name}");
    }
}

/// Punctuation in the login name does not count: brackets, commas and `&`
/// neither hide a brand nor make one up (#2834).
#[test]
fn own_login_names_with_punctuation_find_their_bank() {
    for (name, kind) in [
        ("BHW (Bausparen)", ConnectorKind::Bhw),
        ("Alte Leipziger, Bausparen", ConnectorKind::AlteLeipziger),
        ("Ford Money,", ConnectorKind::FordMoney),
        ("FFB (FIL Fondsbank)", ConnectorKind::Ffb),
        ("Bondora (Go & Grow)", ConnectorKind::GoAndGrow),
    ] {
        assert_eq!(connector_for("", name), Some(kind), "{name}");
    }
    for name in ["(Bausparen)", " & "] {
        assert_eq!(connector_for("", name), None, "{name}");
    }
}

/// The preview offers such a login instead of "Nicht verfügbar" (#2695);
/// PSD2 stays the alternative where the catalogue has the bank.
#[test]
fn own_logins_without_fints_are_offered_in_the_preview() {
    let extra = "
INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
  (10, 'DE', '20120700', 'kunde', '', 'GEHEIM-10', 'Hanseatic Bank', 'SYS', 'LS'),
  (11, 'DE', '11010100', 'max@example.com', '', 'GEHEIM-11', 'Kontist', 'SYS', 'LS');
INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, bic, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
  (10, 10, '', '', 0, '', '', 'EUR', 'GenialCard', 'Max Mustermann', 0, 0, 10, 0, 1, 'GEHEIM'),
  (11, 11, '', '', 0, '', '', 'EUR', 'Geschäftskonto', 'Max Mustermann', 0, 0, 11, 0, 1, 'GEHEIM');
";
    let p = vault()
        .preview_moneymoney_database(fake_db_with(false, extra), PW.into(), None)
        .unwrap();
    let keys = |id: i64| -> Vec<String> {
        let b = p.banks.iter().find(|b| b.mm_id == id).unwrap();
        b.connection_options.iter().map(|o| o.key.clone()).collect()
    };
    assert_eq!(keys(10), ["hanseatic", "enablebanking:DE:Hanseatic Bank"]);
    assert_eq!(keys(11), ["kontist"]);
}

/// A quirion login gets the quirion connector, and its first fetch takes over
/// the imported clearing account (same IBAN) and depot (the only one without an
/// IBAN) instead of adding them a second time.
#[test]
fn quirion_login_is_connected_and_its_first_fetch_adopts_the_imported_accounts() {
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
           (4, 'DE', '10110600', 'max@example.com', '', 'GEHEIM-4', 'quirion', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
           (6, 4, '1234567890', '10110600', 0, 'DE44101106001234567890', 'EUR', 'Verrechnungskonto', 'Max Mustermann', 0, 0, 6, 0, 0, 'GEHEIM'),
           (7, 4, '4711', '10110600', 1, '', 'EUR', 'quirion Depot', 'Max Mustermann', 0, 7, 7, 0, 0, 'GEHEIM');",
    );
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let bank = p.banks.iter().find(|b| b.mm_id == 4).unwrap();
    assert_eq!(bank.connector, Some(ConnectorKind::Quirion));
    assert_eq!(
        bank.connection_options
            .first()
            .map(|o| (o.via, o.key.as_str())),
        Some((MoneyMoneyDbConnectionVia::OwnApi, "quirion"))
    );
    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let clearing = account_by_name(&v, "Verrechnungskonto").id;
    let depot = account_by_name(&v, "quirion Depot").id;
    let (connection, accounts) = {
        let db = v.db().unwrap();
        let connection: i64 = db
            .query_row(
                "SELECT id FROM bank_connections WHERE connector = 'quirion'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let accounts: i64 = db
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
            .unwrap();
        (connection, accounts)
    };
    let remote = |external_ref: &str, iban: &str, kind| crate::connectors::RemoteAccount {
        external_ref: external_ref.into(),
        name: external_ref.into(),
        owner: "Max Mustermann".into(),
        iban: iban.into(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind,
        balance_cents: 100,
        balance_date: "2026-11-20".into(),
    };
    crate::connectors::store_fetch(
        &v,
        ConnectorKind::Quirion,
        connection,
        crate::connectors::FetchResult {
            accounts: vec![
                remote(
                    "clearing:1",
                    "DE44101106001234567890",
                    AccountKind::Checking,
                ),
                remote("depot:1:2", "", AccountKind::Brokerage),
            ],
            ..Default::default()
        },
    )
    .unwrap();
    let db = v.db().unwrap();
    let after: i64 = db
        .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(after, accounts, "no second clearing account or depot");
    for (id, external_ref) in [(clearing, "clearing:1"), (depot, "depot:1:2")] {
        let (cid, found): (i64, String) = db
            .query_row(
                "SELECT connection_id, external_ref FROM accounts WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((cid, found.as_str()), (connection, external_ref));
    }
}

/// A login at a bank that shut down FinTS (Wüstenrot Bank, now OLB) is not turned into a
/// FinTS login that can never fetch (#2020): the import leaves its accounts unconnected.
#[test]
fn bank_without_fints_gets_no_fints_login() {
    for blz in ["60420000", "60420020"] {
        assert_eq!(connector_for(blz, "Wüstenrot"), None, "{blz}");
    }
}

#[test]
fn bunq_accounts_are_recognised_in_every_country() {
    // BIC of any bunq branch
    for bic in [
        "BUNQNL2A",
        "BUNQDE82",
        "BUNQFRP2",
        "BUNQESM2",
        "bunqitm2",
        "BUNQNL2AXXX",
    ] {
        assert!(is_bunq_account(bic, "", ""), "{bic}");
    }
    // bank code: German branch, or a BIC MoneyMoney put in the bank code field
    assert!(is_bunq_account("", "", "370 190 00"));
    assert!(is_bunq_account("", "", "BUNQFRP2"));
    // IBAN alone: Dutch (bank id BUNQ) and German (bank code 37019000)
    assert!(is_bunq_account("", "NL12 BUNQ 0123 4567 89", ""));
    assert!(is_bunq_account("", "DE12 3701 9000 1234 5678 90", ""));
    // not bunq
    assert!(!is_bunq_account("INGBNL2A", "NL12 INGB 0123 4567 89", ""));
    assert!(!is_bunq_account(
        "",
        "DE89 3704 0044 0532 0130 00",
        "37040044"
    ));
    assert!(!is_bunq_account("BUNQ", "", "")); // too short for a BIC
    assert!(!is_bunq_account("", "", ""));
}

#[test]
fn bunq_logins_under_foreign_codes_get_a_bunq_connection_without_pin() {
    // Two bunq logins MoneyMoney filed without the German bank code: one
    // recognised by a Dutch IBAN, one by a French branch BIC only.
    let extra = "
INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
  (10, 'NL', '', 'me@example.com', '', 'GEHEIM-10', 'Mein Bankkonto', 'SYS', 'LS'),
  (11, 'FR', '', 'other@example.com', '', 'GEHEIM-11', 'Compte', 'SYS', 'LS');
INSERT INTO pins (bank_key, pin) VALUES (10, '1010');
INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, bic, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
  (10, 10, '', '', 0, 'NL12 BUNQ 0123 4567 89', '', 'EUR', 'Alltag', 'Max Mustermann', 0, 0, 10, 0, 1, 'GEHEIM'),
  (11, 11, '', '', 0, 'FR76 1234 5123 4512 3456 7890 123', 'BUNQFRP2', 'EUR', 'Courant', 'Max Mustermann', 0, 0, 11, 0, 1, 'GEHEIM');
";
    let v = vault();
    let path = fake_db_with(false, extra);
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    for id in [10, 11] {
        let b = p.banks.iter().find(|b| b.mm_id == id).unwrap();
        assert_eq!(b.connector, Some(ConnectorKind::Bunq), "bank {id}");
    }
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let bunq: Vec<_> = v
        .list_bank_connections()
        .unwrap()
        .into_iter()
        .filter(|c| c.connector == ConnectorKind::Bunq)
        .collect();
    let mut logins: Vec<_> = bunq.iter().map(|c| c.login_name.as_str()).collect();
    logins.sort();
    assert_eq!(logins, ["me@example.com", "other@example.com"]);
    // bunq signs in with an API key: no MoneyMoney PIN is carried over
    for c in &bunq {
        assert!(!v.connection_status(c.id).unwrap().has_pin);
    }
    assert_eq!(r.banks_skipped_unsupported, 1); // only the Sparkasse
    assert_eq!(r.banks_skipped_names.len(), 1);
}

#[test]
fn ayvens_logins_are_recognised_by_name_or_bic() {
    // #2665: a Dutch bank without a German bank code
    for (code, name) in [
        ("", "Ayvens Bank"),
        ("", "LeasePlan Bank"),
        ("", "Lease Plan Bank"),
        ("LPLNNL2F", ""),
        ("lplnnl2fxxx", "Tagesgeld"),
    ] {
        assert_eq!(
            connector_for(code, name),
            Some(ConnectorKind::AyvensBank),
            "{code} {name}"
        );
    }
    assert_eq!(connector_for("LPLN", ""), None); // too short for a BIC
    assert_eq!(connector_for("INGBNL2A", "ING"), None);
}

#[test]
fn ayvens_login_is_found_from_its_accounts() {
    // #2665: a login whose name and code say nothing, found by the account's
    // Dutch IBAN (bank part LPLN) or its BIC
    let extra = "
INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
  (10, 'NL', '', 'sparer', '', 'GEHEIM-10', 'Tagesgeld', 'SYS', 'LS'),
  (11, 'NL', '', 'sparer2', '', 'GEHEIM-11', 'Sparen', 'SYS', 'LS');
INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, bic, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
  (10, 10, '', '', 0, 'NL79 LPLN 0123 4567 89', '', 'EUR', 'Tagesgeld', 'Max Mustermann', 0, 0, 10, 0, 1, 'GEHEIM'),
  (11, 11, '', '', 0, '', 'LPLNNL2F', 'EUR', 'Sparkonto', 'Max Mustermann', 0, 0, 11, 0, 1, 'GEHEIM');
";
    let v = vault();
    let p = v
        .preview_moneymoney_database(fake_db_with(false, extra), PW.into(), None)
        .unwrap();
    for id in [10, 11] {
        let b = p.banks.iter().find(|b| b.mm_id == id).unwrap();
        assert_eq!(b.connector, Some(ConnectorKind::AyvensBank), "bank {id}");
        assert_eq!(
            b.connection_options.first().map(|o| o.key.as_str()),
            Some("ayvens"),
            "bank {id}"
        );
    }
}

#[test]
fn asset_class_numbers_map_only_the_confirmed_axis() {
    for (number, asset_class, instrument) in [
        (1, Some(AssetClass::Equity), None),
        (2, None, Some(InstrumentKind::Fund)),
        (3, Some(AssetClass::Bond), None),
        (4, Some(AssetClass::RealEstate), None),
        (5, Some(AssetClass::Commodity), None),
        (6, None, Some(InstrumentKind::Etf)),
        (7, Some(AssetClass::Crypto), None),
    ] {
        assert_eq!(
            moneymoney_classification(Some(number)),
            ClassificationValues {
                asset_class,
                instrument
            }
        );
    }
    for unknown in [None, Some(0), Some(-1), Some(99)] {
        assert_eq!(
            moneymoney_classification(unknown),
            ClassificationValues::default()
        );
    }
}

#[test]
fn imported_classification_refreshes_without_losing_user_choices() {
    use crate::asset_classification::ClassificationSource as S;
    let v = vault();
    // Deliberately differs from the dictionary: an explicit imported class wins.
    let path = fake_db_with(false, "UPDATE securities SET asset_class=3 WHERE rowid=1;");
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    let account = account_by_name(&v, "Depot");
    let classification = || {
        v.classified_assets(account.id)
            .unwrap()
            .into_iter()
            .find(|a| a.holding.isin == "IE00B4L5Y983")
            .unwrap()
            .classification
    };
    let first = classification();
    assert_eq!(
        (first.asset_class, first.asset_class_source),
        (AssetClass::Bond, S::Import)
    );
    assert_eq!(
        (first.instrument, first.instrument_source),
        (InstrumentKind::Etf, S::Rule)
    );
    let key = first.security_key.unwrap();
    v.set_asset_class_override(key.clone(), Some(AssetClass::Commodity))
        .unwrap();
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!(
            "PRAGMA key='{}'; UPDATE securities SET asset_class=2 WHERE rowid=1;",
            PW.replace('\'', "''")
        ))
        .unwrap();
    }
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let refreshed = classification();
    assert_eq!(
        (refreshed.asset_class, refreshed.asset_class_source),
        (AssetClass::Commodity, S::User)
    );
    assert_eq!(
        (refreshed.instrument, refreshed.instrument_source),
        (InstrumentKind::Fund, S::Import)
    );
    v.set_asset_class_override(key, None).unwrap();
    assert_eq!(
        (
            classification().asset_class,
            classification().asset_class_source
        ),
        (AssetClass::Equity, S::Rule)
    );
    // Replacing two holdings also removes their obsolete cached classification rows.
    assert_eq!(
        v.db()
            .unwrap()
            .query_row("SELECT count(*) FROM holding_classifications", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn missing_asset_class_column_preserves_older_database_support() {
    let path = fake_db_with(false, "ALTER TABLE securities DROP COLUMN asset_class;");
    let source = read_source(&path, &SecretString::new(PW.into())).unwrap();
    let holdings = source.holdings.get(&3).unwrap();
    assert_eq!(holdings.len(), 2);
    assert!(
        holdings
            .iter()
            .all(|h| h.classification == ClassificationValues::default())
    );
}

#[test]
fn depot_balance_from_shown_balance_and_holdings() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let depot = p.accounts.iter().find(|a| a.name == "Depot").unwrap();
    assert!(depot.is_portfolio);
    assert_eq!(depot.computed_balance_cents, 1_234_567);
    assert!(
        depot.balance_source.contains("Saldo laut Datenbank"),
        "{}",
        depot.balance_source
    );
    assert_eq!(depot.holding_count, 2, "sold position skipped");
    // accounts without the blob keep the derived balance
    let giro = p.accounts.iter().find(|a| a.name == "Girokonto").unwrap();
    assert!(giro.balance_source.contains("Saldenverlauf"));

    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.holdings_imported, 2);
    let acc = account_by_name(&v, "Depot");
    assert_eq!(acc.balance_cents, 1_234_567);
    assert_eq!(acc.balance_date, "2026-03-07");
    let h = v.list_holdings(acc.id).unwrap();
    assert_eq!(h.len(), 2);
    let etf = h.iter().find(|x| x.isin == "IE00B4L5Y983").unwrap();
    assert_eq!(
        (
            etf.name.as_str(),
            etf.wkn.as_str(),
            etf.quantity,
            etf.current_price_cents,
            etf.purchase_price_cents,
            etf.value_cents
        ),
        ("Muster World ETF", "A0RPWH", 12.5, 8000, 7000, 100_000)
    );
    let cash = h.iter().find(|x| x.name == "Liquidität").unwrap();
    assert_eq!((cash.quantity, cash.value_cents), (0.0, 34_567));

    // second run replaces instead of duplicating
    let p2 = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r2 = v
        .import_moneymoney_database(path, PW.into(), options_from(&p2, false))
        .unwrap();
    assert_eq!(r2.holdings_imported, 2);
    assert_eq!(v.list_holdings(acc.id).unwrap().len(), 2);
}

#[test]
fn balances_blob_parsing() {
    assert_eq!(
        parse_balances_blob(Value::Text("11:4094.320000,3:EUR,".into())),
        Some((409_432, "EUR".into()))
    );
    assert_eq!(
        parse_balances_blob(Value::Blob(b"11:-671.230000,3:EUR,".to_vec())),
        Some((-67_123, "EUR".into()))
    );
    assert_eq!(parse_balances_blob(Value::Text(String::new())), None);
    assert_eq!(parse_balances_blob(Value::Null), None);
}

#[test]
fn reimport_of_emptied_depot_removes_stale_holdings() {
    let v = vault();
    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(fake_db(), PW.into(), options_from(&p, false))
        .unwrap();
    let depot = account_by_name(&v, "Depot");
    assert_eq!(v.list_holdings(depot.id).unwrap().len(), 2);

    // MoneyMoney later: all positions sold, balance down to the cash remainder
    let sold = fake_db_with(
        false,
        "UPDATE securities SET deleted = 1 WHERE account_key = 3;
         UPDATE accounts SET balances = CAST('6:0.010000,3:EUR,' AS BLOB) WHERE rowid = 3;",
    );
    let p2 = v
        .preview_moneymoney_database(sold.clone(), PW.into(), None)
        .unwrap();
    let d2 = p2.accounts.iter().find(|a| a.name == "Depot").unwrap();
    assert_eq!(d2.holding_count, 0);
    assert_eq!(
        d2.existing_account_id,
        Some(depot.id),
        "recognised by external ref"
    );
    let r = v
        .import_moneymoney_database(sold, PW.into(), options_from(&p2, false))
        .unwrap();
    assert_eq!(r.holdings_imported, 0);
    assert!(
        v.list_holdings(depot.id).unwrap().is_empty(),
        "stale positions removed"
    );
    assert_eq!(account_by_name(&v, "Depot").balance_cents, 1);
}

#[test]
fn shown_balance_also_wins_for_checking_accounts() {
    // MoneyMoney's displayed balance is authoritative for every account type:
    // it is what the user sees in MoneyMoney, independent of how far back the
    // booking history goes. The derived balance (initial balance + bookings)
    // remains the fallback for databases without the blob.
    let v = vault();
    let path = fake_db_with(
        false,
        "UPDATE accounts SET balances = CAST('10:1234.560000,3:EUR,' AS BLOB), balance_tsp = 1772971200 WHERE rowid = 1;",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let giro = p.accounts.iter().find(|a| a.name == "Girokonto").unwrap();
    assert_eq!(giro.computed_balance_cents, 123_456);
    assert!(
        giro.balance_source.contains("Saldo laut Datenbank"),
        "{}",
        giro.balance_source
    );
    // other accounts (no blob) keep the derived value and its source text
    let visa = p.accounts.iter().find(|a| a.name == "Visa-Karte").unwrap();
    assert!(
        visa.balance_source.contains("Umsätze"),
        "{}",
        visa.balance_source
    );

    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let acc = account_by_name(&v, "Girokonto");
    assert_eq!(acc.balance_cents, 123_456);
    // balance date = max(newest booking, balance timestamp)
    assert_eq!(acc.balance_date, "2026-03-08");
    // #212: the opening balance is calibrated to MoneyMoney's own balance,
    // undated (before every booking), so later bookings continue from the
    // shown value
    assert_eq!(acc.opening_balance_date, "");
    assert_eq!(
        acc.opening_balance_cents,
        Some(123_456 + 4567 + 1230 + 10_000 - 250_000)
    );
}

#[test]
fn import_takes_over_moneymoney_groups() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.groups_created, 1);
    let gs = v.list_user_groups().unwrap();
    let privat = gs
        .iter()
        .find(|g| g.name == "Privat")
        .expect("group 'Privat'");
    let mut n: Vec<_> = privat.accounts.iter().map(|a| a.name.as_str()).collect();
    n.sort();
    assert_eq!(n, ["Girokonto", "Visa-Karte"]);
    assert!(
        gs.iter().any(|g| g.is_ungrouped),
        "accounts without MoneyMoney group stay ungrouped"
    );
    // idempotent: no second group, a user move is kept on re-import
    let giro = privat
        .accounts
        .iter()
        .find(|a| a.name == "Girokonto")
        .unwrap()
        .id;
    v.move_account_to_group(giro, None, None).unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.groups_created, 0);
    let gs = v.list_user_groups().unwrap();
    assert!(
        gs.iter()
            .find(|g| g.is_ungrouped)
            .unwrap()
            .accounts
            .iter()
            .any(|a| a.id == giro)
    );
}

#[test]
fn import_takes_over_nested_groups_in_moneymoney_order() {
    let v = vault();
    // "Immobilien" (before "Privat") with two subgroups, listed Heilbronn before Neckarsulm
    let path = fake_db_with(
        false,
        "INSERT INTO account_groups (rowid, name, group_key, sort) VALUES
           (2, 'Immobilien', 0, 0), (3, 'ETW Neckarsulm', 2, 2), (4, 'ETW Heilbronn', 2, 1);
         UPDATE accounts SET group_key = 3 WHERE rowid = 3;
         UPDATE accounts SET group_key = 4 WHERE rowid = 4;",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let shown = |name: &str| {
        p.accounts
            .iter()
            .find(|a| a.name == name)
            .unwrap()
            .group_name
            .clone()
    };
    assert_eq!(shown("Depot"), "Immobilien › ETW Neckarsulm");
    assert_eq!(shown("Girokonto"), "Privat");
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.groups_created, 4);
    let tree = |v: &Vault| -> Vec<(String, u32, Vec<String>)> {
        v.list_user_groups()
            .unwrap()
            .into_iter()
            .map(|g| {
                let mut names: Vec<String> = g.accounts.into_iter().map(|a| a.name).collect();
                names.sort();
                (g.name, g.depth, names)
            })
            .collect()
    };
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        tree(&v),
        vec![
            ("Immobilien".to_string(), 0, vec![]),
            ("ETW Heilbronn".to_string(), 1, s(&["Dollar-Konto"])),
            ("ETW Neckarsulm".to_string(), 1, s(&["Depot"])),
            ("Privat".to_string(), 0, s(&["Girokonto", "Visa-Karte"])),
        ]
    );
    // the parent's sum covers its subgroups
    let groups = v.list_user_groups().unwrap();
    assert_eq!(
        groups[0].balance_cents,
        groups[1].balance_cents + groups[2].balance_cents
    );

    // re-import: nothing new, and a group the user moved stays where it is
    let heilbronn = groups[1].uuid.clone();
    v.set_user_group_parent(heilbronn, None).unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.groups_created, 0);
    let after = tree(&v);
    assert_eq!(after.iter().find(|g| g.0 == "ETW Heilbronn").unwrap().1, 0);
    assert_eq!(after.iter().find(|g| g.0 == "ETW Neckarsulm").unwrap().1, 1);
}

/// #2627: a subgroup name used in two MoneyMoney groups gives two groups,
/// each inside its own parent (before, the second found the first).
#[test]
fn import_keeps_same_name_subgroups_apart() {
    let v = vault();
    let path = fake_db_with(
        false,
        "INSERT INTO account_groups (rowid, name, group_key, sort) VALUES
           (2, 'Girokonten', 0, 0), (3, 'Aufgelöste', 2, 1), (4, 'Depots', 0, 2), (5, 'Aufgelöste', 4, 1);
         UPDATE accounts SET group_key = 3 WHERE rowid = 3;
         UPDATE accounts SET group_key = 5 WHERE rowid = 4;",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.groups_created, 5);
    let tree: Vec<(String, u32, Vec<String>)> = v
        .list_user_groups()
        .unwrap()
        .into_iter()
        .filter(|g| !g.is_ungrouped)
        .map(|g| {
            let mut names: Vec<String> = g.accounts.into_iter().map(|a| a.name).collect();
            names.sort();
            (g.name, g.depth, names)
        })
        .collect();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        tree,
        vec![
            ("Girokonten".to_string(), 0, vec![]),
            ("Aufgelöste".to_string(), 1, s(&["Depot"])),
            ("Privat".to_string(), 0, s(&["Girokonto", "Visa-Karte"])),
            ("Depots".to_string(), 0, vec![]),
            ("Aufgelöste".to_string(), 1, s(&["Dollar-Konto"])),
        ]
    );
}

/// Review of #2795, point 1 (intended, #2627): a re-import looks for each group inside
/// the one above it, as in MoneyMoney. A group the user moved since is not found again:
/// a new account gets a new group in MoneyMoney's place, and the accounts already placed
/// stay where the user put them. A lookup by name alone would bring back #2627.
#[test]
fn reimport_does_not_follow_a_moved_group() {
    let v = vault();
    let path = fake_db_with(false, VOLKSBANK_ACCOUNT);
    // first import without the Volksbank account (MoneyMoney rowid 5, group "Privat")
    import_with(&v, &path, |o| o.accounts.retain(|a| a.mm_id != 5));
    let uuid = |name: &str| {
        v.list_user_groups()
            .unwrap()
            .into_iter()
            .find(|g| g.name == name)
            .unwrap()
            .uuid
    };
    let family = v
        .create_user_group("Familie".into(), "folder".into())
        .unwrap();
    v.set_user_group_parent(uuid("Privat"), Some(family))
        .unwrap();
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.groups_created, 1);
    let mut tree: Vec<(String, u32, Vec<String>)> = v
        .list_user_groups()
        .unwrap()
        .into_iter()
        .filter(|g| !g.is_ungrouped)
        .map(|g| {
            let mut names: Vec<String> = g.accounts.into_iter().map(|a| a.name).collect();
            names.sort();
            (g.name, g.depth, names)
        })
        .collect();
    tree.sort();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        tree,
        vec![
            ("Familie".to_string(), 0, vec![]),
            ("Privat".to_string(), 0, s(&["Volksbank-Konto"])),
            ("Privat".to_string(), 1, s(&["Girokonto", "Visa-Karte"])),
        ]
    );
}

#[test]
fn imports_category_rules() {
    let v = vault();
    let path = fake_db_with(
        false,
        "UPDATE categories SET rules = 'name:REWE OR name:EDEKA' WHERE rowid = 2;
         UPDATE categories SET rules = '(Gehalt' WHERE rowid = 3;
         UPDATE categories SET rules = 'purpose:Strom* AND amount<0' WHERE rowid = 4;
         UPDATE categories SET rules = 'name:Finanzamt', apply_to_account = '1' WHERE rowid = 5;
         INSERT INTO categories (rowid, name, type, group_key, sort, rules) VALUES
           (6, 'Spenden', 1, 0, 4, 'reference:X'),
           (7, 'Sonstiges', 1, 0, 5, '   ');",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!((r.rules_created, r.rules_disabled), (5, 3));

    let rules = v.list_rules().unwrap();
    let by_name = |n: &str| rules.iter().find(|r| r.name == n).unwrap().clone();
    let supermarkt = by_name("Supermarkt");
    assert_eq!(supermarkt.match_kind, MatchKind::Expression);
    assert_eq!(supermarkt.pattern, "name:REWE OR name:EDEKA");
    assert!(supermarkt.enabled);
    assert!(supermarkt.priority >= 1000);
    assert!(by_name("Strom").enabled);
    assert!(
        by_name("Strom").priority > supermarkt.priority,
        "MoneyMoney order"
    );
    assert!(!by_name("Gehalt").enabled, "broken syntax");
    assert!(
        !by_name("Steuern / Büro (nur für bestimmte Konten)").enabled,
        "account restriction is named in the rule"
    );
    assert!(!by_name("Spenden").enabled, "unsupported field");
    assert!(
        rules.iter().all(|r| r.name != "Sonstiges"),
        "blank rule skipped"
    );

    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let again = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!((again.rules_created, again.rules_disabled), (0, 0));
    assert_eq!(v.list_rules().unwrap().len(), rules.len());
}

#[test]
fn uppercases_lowercase_operators_of_category_rules() {
    let up = uppercase_operators;
    assert_eq!(
        up("Stadtwerke or Rheinenergie or Eprimo or Stadtkasse"),
        "Stadtwerke OR Rheinenergie OR Eprimo OR Stadtkasse"
    );
    assert_eq!(
        up("(Lidl and not Aldi) or Rewe"),
        "(Lidl AND NOT Aldi) OR Rewe"
    );
    assert_eq!(up("not Aldi"), "NOT Aldi");
    // words that merely contain an operator, phrases, regexes and field values stay
    assert_eq!(up("Order orange nothing"), "Order orange nothing");
    assert_eq!(
        up("\"Lidl or Aldi\" or /a or b/"),
        "\"Lidl or Aldi\" OR /a or b/"
    );
    assert_eq!(up("/a\\/ or b/ or x"), "/a\\/ or b/ OR x");
    // a backslash escapes only a slash (like the search parser): `\\/` keeps the regex open
    assert_eq!(up("/a\\\\/ or b/ or x"), "/a\\\\/ or b/ OR x");
    assert_eq!(
        up("purpose:or or name:\"x and y\""),
        "purpose:or OR name:\"x and y\""
    );
    assert_eq!(
        up("name:/a or b/ and amount<0"),
        "name:/a or b/ AND amount<0"
    );
    assert_eq!(up("https://a.de or x"), "https://a.de OR x");
    assert_eq!(up("name:REWE OR name:EDEKA"), "name:REWE OR name:EDEKA");
}

#[test]
fn imports_lowercase_operators_as_working_rule() {
    let v = vault();
    let path = fake_db_with(
        false,
        "UPDATE categories SET rules = 'Stadtwerke or Rheinenergie' WHERE rowid = 2;",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let rules = v.list_rules().unwrap();
    let rule = rules.iter().find(|r| r.name == "Supermarkt").unwrap();
    assert_eq!(rule.pattern, "Stadtwerke OR Rheinenergie");
    assert!(rule.enabled);
}

/// Records every progress report; cancels after `cancel_after` of them.
struct Recorder {
    seen: std::sync::Mutex<Vec<MoneyMoneyDbImportProgress>>,
    cancel_after: Option<usize>,
}

impl MoneyMoneyImportObserver for Recorder {
    fn progress(&self, progress: MoneyMoneyDbImportProgress) -> bool {
        let mut seen = self.seen.lock().unwrap();
        seen.push(progress);
        self.cancel_after.is_none_or(|n| seen.len() < n)
    }
}

#[test]
fn import_reports_progress_and_can_be_cancelled() {
    let folder = temp("mm-progress");
    let bank = folder.join("Statements").join("Musterbank");
    std::fs::create_dir_all(&bank).unwrap();
    std::fs::create_dir_all(folder.join("Database")).unwrap();
    std::fs::rename(
        statements_db(),
        folder.join("Database").join("MoneyMoney.sqlite"),
    )
    .unwrap();
    std::fs::write(bank.join("Kontoauszug_2026_001.pdf"), pdf("A")).unwrap();
    let path = folder.to_string_lossy().to_string();
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();

    // cancelled in the middle: an error, and nothing at all is stored
    let stop = Arc::new(Recorder {
        seen: Default::default(),
        cancel_after: Some(4),
    });
    let r = v.import_moneymoney_database_with_progress(
        path.clone(),
        PW.into(),
        options_from(&p, true),
        stop.clone(),
    );
    assert!(matches!(r, Err(CoreError::InvalidInput { .. })));
    assert_eq!(stop.seen.lock().unwrap().len(), 4);
    assert!(v.list_accounts().unwrap().is_empty());
    assert!(v.list_bank_connections().unwrap().is_empty());
    assert!(docs(&v).is_empty());

    // a full run: from "reading" over every account to the end
    let all = Arc::new(Recorder {
        seen: Default::default(),
        cancel_after: None,
    });
    let r = v
        .import_moneymoney_database_with_progress(
            path,
            PW.into(),
            options_from(&p, false),
            all.clone(),
        )
        .unwrap();
    assert_eq!(r.documents_imported, 1);
    let seen = all.seen.lock().unwrap();
    let (first, last) = (seen.first().unwrap(), seen.last().unwrap());
    assert_eq!((first.account_index, first.account_count), (0, 0));
    let n = p.accounts.len() as u32;
    assert_eq!((last.account_index, last.account_count), (n + 1, n));
    assert_eq!(last.fraction, 1.0);
    assert_eq!(last.bookings_done, last.bookings_total);
    assert_eq!((last.documents_done, last.documents_total), (4, 4));
    assert!(last.account_name.is_empty());
    assert!(
        seen.windows(2)
            .all(|w| w[0].fraction <= w[1].fraction && w[0].account_index <= w[1].account_index)
    );
    assert!(seen.iter().any(|s| s.account_name == "Girokonto"));
    let _ = std::fs::remove_dir_all(folder);
}

/// The "already imported?" lookup runs once per document: it must use the
/// index on `source_url`, not scan the table (and with it every stored PDF).
#[test]
fn document_lookup_uses_the_source_index() {
    let v = vault();
    let db = v.db().unwrap();
    let plan = crate::test_support::query_plan(
        &db,
        crate::documents::DOCUMENT_EXISTS_SQL,
        ["moneymoney:1:abc"],
    );
    assert!(plan.contains("booking_documents_source"), "{plan}");
    assert!(!plan.contains("SCAN booking_documents"), "{plan}");
}

/// Issue #94: transfers between own imported accounts (matched by IBAN or a
/// MoneyMoney "Umbuchung" category) must not inflate income / expenses.
#[test]
fn transfers_between_own_accounts_are_neutral_in_kpis() {
    let kpis = |path: String| {
        let v = vault();
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
            .unwrap();
        let page = v.list_transactions(BookingFilter::default()).unwrap();
        (page.income_cents, page.expense_cents, page.total_count)
    };
    let base = kpis(fake_db());
    let extra = r#"
INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
  (5, 1, '0648489890', '20041111', 0, 'DE12 5001 0517 0648 4898 90', 'EUR', 'Tagesgeld', 'Max Mustermann', 0, 1, 5, 0, 1, '');
INSERT INTO categories (rowid, name, type, group_key, sort) VALUES (6, 'Umbuchung', 1, 7, 1);
INSERT INTO category_groups (rowid, name, group_key, sort) VALUES (7, 'Finanzen', 0, 3);
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (10, 1, 'DE12500105170648489890', 'COBADEFFXXX', -500.0, 'EUR', 1772712000, 0, '', 1, 'UEBERWEISUNG', 'Sparen', 'Max Mustermann', 0, 0, 10, 1),
  (11, 5, 'DE89370400440532013000', 'COBADEFFXXX', 500.0, 'EUR', 1772712000, 0, '', 1, 'GUTSCHRIFT', 'Sparen', 'Max Mustermann', 0, 0, 11, 1),
  (12, 1, '', '', -200.0, 'EUR', 1772798400, 0, '', 1, 'UEBERWEISUNG', 'Ausgleich Karte', 'comdirect', 0, 0, 12, 6),
  (13, 2, '', '', 200.0, 'EUR', 1772798400, 0, '', 1, 'GUTSCHRIFT', 'Ausgleich Karte', 'comdirect', 0, 0, 13, 6);
"#;
    let with = kpis(fake_db_with(false, extra));
    assert_eq!(with.2, base.2 + 4, "transfers are still listed");
    assert_eq!(
        (with.0, with.1),
        (base.0, base.1),
        "but don't count as income / expense"
    );
}

fn src_acc(id: i64, account: &str, bankcode: &str, iban: &str, currency: &str) -> SrcAccount {
    SrcAccount {
        id,
        account: account.into(),
        bankcode: bankcode.into(),
        iban: normalize_iban(iban),
        currency: currency.into(),
        ..Default::default()
    }
}

fn src_tx(id: i64, account: i64, cp: &str, cp_bank: &str, amount: f64, ts: i64) -> SrcTx {
    SrcTx {
        id,
        account_key: account,
        cp_account: cp.into(),
        cp_bankcode: cp_bank.into(),
        amount: Some(amount),
        ts: Some(ts),
        booked: true,
        ..Default::default()
    }
}

#[test]
fn own_accounts_are_found_by_account_number_and_bank_code() {
    // Issue #94: pre-SEPA bookings / cards / depots carry only Kto + BLZ
    let giro = src_acc(
        1,
        "0532013000",
        "37040044",
        "DE89 3704 0044 0532 0130 00",
        "EUR",
    );
    let tagesgeld = src_acc(2, "0098765432", "37040044", "", "EUR");
    let card = src_acc(3, "4711", "37040044", "", "EUR");
    let src = Source {
        accounts: vec![giro.clone(), tagesgeld.clone(), card.clone()],
        ..Default::default()
    };
    let own = |from: &SrcAccount, cp: &str, bank: &str| {
        src.own_counter_account(from, cp, bank).map(|a| a.id)
    };
    // Kto/BLZ against the BLZ/Kto inside the own German IBAN
    assert_eq!(own(&tagesgeld, "532013000", "37040044"), Some(1));
    // Kto without IBAN on the own side, leading zeros ignored
    assert_eq!(own(&giro, "98765432", "37040044"), Some(2));
    assert_eq!(own(&giro, "4711", ""), Some(3));
    // German IBAN pointing at an own account that only has Kto/BLZ
    let iban = "DE77370400440098765432";
    assert!(validate_iban(iban));
    assert_eq!(own(&giro, iban, ""), Some(2));
    // other bank code, foreign account, too short, itself: no match
    assert_eq!(own(&giro, "98765432", "10010010"), None);
    assert_eq!(own(&giro, "12345678", "37040044"), None);
    assert_eq!(own(&giro, "47", ""), None);
    assert_eq!(own(&giro, "532013000", "37040044"), None);
}

#[test]
fn own_transfers_get_the_own_iban_and_the_transfer_category() {
    let giro = src_acc(
        1,
        "0532013000",
        "37040044",
        "DE89 3704 0044 0532 0130 00",
        "EUR",
    );
    let tagesgeld = src_acc(2, "0098765432", "37040044", "", "EUR");
    let src = Source {
        accounts: vec![giro.clone(), tagesgeld.clone()],
        txs: vec![
            src_tx(1, 2, "532013000", "37040044", 100.0, 1_600_000_000),
            src_tx(2, 1, "98765432", "37040044", -100.0, 1_600_000_000),
            src_tx(3, 1, "12345", "10010010", -5.0, 1_600_000_000),
        ],
        ..Default::default()
    };
    let rows = src.rows_for(&tagesgeld).rows;
    assert_eq!(rows[0].iban, "DE89370400440532013000");
    assert_eq!(rows[0].category_parts, vec!["Umbuchungen".to_string()]);
    let rows = src.rows_for(&giro).rows;
    let to_tg = rows.iter().find(|r| r.amount_cents == -10_000).unwrap();
    assert_eq!(to_tg.iban, "", "own account without IBAN: no invented IBAN");
    assert_eq!(to_tg.category_parts, vec!["Umbuchungen".to_string()]);
    let other = rows.iter().find(|r| r.amount_cents == -500).unwrap();
    assert!(other.category_parts.is_empty());
}

#[test]
fn fallback_balance_counts_account_currency_from_the_initial_balance_date_on() {
    let acc = src_acc(1, "1", "", "", "EUR");
    let mut usd = src_tx(3, 1, "", "", -50.0, 1_700_000_000);
    usd.currency = "USD".into();
    let mut balances = HashMap::new();
    // initial balance 100,00 as of 2020-09-13 (1_600_000_000)
    balances.insert((1, "EUR".to_string()), (1_600_000_000, 100.0));
    let src = Source {
        accounts: vec![acc.clone()],
        txs: vec![
            src_tx(1, 1, "", "", 2500.0, 1_500_000_000), // before: part of the 100,00
            src_tx(2, 1, "", "", -20.0, 1_600_000_000),  // same day: counts
            usd,                                         // other currency: not summed
        ],
        balances,
        ..Default::default()
    };
    let r = src.rows_for(&acc);
    assert_eq!(r.rows.len(), 3, "all bookings are still imported");
    assert_eq!(r.balance_cents, 10_000 - 2_000);
}

#[test]
fn starter_wipe_on_import_soft_deletes_starter_categories() {
    let v = vault();
    let starter = v.seed_starter_categories().unwrap() as i64;
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let db = v.db().unwrap();
    let n = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(
        n("SELECT count(*) FROM categories WHERE deleted_ms IS NOT NULL"),
        starter
    );
    assert_eq!(n("SELECT count(*) FROM rules WHERE deleted_ms IS NULL"), 0);
    assert!(n("SELECT count(*) FROM rules WHERE deleted_ms IS NOT NULL") > 0);
    // the imported tree is live and stamped, with unique uuids
    assert_eq!(
        n("SELECT count(*) FROM categories WHERE deleted_ms IS NULL"),
        7
    );
    assert_eq!(
        n(
            "SELECT count(*) FROM categories WHERE deleted_ms IS NULL AND name_ms > 0 AND uuid IS NOT NULL"
        ),
        7
    );
    assert_eq!(
        n("SELECT count(DISTINCT uuid) FROM categories"),
        starter + 7
    );
}

/// A deleted booking or split with a category keeps the tree: replacing it
/// would clear the category before an import revives the account (#1992).
#[test]
fn categorised_deleted_bookings_keep_the_tree() {
    for split in [false, true] {
        let v = vault();
        v.seed_starter_categories().unwrap();
        {
            let db = v.db().unwrap();
            db.execute_batch(
                "INSERT INTO account_groups(id, name) VALUES (1, 'G');
                 INSERT INTO accounts(id, group_id, external_ref, name) VALUES (1, 1, 'x', 'X');
                 INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents)
                 VALUES (1, 1, 'e1', '2026-01-01', -5);",
            )
            .unwrap();
            let cat: i64 = db
                .query_row(
                    "SELECT id FROM categories WHERE name = 'Supermarkt'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            let sql = if split {
                "INSERT INTO transaction_splits(transaction_id, category_id, amount_cents, uuid, position)
                 VALUES (1, ?1, -5, 'split-1', 0)"
            } else {
                "UPDATE transactions SET category_id = ?1, category_source = 'manual' WHERE id = 1"
            };
            db.execute(sql, [cat]).unwrap();
        }
        v.set_account_archived(1, true).unwrap();
        v.delete_account(1).unwrap();
        let p = v
            .preview_moneymoney_database(fake_db(), PW.into(), None)
            .unwrap();
        assert!(!p.replaces_starter_categories, "split: {split}");
    }
}

/// A fresh import after deletion preserves starter categories and rules
/// even though the old account and its booking stay deleted (#1992).
#[test]
fn fresh_account_keeps_starter_categories_and_rules() {
    let v = vault();
    v.seed_starter_categories().unwrap();
    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    o.import_categories = false;
    v.import_moneymoney_database(fake_db(), PW.into(), o)
        .unwrap();
    let cafe = v
        .list_categories(None, None)
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Restaurants & Cafés")
        .unwrap()
        .id;
    let booking: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id FROM transactions WHERE counterparty = 'Bäckerei Schmidt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    v.set_transaction_category(booking, Some(cafe)).unwrap();
    let rules = v.list_rules().unwrap().len();
    for a in v.list_accounts().unwrap() {
        v.set_account_archived(a.id, true).unwrap();
        v.delete_account(a.id).unwrap();
    }

    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    assert!(!p.replaces_starter_categories);
    v.import_moneymoney_database(fake_db(), PW.into(), options_from(&p, false))
        .unwrap();
    let old_deleted: bool = v
        .db()
        .unwrap()
        .query_row(
            "SELECT deleted_ms IS NOT NULL FROM transactions WHERE id = ?1",
            [booking],
            |r| r.get(0),
        )
        .unwrap();
    assert!(old_deleted);
    assert!(
        v.list_categories(None, None)
            .unwrap()
            .iter()
            .any(|c| c.id == cafe)
    );
    assert!(v.list_rules().unwrap().len() >= rules, "starter rules stay");
}

#[test]
fn import_stamps_manual_category_and_note() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    {
        let db = v.db().unwrap();
        let n = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert!(
            n(
                "SELECT count(*) FROM transactions WHERE category_source = 'manual' AND category_ms > 0"
            ) > 0
        );
        assert_eq!(
            n(
                "SELECT count(*) FROM transactions WHERE category_source = 'manual' AND category_ms = 0"
            ),
            0
        );
        assert_eq!(
            n("SELECT count(*) FROM transactions WHERE note != '' AND note_ms = 0"),
            0
        );
        assert!(n("SELECT count(*) FROM transactions WHERE note != '' AND note_ms > 0") > 0);
        // pretend the bookings existed without category and note: the re-import enriches them
        db.execute("UPDATE transactions SET category_id = NULL, category_source = 'none', note = '', category_ms = 0, note_ms = 0", []).unwrap();
    }
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let db = v.db().unwrap();
    let n = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert!(
        n("SELECT count(*) FROM transactions WHERE category_source = 'manual' AND category_ms > 0")
            > 0
    );
    assert_eq!(
        n("SELECT count(*) FROM transactions WHERE category_source = 'manual' AND category_ms = 0"),
        0
    );
    assert!(n("SELECT count(*) FROM transactions WHERE note != '' AND note_ms > 0") > 0);
    assert_eq!(
        n("SELECT count(*) FROM transactions WHERE note != '' AND note_ms = 0"),
        0
    );
}

#[test]
fn reimport_creates_a_fresh_account_and_keeps_old_bookings_deleted() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    let old = account_by_name(&v, "Girokonto").id;
    v.set_account_archived(old, true).unwrap();
    v.delete_account(old).unwrap();
    change_db(&path, "DELETE FROM transactions WHERE rowid = 1");
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let giro = p.accounts.iter().find(|a| a.mm_id == 1).unwrap();
    assert!(giro.existing_account_id.is_none());
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let new = account_by_name(&v, "Girokonto").id;
    assert_ne!(old, new);
    let db = v.db().unwrap();
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM transactions WHERE account_id = ?1 AND deleted_ms IS NULL",
            [old],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    let restored: i64 = db
        .query_row(
            "SELECT count(*) FROM transactions WHERE account_id = ?1 AND purpose = 'Gehalt Januar'",
            [new],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(restored, 0);
}

#[test]
fn reimport_updates_source_text_and_requires_an_explicit_existing_account() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    change_db(
        &path,
        "UPDATE transactions SET unformatted_purpose = 'Einkauf korrigiert' WHERE rowid = 2",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let giro = p.accounts.iter().find(|a| a.mm_id == 1).unwrap();
    assert_eq!((giro.changed_booking_count, giro.new_booking_count), (1, 0));
    let mut opts = options_from(&p, false);
    opts.accounts
        .iter_mut()
        .find(|a| a.mm_id == 1)
        .unwrap()
        .target_account_id = None;
    assert!(
        v.import_moneymoney_database(path.clone(), PW.into(), opts)
            .is_err()
    );
    let account = giro.existing_account_id.unwrap();
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET note = 'Lokale Notiz'
         WHERE account_id = ?1 AND end_to_end_id = 'E2E-1'",
            [account],
        )
        .unwrap();
    let report = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(report.bookings_new, 0);
    let (purpose, note): (String, String) = v.db().unwrap().query_row(
        "SELECT purpose, note FROM transactions WHERE account_id = ?1 AND end_to_end_id = 'E2E-1'",
        [account], |r| Ok((r.get(0)?, r.get(1)?)),
    ).unwrap();
    assert!(purpose.contains("Einkauf korrigiert"));
    assert_eq!(note, "Lokale Notiz");
}

/// #2957: after a re-import the rules look at the bookings it brings and at those whose text the
/// source completed. A category and a tag the user removed stay removed.
#[test]
fn reimport_applies_rules_to_its_own_bookings_only() {
    let v = vault();
    let path = fake_db();
    let import = || {
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        v.import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
            .unwrap()
    };
    let category: i64 = {
        let db = v.db().unwrap();
        db.execute("INSERT INTO categories(name) VALUES ('Regel')", [])
            .unwrap();
        db.last_insert_rowid()
    };
    let tag = v.create_tag("Test".into(), "#808080".into()).unwrap().id;
    v.save_rule(crate::models::Rule {
        id: 0,
        name: "Schmidt".into(),
        category_id: category,
        field: crate::models::RuleField::Any,
        match_kind: MatchKind::Keyword,
        pattern: "Schmidt".into(),
        case_sensitive: false,
        min_amount_cents: None,
        max_amount_cents: None,
        account_ids: vec![],
        priority: 0,
        enabled: true,
        match_count: 0,
        tag_ids: vec![tag],
    })
    .unwrap();
    let state = |name: &str| -> (i64, Option<i64>, i64) {
        v.db()
            .unwrap()
            .query_row(
                "SELECT id, category_id, (SELECT count(*) FROM transaction_tags g WHERE g.transaction_id = t.id)
                   FROM transactions t WHERE counterparty = ?1 AND deleted_ms IS NULL",
                [name],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    };
    import();
    let (bakery, by_rule, tags) = state("Bäckerei Schmidt");
    assert_eq!((by_rule, tags), (Some(category), 1));
    v.set_transaction_category(bakery, None).unwrap();
    v.set_booking_tags(bakery, vec![]).unwrap();
    v.create_manual_loan(crate::loans::LoanSetup {
        name: "Kredit".into(),
        original_cents: None,
        anchor_date: "2020-01-01".into(),
        anchor_balance_cents: 1_000_00,
        interest_rate_ppm: Some(0),
        match_expr: "Zwei Brötchen".into(),
    })
    .unwrap();

    change_db(
        &path,
        "UPDATE transactions SET unformatted_purpose = 'Zwei Brötchen' WHERE rowid = 3;
         UPDATE transactions SET unformatted_purpose = 'Dividende Schmidt' WHERE rowid = 9;
         INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key)
         VALUES (20, 1, '', '', -5.0, 'EUR', 1773057600, 0, 1, 'KARTENZAHLUNG', 'Kaffee', 'Café Schmidt', 0, 0, 20, 1);",
    );
    let again = import();
    assert_eq!((again.bookings_new, again.bookings_enriched), (1, 2));
    assert_eq!(state("Bäckerei Schmidt"), (bakery, None, 0));
    // the loans' expressions still look at its new text
    let links = v.list_loan_links().unwrap();
    let linked: Vec<i64> = links.iter().map(|l| l.transaction_id).collect();
    assert_eq!(linked, [bakery]);
    for name in ["Café Schmidt", "Muster Inc"] {
        let (_, by_rule, tags) = state(name);
        assert_eq!((by_rule, tags), (Some(category), 1), "{name}");
    }
}

#[test]
fn reimport_after_upgrade_keeps_locally_edited_text_and_does_not_duplicate() {
    for legacy in [true, false] {
        let v = vault();
        let path = fake_db();
        let preview = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        v.import_moneymoney_database(path.clone(), PW.into(), options_from(&preview, false))
            .unwrap();
        let giro = account_by_name(&v, "Girokonto").id;
        let booking: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT id FROM transactions WHERE account_id = ?1 AND end_to_end_id = 'E2E-1'",
                [giro],
                |r| r.get(0),
            )
            .unwrap();
        if legacy {
            // The same vault before this change had no stored source associations.
            v.db()
                .unwrap()
                .execute("DELETE FROM settings WHERE key LIKE 'mm_db_booking:%'", [])
                .unwrap();
        }
        v.update_transaction_text(booking, "REWE Markt".into(), "Lokal bearbeitet".into())
            .unwrap();
        change_db(
            &path,
            "UPDATE transactions SET unformatted_purpose = 'Korrektur aus der Quelle' WHERE rowid = 2",
        );
        let preview = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        let target = preview.accounts.iter().find(|a| a.mm_id == 1).unwrap();
        assert_eq!(
            (target.changed_booking_count, target.new_booking_count),
            (0, 0),
            "legacy={legacy}"
        );
        let report = v
            .import_moneymoney_database(path, PW.into(), options_from(&preview, false))
            .unwrap();
        assert_eq!(report.bookings_new, 0, "legacy={legacy}");
        let rows: Vec<_> = bookings(&v, giro)
            .into_iter()
            .filter(|b| b.id == booking)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].purpose, "Lokal bearbeitet");
    }
}

#[test]
fn reimport_separates_bookings_with_colliding_old_source_hashes() {
    let v = vault();
    let path = fake_db_with(
        false,
        "
        UPDATE accounts SET bankcode='12345678', account='0000000', iban='' WHERE rowid=1;
        DELETE FROM transactions WHERE local_account_key=1;
        INSERT INTO transactions(rowid, local_account_key, amount, currency, timestamp,
                                 booked, unformatted_purpose, name) VALUES
          (4405, 1, 1, 'EUR', 1700004405, 1, 'Alpha', 'Synthetic'),
          (67546, 1, 1, 'EUR', 1700067546, 1, 'Beta', 'Synthetic');",
    );
    import_with(&v, &path, |_| {});
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0);
    let account = account_by_name(&v, "Girokonto");
    let mut purposes: Vec<_> = bookings(&v, account.id)
        .into_iter()
        .map(|b| b.purpose)
        .collect();
    purposes.sort();
    assert_eq!(purposes, vec!["Alpha", "Beta"]);
}

#[test]
fn account_check_uses_source_link_for_an_edited_booking_without_counterparty() {
    let v = vault();
    let path = fake_db_with(
        false,
        "
        UPDATE transactions SET name='', account='', bankcode='', eref='', mref='', cred=''
        WHERE rowid=3;",
    );
    import_with(&v, &path, |_| {});
    let account = account_by_name(&v, "Girokonto");
    let b = one_booking(&v, account.id, -1230);
    v.update_transaction_text(b.id, String::new(), "Lokal bearbeitet".into())
        .unwrap();
    change_db(
        &path,
        "UPDATE transactions SET unformatted_purpose='Neu' WHERE rowid=3",
    );
    let r = import_with(&v, &path, |_| {});
    let check = r
        .account_checks
        .iter()
        .find(|c| c.account_id == account.id)
        .unwrap();
    assert_eq!(r.bookings_new, 0);
    assert_eq!(check.found_bookings, check.mm_bookings);
    assert!(check.ok);
    assert_eq!(
        one_booking(&v, account.id, -1230).purpose,
        "Lokal bearbeitet"
    );
}

#[test]
fn account_checks_confirm_a_complete_import() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.account_checks.len(), 4);
    for c in &r.account_checks {
        assert!(c.ok, "{c:?}");
        assert_eq!(c.found_bookings, c.mm_bookings, "{c:?}");
        assert_eq!((c.deleted_bookings, c.other_bookings), (0, 0), "{c:?}");
        assert_eq!(c.girocrab_balance_cents, c.mm_balance_cents, "{c:?}");
    }
    let giro = r
        .account_checks
        .iter()
        .find(|c| c.name == "Girokonto")
        .unwrap();
    assert_eq!(giro.mm_bookings, 4);
    let total: u32 = r.account_checks.iter().map(|c| c.mm_bookings).sum();
    assert_eq!(total, r.bookings_new);

    // a booking deleted in GiroCrab stays deleted – and still counts as there
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET deleted_ms = 1 WHERE id = (SELECT min(id) FROM transactions WHERE account_id = ?1)",
            [giro.account_id],
        )
        .unwrap();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let giro = r
        .account_checks
        .iter()
        .find(|c| c.name == "Girokonto")
        .unwrap();
    assert!(giro.ok, "{giro:?}");
    assert_eq!((giro.found_bookings, giro.deleted_bookings), (3, 1));
}

#[test]
fn account_check_flags_missing_bookings_and_a_wrong_balance() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    let giro = r
        .account_checks
        .iter()
        .find(|c| c.name == "Girokonto")
        .unwrap()
        .clone();
    // something went wrong behind the import's back: a booking vanished,
    // the balance is off
    {
        let db = v.db().unwrap();
        db.execute(
            "DELETE FROM transactions WHERE id = (SELECT min(id) FROM transactions WHERE account_id = ?1)",
            [giro.account_id],
        )
        .unwrap();
        db.execute(
            "UPDATE accounts SET balance_cents = balance_cents + 1 WHERE id = ?1",
            [giro.account_id],
        )
        .unwrap();
    }
    let src = read_source(&path, &SecretString::new(PW.into())).unwrap();
    let a = src.accounts.iter().find(|a| a.id == giro.mm_id).unwrap();
    let db = v.db().unwrap();
    let c = check_account(
        &db,
        a,
        "Girokonto",
        giro.account_id,
        &src.rows_for(a),
        &[],
        &[],
        false,
    )
    .unwrap();
    assert!(!c.ok);
    assert_eq!((c.mm_bookings, c.found_bookings), (4, 3));
    assert_eq!(c.girocrab_balance_cents, c.mm_balance_cents + 1);
    // a bank-synced account keeps the bank's balance: only the bookings count
    let c = check_account(
        &db,
        a,
        "Girokonto",
        giro.account_id,
        &src.rows_for(a),
        &[],
        &[],
        true,
    )
    .unwrap();
    assert!(!c.ok, "a missing booking is still flagged");
}

#[test]
fn banks_without_own_connector_are_set_up_through_enable_banking() {
    let v = vault();
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage)
           VALUES (30, 'DE', '50024024', 'c24-login', '', 'GEHEIM-30', 'C24 Bank', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
           VALUES (30, 30, '1234567890', '50024024', 0, 'DE02 5002 4024 1234 5678 90', 'EUR', 'C24 Smartkonto', 'Max Mustermann', 0, 0, 30, 0, 0, 'GEHEIM'),
                  (31, 30, '0987654321', '50024024', 0, '', 'EUR', 'C24 Pocket', 'Max Mustermann', 0, 0, 31, 0, 0, 'GEHEIM');",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let c24 = p.banks.iter().find(|b| b.mm_id == 30).unwrap();
    assert_eq!(c24.connector, None);
    assert_eq!(c24.connection_options.len(), 1);
    let eb = eb_option(&p, 30).expect("C24 is in the PSD2 catalogue");
    let psd2 = eb.psd2_bank.clone().unwrap();
    assert_eq!((psd2.aspsp.as_str(), psd2.country.as_str()), ("C24", "DE"));
    assert_eq!(eb.key, "enablebanking:DE:C24");
    // the Sparkasse stays unsupported: neither FinTS-known here nor PSD2
    let spk = p.banks.iter().find(|b| b.mm_id == 3).unwrap();
    assert!(spk.connection_options.is_empty());

    let mut o = options_from(&p, true);
    o.bank_choices = vec![MoneyMoneyDbBankChoice {
        mm_bank_id: 30,
        connection: Some(eb),
    }];
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), o.clone())
        .unwrap();
    assert_eq!(r.psd2_connections.len(), 1);
    let pc = &r.psd2_connections[0];
    assert!(pc.created);
    assert_eq!(pc.bank_name, "C24 Bank");
    let mut names: Vec<&str> = pc.accounts.iter().map(|a| a.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["C24 Pocket", "C24 Smartkonto"]);
    assert!(
        pc.accounts
            .iter()
            .any(|a| a.iban.replace(' ', "") == "DE02500240241234567890")
    );
    let conn = v
        .list_bank_connections()
        .unwrap()
        .into_iter()
        .find(|c| c.id == pc.connection_id)
        .unwrap();
    assert_eq!(conn.connector, ConnectorKind::EnableBanking);
    // Sparkasse: no choice → still skipped, by name
    assert_eq!(r.banks_skipped_unsupported, 1);
    assert_eq!(r.banks_skipped_names.len(), 1);
    assert!(
        !r.psd2_connections
            .iter()
            .any(|p| r.banks_skipped_names.contains(&p.bank_name))
    );

    // second run: the same connection, nothing new
    confirm_targets(&v, &path, &mut o);
    let r = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert_eq!(r.psd2_connections.len(), 1);
    assert!(!r.psd2_connections[0].created);
    assert_eq!(r.psd2_connections[0].connection_id, pc.connection_id);
    let eb = v
        .list_bank_connections()
        .unwrap()
        .into_iter()
        .filter(|c| c.connector == ConnectorKind::EnableBanking)
        .count();
    assert_eq!(eb, 1);
}

#[test]
fn dab_import_does_not_link_by_local_access_label() {
    let v = vault();
    // Simulate a live DAB login from a shared vault, including before activation.
    let id = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name)
             VALUES ('dab', 'DAB', 'shared-label')",
            [],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, name)
             VALUES (90, 'DE', '', 'shared-label', 'DAB BNP Paribas');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban,
                               currency, name, owner, kind, type, sort, initial_balance, group_key)
             VALUES (90, 90, '9876543210', '', 0, '', 'EUR', 'DAB import', 'Sample', 0, 0, 90, 12.34, 0);",
    );
    let preview = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let bank = preview.banks.iter().find(|b| b.mm_id == 90).unwrap();
    assert!(
        bank.connection_options
            .iter()
            .all(|o| o.connector != ConnectorKind::Dab)
    );
    let mut options = options_from(&preview, true);
    options.accounts.retain(|a| a.mm_id == 90);
    // Even an explicit stale DAB option must not attach an account by label.
    options.bank_choices = vec![MoneyMoneyDbBankChoice {
        mm_bank_id: 90,
        connection: Some(MoneyMoneyDbConnectionOption::direct(
            ConnectorKind::Dab,
            "dab".into(),
        )),
    }];
    let result = v
        .import_moneymoney_database(path, PW.into(), options)
        .unwrap();
    assert_eq!(result.connections_created, 0);
    assert_eq!(result.connections_existing, 0);
    let imported = account_by_name(&v, "DAB import");
    assert_eq!(imported.connection_id, None);
    assert_eq!(v.list_bank_connections().unwrap()[0].id, id);

    // A subsequently authenticated, differently labelled access can adopt
    // the imported product by its exact bank, number, kind and currency.
    let (actual_login, incarnation) = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name)
             VALUES ('dab', 'DAB', 'actual-label')",
            [],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        (
            id,
            db.query_row(
                "SELECT created_ms FROM bank_connections WHERE id=?1",
                [id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap(),
        )
    };
    crate::connectors::store_dab_fetch(
        &v,
        actual_login,
        incarnation,
        crate::connectors::FetchResult {
            bank_name: Some("DAB BNP Paribas".into()),
            single_account: true,
            accounts: vec![crate::connectors::RemoteAccount {
                external_ref: "cash:9876543210".into(),
                name: "DAB Verrechnungskonto".into(),
                owner: String::new(),
                iban: String::new(),
                account_number: "9876543210".into(),
                currency: "EUR".into(),
                kind: AccountKind::Checking,
                balance_cents: 1500,
                balance_date: "2026-02-03".into(),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        account_by_id(&v, imported.id).connection_id,
        Some(actual_login)
    );
    assert_eq!(v.list_accounts().unwrap().len(), 1);
}

#[test]
fn psd2_choice_without_create_connections_does_nothing() {
    let v = vault();
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage)
           VALUES (30, 'DE', '50024024', 'c24-login', '', 'GEHEIM-30', 'C24 Bank', 'SYS', 'LS');",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    o.bank_choices = vec![MoneyMoneyDbBankChoice {
        mm_bank_id: 30,
        connection: eb_option(&p, 30),
    }];
    let r = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert!(r.psd2_connections.is_empty());
    assert!(v.list_bank_connections().unwrap().is_empty());
}

/// MoneyMoney's pseudo code for the Miles & More card logins (#1017): Deutsche
/// Bank (current cards, 50: main and partner card) and DKB (the issuer before
/// 10/2025, 51), plus both renamed (52: Deutsche Bank, 53: DKB).
const MILES_AND_MORE: &str = "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
   (50, 'DE', 'Miles & More Credit Card', 'db-id', '', 'X', 'Deutsche Bank', 'SYS', 'LS'),
   (51, 'DE', 'Miles & More Credit Card', 'dkb-login', '', 'X', 'DKB', 'SYS', 'LS'),
   (52, 'DE', 'Miles & More Credit Card', 'db-id-2', '', 'X', 'Lufthansa-Karte', 'SYS', 'LS'),
   (53, 'DE', 'miles & more credit card', 'dkb-login-2', '', 'X', 'Alte Meilenkarte', 'SYS', 'LS');
 INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
   (50, 50, '5232 XXXX XXXX 1234', '', 0, '', 'EUR', 'Miles & More Blue Credit Card', 'Max', 0, 0, 50, 0, 0, 'X'),
   (54, 50, '5232 XXXX XXXX 5678', '', 0, '', 'EUR', 'Partnerkarte', 'Erika', 0, 0, 54, 0, 0, 'X'),
   (51, 51, '4711', '12030000', 0, '', 'EUR', 'Miles & More Gold', 'Max', 0, 0, 51, 0, 0, 'X'),
   (52, 52, '9876', '', 0, '', 'EUR', 'Meilen', 'Max', 0, 0, 52, 0, 0, 'X'),
   (53, 53, '4712', '12030000', 0, '', 'EUR', 'Meilen alt', 'Max', 0, 0, 53, 0, 0, 'X');";

#[test]
fn miles_and_more_pseudo_code_maps_to_the_deutsche_bank_card_login() {
    let v = vault();
    let path = fake_db_with(false, MILES_AND_MORE);
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let bank = |id: i64| p.banks.iter().find(|b| b.mm_id == id).unwrap();
    let account = |id: i64| p.accounts.iter().find(|a| a.mm_id == id).unwrap();
    // also renamed: no card carries DKB's bank code
    for id in [50, 52] {
        assert_eq!(bank(id).bank_code, "50070439", "{id}");
        assert_eq!(bank(id).connector, Some(ConnectorKind::FinTsGeneric));
        // FinTS only: not the bank's current-account login in the PSD2 catalogue
        let keys: Vec<_> = bank(id)
            .connection_options
            .iter()
            .map(|o| o.key.as_str())
            .collect();
        assert_eq!(keys, ["fints:50070439"], "{id}");
    }
    // a card by its login (pseudo or the cards' own bank code), whatever its name
    for id in [50, 54, 52, 51, 53] {
        assert_eq!(account(id).suggested_kind, AccountKind::CreditCard, "{id}");
    }
    // the old DKB cards are never sent to the Deutsche Bank login: by the
    // login's name, or by the bank code of its cards
    for id in [51, 53] {
        assert_eq!(bank(id).connector, None, "{id}");
        assert!(!bank(id).bank_code.contains("50070439"), "{id}");
        // nor to DKB's current-account login in the PSD2 catalogue
        assert!(bank(id).connection_options.is_empty(), "{id}");
    }

    v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
        .unwrap();
    let logins = v.list_bank_connections().unwrap();
    let card_login = logins.iter().find(|c| c.login_name == "db-id").unwrap();
    assert_eq!(card_login.connector, ConnectorKind::FinTsGeneric);
    assert_eq!(card_login.bank_code, "50070439");
    // not "Deutsche Bank", like the current-account login
    assert_eq!(
        card_login.display_name,
        "Miles & More Kreditkarte (Deutsche Bank)"
    );
    for name in ["Miles & More Blue Credit Card", "Partnerkarte"] {
        let card = account_by_name(&v, name);
        assert_eq!(card.connection_id, Some(card_login.id), "{name}");
        assert_eq!(card.kind, AccountKind::CreditCard);
    }
    for name in ["Miles & More Gold", "Meilen alt"] {
        assert_eq!(account_by_name(&v, name).connection_id, None, "{name}");
    }

    // first sync: each card by its number, though two hang on the login; a
    // new card fetched in between does not inherit the partner card (#1030)
    let fetched = ["5232123456781234", "5232123456789999", "5232123456785678"];
    let (main, partner) = (
        account_by_name(&v, "Miles & More Blue Credit Card").id,
        account_by_name(&v, "Partnerkarte").id,
    );
    let db = v.db().unwrap();
    let take = |ext: &str, number: &str| {
        adopt_account(
            &db,
            card_login.id,
            ext,
            "",
            number,
            "EUR",
            AccountKind::CreditCard,
            &fetched,
        )
        .unwrap()
    };
    assert_eq!(take("card-a", fetched[0]), Some(main));
    assert_eq!(take("card-c", fetched[1]), None);
    assert_eq!(take("card-b", fetched[2]), Some(partner));
}

#[test]
fn same_card_number_needs_the_same_digits_or_a_masked_side() {
    assert!(same_card_number("5232 1234 5678 1234", "5232123456781234"));
    assert!(same_card_number("5232 XXXX XXXX 1234", "5232123456781234"));
    assert!(same_card_number("1234", "5232123456781234"));
    // masked differently, same length
    assert!(same_card_number("5232 12XX XXXX 1234", "52XXXXXX56781234"));
    // two complete numbers ending alike are two cards, also of other lengths
    assert!(!same_card_number("5232123456781234", "4111123456781234"));
    assert!(!same_card_number("371234567891234", "5232123456781234"));
    assert!(!same_card_number("", "5232123456781234"));
    assert!(!same_card_number("123", "123"));
    // masked at the end: the last four are not shown
    assert!(!same_card_number("5232 12XX XXXX XXXX", "5232123456783212"));
    assert!(!same_card_number("5232 XXXX XXXX XX34", "4111111111113234"));
}

#[test]
fn preview_prefers_the_synced_card_with_the_complete_number() {
    let v = vault();
    let synced = {
        let db = v.db().unwrap();
        let (login, _) = Vault::add_bank_connection_keyed(
            &db,
            ConnectorKind::FinTsGeneric,
            "fints:50070439",
            Some("50070439"),
            "Miles & More Kreditkarte (Deutsche Bank)".into(),
            "db-id".into(),
        )
        .unwrap();
        let gid = Vault::ensure_group(&db, "Karten", "creditcard", 1).unwrap();
        let card = |name: &str, number: &str| -> i64 {
            db.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
                 VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', 'credit_card')",
                params![login, gid, name, number],
            )
            .unwrap();
            db.last_insert_rowid()
        };
        card("Maskiert", "**** **** **** 1234");
        card("Voll", "5232123456781234")
    };
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
           (50, 'DE', 'Miles & More Credit Card', 'db-id', '', 'X', 'Deutsche Bank', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) VALUES
           (50, 50, '5232123456781234', '', 0, '', 'EUR', 'Miles & More Blue Credit Card', 'Max', 0, 0, 50, 0, 0, 'X');",
    );
    let p = v
        .preview_moneymoney_database(path, PW.into(), None)
        .unwrap();
    let card = p.accounts.iter().find(|a| a.mm_id == 50).unwrap();
    // the masked one ends alike, the complete number decides
    assert_eq!(card.existing_account_id, Some(synced));
}

#[test]
fn card_number_ties_are_never_guessed() {
    let candidates = [
        (1, "**** 1234"),
        (2, "XXXX XXXX XXXX 1234"),
        (3, "5232000000009999"),
    ];
    let pick = |number: &str| card_by_number(candidates.iter().copied(), number);
    assert_eq!(pick("5232000000001234"), CardMatch::Tie);
    assert_eq!(pick("5232000000009999"), CardMatch::One(3));
    assert_eq!(pick("5232000000005555"), CardMatch::None);
}

#[test]
fn card_synced_before_the_import_is_found_by_its_number() {
    let v = vault();
    let (login, synced) = {
        let db = v.db().unwrap();
        let (login, _) = Vault::add_bank_connection_keyed(
            &db,
            ConnectorKind::FinTsGeneric,
            "fints:50070439",
            Some("50070439"),
            "Miles & More Kreditkarte (Deutsche Bank)".into(),
            "db-id".into(),
        )
        .unwrap();
        let gid = Vault::ensure_group(&db, "Karten", "creditcard", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
             VALUES (?1, ?2, 'fints-card', 'Meine Karte', '5232123456781234', 'EUR', 'credit_card')",
            params![login, gid],
        )
        .unwrap();
        (login, db.last_insert_rowid())
    };
    let p = v
        .preview_moneymoney_database(fake_db_with(false, MILES_AND_MORE), PW.into(), None)
        .unwrap();
    let account = |id: i64| p.accounts.iter().find(|a| a.mm_id == id).unwrap();
    assert_eq!(
        p.banks
            .iter()
            .find(|b| b.mm_id == 50)
            .unwrap()
            .existing_connection_id,
        Some(login)
    );
    assert_eq!(account(50).existing_account_id, Some(synced));
    // the partner card is not synced yet
    assert_eq!(account(54).existing_account_id, None);
}

#[test]
fn connection_priority_fints_then_own_api_then_enable_banking() {
    let v = vault();
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
           (40, 'DE', '12030000', 'hb-login', '', 'X', 'Hanseatic Bank', 'SYS', 'LS'),
           (41, 'DE', '50024024', 'c24-login', '', 'X', 'C24 Bank', 'SYS', 'LS'),
           (42, 'DE', '', 'pp-login', '', 'X', 'PayPal', 'SYS', 'LS');",
    );
    let p = v
        .preview_moneymoney_database(path, PW.into(), None)
        .unwrap();
    let bank = |id: i64| p.banks.iter().find(|b| b.mm_id == id).unwrap();
    // 1. FinTS wins: the bank code is FinTS-known, although the name is in
    //    the PSD2 catalogue too
    assert_eq!(bank(40).connector, Some(ConnectorKind::FinTsGeneric));
    let vias: Vec<_> = bank(40).connection_options.iter().map(|o| o.via).collect();
    assert_eq!(
        vias,
        [
            MoneyMoneyDbConnectionVia::FinTs,
            MoneyMoneyDbConnectionVia::EnableBanking
        ]
    );
    // 2. own API: comdirect (no FinTS entry on purpose), PayPal
    assert_eq!(bank(1).connector, Some(ConnectorKind::Comdirect));
    assert_eq!(bank(42).connector, Some(ConnectorKind::PayPal));
    assert_eq!(
        bank(42).connection_options[0].via,
        MoneyMoneyDbConnectionVia::OwnApi
    );
    // 3. Enable Banking only without either
    assert_eq!(bank(41).connector, None);
    assert_eq!(
        eb_option(&p, 41).and_then(|o| o.psd2_bank).map(|b| b.aspsp),
        Some("C24".to_string())
    );
}

#[test]
fn a_bank_can_be_switched_to_enable_banking_or_left_out() {
    let v = vault();
    // Hanseatic Bank: FinTS-known code, but also in the PSD2 catalogue
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
           (40, 'DE', '12030000', 'hb-login', '', 'X', 'Hanseatic Bank', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
           VALUES (40, 40, '1234567890', '12030000', 0, 'DE02 1203 0000 1234 5678 90', 'EUR', 'Hanseatic Giro', 'Max', 0, 0, 40, 0, 0, 'X');",
    );
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, true);
    o.bank_choices = vec![
        // FinTS bank → Enable Banking instead
        MoneyMoneyDbBankChoice {
            mm_bank_id: 40,
            connection: eb_option(&p, 40),
        },
        // comdirect → not connected at all
        MoneyMoneyDbBankChoice {
            mm_bank_id: 1,
            connection: None,
        },
    ];
    let r = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    let conns = v.list_bank_connections().unwrap();
    assert!(
        conns
            .iter()
            .all(|c| c.connector != ConnectorKind::Comdirect)
    );
    assert!(conns.iter().all(
        |c| c.connector != ConnectorKind::FinTsGeneric || !c.display_name.contains("Hanseatic")
    ));
    assert_eq!(r.psd2_connections.len(), 1);
    assert_eq!(r.psd2_connections[0].bank_name, "Hanseatic Bank");
    assert_eq!(r.psd2_connections[0].accounts.len(), 1);
    // the comdirect accounts are still imported, just without a login
    assert!(
        r.account_checks
            .iter()
            .any(|c| c.name == "Girokonto" && c.ok)
    );
}

/// #201: a database locked by a running MoneyMoney is reported as such –
/// quickly and not as a wrong password – and reads fine once released.
#[test]
fn database_locked_by_running_moneymoney_is_not_a_wrong_password() {
    let path = fake_db();
    let v = vault();
    let holder = Connection::open(&path).unwrap();
    holder
        .execute_batch(&format!("PRAGMA key = '{}';", PW.replace('\'', "''")))
        .unwrap();
    holder
        .execute_batch(
            "PRAGMA locking_mode = EXCLUSIVE; BEGIN; UPDATE accounts SET sort = sort; COMMIT;",
        )
        .unwrap();
    let started = std::time::Instant::now();
    let err = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap_err();
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
    assert!(matches!(err, CoreError::Authentication { .. }));
    let msg = err.to_string();
    assert!(msg.contains("geöffnet und gesperrt"), "{msg}");
    assert!(!msg.contains("Falsches Passwort"), "{msg}");
    drop(holder);
    let p = v
        .preview_moneymoney_database(path, PW.into(), None)
        .unwrap();
    assert_eq!(p.accounts.len(), 4);
}

/// Issue #94: MoneyMoney keeps closed accounts with the same IBAN; they must
/// not all be merged into the one vault account that has this IBAN. Which one is
/// it, the order in MoneyMoney does not decide: both wait for a choice (#1993).
#[test]
fn accounts_sharing_an_iban_are_merged_into_different_vault_accounts() {
    let v = vault();
    let existing = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Girokonten", "building.columns", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency, kind, balance_cents)
             VALUES (NULL, ?1, 'abc-123', 'Mein Giro', 'DE89370400440532013000', 'EUR', 'checking', 0)",
            params![gid],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let path = temp("dup-iban.db").to_string_lossy().to_string();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute_batch(
        "INSERT INTO accounts (rowid, account, bankcode, iban, currency, name, kind, type, sort) VALUES
           (1, '0532013000', '20041111', 'DE89 3704 0044 0532 0130 00', 'EUR', 'Sparbrief alt', 0, 0, 1),
           (2, '0532013000', '20041111', 'DE89 3704 0044 0532 0130 00', 'EUR', 'Sparbrief neu', 0, 0, 2);",
    )
    .unwrap();
    drop(conn);
    let p = v
        .preview_moneymoney_database(path, String::new(), None)
        .unwrap();
    let ids: Vec<(Option<i64>, bool)> = p
        .accounts
        .iter()
        .map(|a| (a.existing_account_id, a.target_needs_choice))
        .collect();
    assert_eq!(ids, vec![(None, true), (None, true)]);
    // both may still be pointed at it by hand
    assert!(v.list_accounts().unwrap().iter().any(|a| a.id == existing));
}

const WALLET_IBAN: &str = "DE89370400440532013000";

/// A database with a EUR and a USD wallet sharing one IBAN (#1993), in this order unless
/// `usd_first`: four bookings in euro, one in dollars.
fn wallets_db(usd_first: bool) -> String {
    let path = temp("wallets.db").to_string_lossy().to_string();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let (eur, usd) = if usd_first { (2, 1) } else { (1, 2) };
    conn.execute_batch(&format!(
        "INSERT INTO accounts (rowid, account, bankcode, iban, currency, name, kind, type, sort) VALUES
           (1, '', '', '{WALLET_IBAN}', 'EUR', 'Wallet EUR', 0, 0, {eur}),
           (2, '', '', '{WALLET_IBAN}', 'USD', 'Wallet USD', 0, 0, {usd});
         INSERT INTO transactions (rowid, local_account_key, amount, currency, timestamp, booked, unformatted_purpose, name, splitted, split_key) VALUES
           (1, 1, -1.0, 'EUR', 1772712000, 1, 'Eins', 'Laden', 0, 1),
           (2, 1, -2.0, 'EUR', 1772798400, 1, 'Zwei', 'Laden', 0, 2),
           (3, 1, -3.0, 'EUR', 1772884800, 1, 'Drei', 'Laden', 0, 3),
           (4, 1, -4.0, 'EUR', 1772971200, 1, 'Vier', 'Laden', 0, 4),
           (5, 2, 5.0, 'USD', 1772712000, 1, 'Fünf', 'Store', 0, 5);"
    ))
    .unwrap();
    path
}

/// A vault account with the wallets' IBAN that the import does not own; `""` = no currency.
fn wallet(v: &Vault, name: &str, currency: &str, connected: bool) -> i64 {
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Girokonten", "building.columns", 1).unwrap();
    let login = connected.then(|| {
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name) VALUES ('fints', 'Bank', ?1)",
            [name],
        )
        .unwrap();
        db.last_insert_rowid()
    });
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency, kind, balance_cents)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'checking', 0)",
        params![login, gid, format!("bank:{name}"), name, WALLET_IBAN, currency],
    )
    .unwrap();
    db.last_insert_rowid()
}

/// The preview's (suggested target, needs a choice) of the EUR and the USD wallet.
fn wallet_targets(v: &Vault, path: &str) -> [(Option<i64>, bool); 2] {
    let p = v
        .preview_moneymoney_database(path.into(), String::new(), None)
        .unwrap();
    let of = |name: &str| {
        let a = p.accounts.iter().find(|a| a.name == name).unwrap();
        (a.existing_account_id, a.target_needs_choice)
    };
    [of("Wallet EUR"), of("Wallet USD")]
}

fn booking_currencies(v: &Vault, account: i64) -> Vec<String> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare("SELECT currency FROM transactions WHERE account_id = ?1 AND deleted_ms IS NULL")
        .unwrap();
    st.query_map([account], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn wallets_sharing_an_iban_get_the_history_of_their_currency() {
    // #1993: neither MoneyMoney's order nor the order the wallets were set up here decides
    for usd_first in [false, true] {
        for usd_created_first in [true, false] {
            let v = vault();
            let (eur, usd) = if usd_created_first {
                let usd = wallet(&v, "Dollar", "USD", false);
                (wallet(&v, "Euro", "EUR", false), usd)
            } else {
                let eur = wallet(&v, "Euro", "EUR", false);
                (eur, wallet(&v, "Dollar", "USD", false))
            };
            let path = wallets_db(usd_first);
            let case = format!("usd first: {usd_first}, created first: {usd_created_first}");
            assert_eq!(
                wallet_targets(&v, &path),
                [(Some(eur), false), (Some(usd), false)],
                "{case}"
            );
            let p = v
                .preview_moneymoney_database(path.clone(), String::new(), None)
                .unwrap();
            let r = v
                .import_moneymoney_database(path, String::new(), options_from(&p, false))
                .unwrap();
            assert_eq!((r.accounts_merged, r.accounts_created), (2, 0), "{case}");
            assert_eq!(booking_currencies(&v, eur), vec!["EUR"; 4], "{case}");
            assert_eq!(booking_currencies(&v, usd), vec!["USD"], "{case}");
        }
    }
}

#[test]
fn a_wallet_in_another_currency_is_never_the_target() {
    let v = vault();
    let usd = wallet(&v, "Dollar", "USD", false);
    // one the import owns: it would take MoneyMoney's balance
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET external_ref = 'moneymoney-db:77:abcd', balance_cents = 777 WHERE id = ?1",
            [usd],
        )
        .unwrap();
    let path = wallets_db(false);
    assert_eq!(
        wallet_targets(&v, &path),
        [(None, false), (Some(usd), false)]
    );
    // chosen anyway (by an API caller): refused before a booking or the balance is written
    let p = v
        .preview_moneymoney_database(path.clone(), String::new(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    for c in &mut o.accounts {
        c.target_account_id = Some(usd);
    }
    let err = v
        .import_moneymoney_database(path, String::new(), o)
        .unwrap_err();
    assert!(err.to_string().contains("in EUR"), "{err}");
    assert!(booking_currencies(&v, usd).is_empty());
    assert_eq!(account_by_id(&v, usd).balance_cents, 777);
    // the refused import is in the Abrufprotokoll, outside the dropped transaction
    let log = v
        .list_sync_log(crate::sync_log::SyncLogFilter {
            connection_id: None,
            only_errors: false,
            search: None,
            limit: 0,
        })
        .unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].outcome, crate::sync_log::SyncLogOutcome::Error);
    assert!(log[0].message.contains("in EUR"), "{}", log[0].message);
}

#[test]
fn a_finished_database_import_is_in_the_sync_log() {
    let v = vault();
    let path = wallets_db(false);
    let p = v
        .preview_moneymoney_database(path.clone(), String::new(), None)
        .unwrap();
    v.import_moneymoney_database(path, String::new(), options_from(&p, false))
        .unwrap();
    let log = v
        .list_sync_log(crate::sync_log::SyncLogFilter {
            connection_id: None,
            only_errors: false,
            search: None,
            limit: 0,
        })
        .unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].outcome, crate::sync_log::SyncLogOutcome::Ok);
    assert_eq!(log[0].imported, 5);
    // no bank login: the import names the entry itself
    assert_eq!(log[0].connection_name, "Datenimport");
}

/// The bookings the summary lists are in the Abrufprotokoll too (outcome partial), by
/// account, date, amount, name and reason; past ten only counted. A bug report masks
/// account, name and amount.
#[test]
fn booking_issues_are_in_the_sync_log() {
    let log_of = |v: &Vault| {
        v.list_sync_log(crate::sync_log::SyncLogFilter {
            connection_id: None,
            only_errors: false,
            search: None,
            limit: 0,
        })
        .unwrap()
    };
    let one = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (20, 1, '', '', -50.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 1, 20, 1),
  (21, 1, '', '', -30.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 0, 20, 2),
  (22, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 0, 20, 4);
"#;
    let v = vault();
    let result = import_with(&v, &fake_db_with(false, one), |_| {});
    assert_eq!(result.booking_issues[0].mm_account_key, "1");
    let log = log_of(&v);
    assert_eq!(log[0].outcome, crate::sync_log::SyncLogOutcome::Partial);
    let m = &log[0].message;
    let (_, note) = m.split_once(". ").unwrap();
    assert_eq!(
        note,
        "Eine Buchung weicht von den importierten Daten ab: «Girokonto», 2026-03-07, -50,00 EUR, «Markt A»: Teile ergeben nicht den Betrag, einzeln übernommen"
    );
    // a bug report keeps date and reason, never the account, the name or the amount
    let public = crate::report_sanitizer::sanitize_report_text(note.into(), vec![]);
    assert_eq!(
        public,
        "Eine Buchung weicht von den importierten Daten ab: [REDACTED], 2026-03-07, [Betrag] EUR, [REDACTED]: Teile ergeben nicht den Betrag, einzeln übernommen"
    );

    // twelve without a date, named by their purpose: ten named, two counted
    let rows: Vec<String> = (0..12)
        .map(|i| {
            format!(
                "({}, 1, '', '', -1.0, 'EUR', NULL, 0, '', 1, 'KARTENZAHLUNG', 'Kinderfrau Anna Muster {i} Rechnung 4711 vom Maerz', '', 0, 0, 0, 1)",
                90 + i
            )
        })
        .collect();
    let many = format!(
        "INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES {};",
        rows.join(",")
    );
    let v = vault();
    import_with(&v, &fake_db_with(false, &many), |_| {});
    let m = &log_of(&v)[0].message;
    let (_, note) = m.split_once(". ").unwrap();
    assert!(
        note.starts_with(
            "12 Buchungen weichen von den importierten Daten ab: «Girokonto», ohne Datum, -1,00 EUR, «Kinderfrau Anna Muster 0 Rechnung 4711 v…»: Ohne Datum oder Betrag, nicht übernommen; "
        ),
        "{note}"
    );
    assert_eq!(note.matches("»: ").count(), 10, "{note}");
    assert!(note.ends_with(" (und 2 weitere)"), "{note}");
    let public = crate::report_sanitizer::sanitize_report_text(note.into(), vec![]);
    assert!(
        !public.contains("Anna") && !public.contains("1,00"),
        "{public}"
    );

    // a purpose over several lines stays on one, inside its «…»
    let lines = "INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES (90, 1, '', '', -1.0, 'EUR', NULL, 0, '', 1, 'KARTENZAHLUNG', 'RG-NR 4711' || char(10) || 'KUNDE MUSTER', '', 0, 0, 0, 1);";
    let v = vault();
    import_with(&v, &fake_db_with(false, lines), |_| {});
    let m = &log_of(&v)[0].message;
    assert!(
        m.contains("«RG-NR 4711 KUNDE MUSTER»") && !m.contains('\n'),
        "{m}"
    );
    let public = crate::report_sanitizer::sanitize_report_text(m.clone(), vec![]);
    assert!(
        !public.contains("MUSTER") && !public.contains("RG-NR"),
        "{public}"
    );
}

/// A bug report masks the account and the names of the logged issues in English too: the
/// sanitizer knows the note's lead-in in both languages, of one booking and of several.
#[test]
fn the_logged_issues_are_masked_in_english_too() {
    use crate::i18n::{Lang, with_language};
    // a split booking whose parts do not add up: one issue
    let one = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (20, 1, '', '', -50.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 1, 20, 1),
  (21, 1, '', '', -30.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 0, 20, 2),
  (22, 1, '', '', -10.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Rest offen', 'Markt A', 0, 0, 20, 4);
"#;
    // … and a booking without a date: two issues
    let two = format!(
        "{one} INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES (23, 1, '', '', -5.0, 'EUR', NULL, 0, '', 1, 'KARTENZAHLUNG', 'Ohne Datum', 'Kiosk', 0, 0, 0, 1);"
    );
    for lang in [Lang::De, Lang::En] {
        for (extra, names) in [
            (one, vec!["Markt A"]),
            (two.as_str(), vec!["Markt A", "Kiosk"]),
        ] {
            let v = vault();
            with_language(lang, || {
                import_with(&v, &fake_db_with(false, extra), |_| {})
            });
            let m = v
                .list_sync_log(crate::sync_log::SyncLogFilter::default())
                .unwrap()[0]
                .message
                .clone();
            assert!(m.contains("«Girokonto»"), "{m}");
            for name in &names {
                assert!(m.contains(&format!("«{name}»")), "{m}");
            }
            // names and amounts go, the lead-in and the reasons stay
            let expected = names
                .iter()
                .fold(m.clone(), |m, name| {
                    m.replace(&format!("«{name}»"), "[REDACTED]")
                })
                .replace("«Girokonto»", "[REDACTED]")
                .replace("-50,00 EUR", "[Betrag] EUR")
                .replace("-5,00 EUR", "[Betrag] EUR");
            let public = crate::report_sanitizer::sanitize_report_text(m, vec![]);
            assert_eq!(public, expected, "{lang:?}");
        }
    }
}

#[test]
fn the_logged_issues_leave_room_for_the_count() {
    // long account and booking names: the list stops before the log's cut would take
    // the count after it
    let issue = |n: usize| MoneyMoneyDbBookingIssue {
        mm_account_key: "1".into(),
        account: format!("Gemeinschaftskonto {} ", "x".repeat(80)),
        booking_date: "2026-03-07".into(),
        amount_cents: Some(-100),
        currency: "EUR".into(),
        name: format!("Händler {n} {}", "y".repeat(80)),
        kind: MoneyMoneyDbIssueKind::SplitSumDiffers,
    };
    let issues: Vec<_> = (0..12).map(issue).collect();
    let note = issues_note(&issues, &[]).unwrap();
    // about 165 characters each: nine fit into 1500
    let listed = note.matches("»: ").count();
    assert_eq!(listed, 9, "{note}");
    assert!(
        note.ends_with(&format!(" (und {} weitere)", 12 - listed)),
        "{note}"
    );
    assert!(note.chars().count() < 1800, "{}", note.chars().count());
    assert!(note.contains(&format!("«Gemeinschaftskonto {}…»", "x".repeat(21))));
    // a guillemet or quote in the name does not end the mask early
    let mut odd = issue(0);
    odd.name = "Café «Zur Linde» \"Inh.\" Muster's".into();
    let note = issues_note(&[odd], &[]).unwrap();
    assert!(note.contains("«Café Zur Linde Inh. Musters»"), "{note}");
}

#[test]
fn a_refusal_after_a_merge_takes_that_merge_back_too() {
    // the EUR wallet merges first, then the USD wallet's target is refused: the import is one
    // transaction, so the EUR target ends up untouched as well (#1993)
    let v = vault();
    let eur = wallet(&v, "Euro", "EUR", false);
    let gbp = wallet(&v, "Pfund", "GBP", false);
    // one the import owns: a merge would take MoneyMoney's balance
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET external_ref = 'moneymoney-db:77:abcd', balance_cents = 777 WHERE id = ?1",
            [eur],
        )
        .unwrap();
    let path = wallets_db(false);
    let p = v
        .preview_moneymoney_database(path.clone(), String::new(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    for c in &mut o.accounts {
        c.target_account_id = Some(if c.mm_id == 1 { eur } else { gbp });
    }
    let err = v
        .import_moneymoney_database(path, String::new(), o)
        .unwrap_err();
    assert!(err.to_string().contains("in USD"), "{err}");
    assert!(booking_currencies(&v, eur).is_empty());
    assert_eq!(account_by_id(&v, eur).balance_cents, 777);
    let log = v
        .list_sync_log(crate::sync_log::SyncLogFilter {
            connection_id: None,
            only_errors: false,
            search: None,
            limit: 0,
        })
        .unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].outcome, crate::sync_log::SyncLogOutcome::Error);
}

#[test]
fn wallets_in_two_currencies_never_share_an_account_without_one() {
    // each passes the check alone; together they would mix euro and dollars (#1993)
    let v = vault();
    let blank = wallet(&v, "Ohne Währung", "", false);
    let path = wallets_db(false);
    let p = v
        .preview_moneymoney_database(path.clone(), String::new(), None)
        .unwrap();
    let mut both = options_from(&p, false);
    for c in &mut both.accounts {
        c.target_account_id = Some(blank);
    }
    let err = v
        .import_moneymoney_database(path.clone(), String::new(), both)
        .unwrap_err();
    assert!(err.to_string().contains("EUR und USD"), "{err}");
    assert!(booking_currencies(&v, blank).is_empty());
    // one of them alone is fine
    let mut one = options_from(&p, false);
    for c in &mut one.accounts {
        c.target_account_id = (c.mm_id == 1).then_some(blank);
    }
    v.import_moneymoney_database(path, String::new(), one)
        .unwrap();
    assert_eq!(booking_currencies(&v, blank), vec!["EUR"; 4]);
}

#[test]
fn the_same_currency_comes_before_none_whatever_its_spelling() {
    for usd_first in [false, true] {
        let v = vault();
        let unknown = wallet(&v, "Ohne Währung", "", false);
        let eur = wallet(&v, "Euro", "\t eur\n", false);
        assert_eq!(
            wallet_targets(&v, &wallets_db(usd_first)),
            [(Some(eur), false), (Some(unknown), false)],
            "usd first: {usd_first}"
        );
    }
}

#[test]
fn equally_good_targets_need_a_choice() {
    // two of the same currency: no guess, not even "new account"
    let v = vault();
    wallet(&v, "Euro 1", "EUR", false);
    wallet(&v, "Euro 2", "EUR", false);
    assert_eq!(
        wallet_targets(&v, &wallets_db(false)),
        [(None, true), (None, false)]
    );
    // a bank-synced one comes before one kept by hand
    let v = vault();
    wallet(&v, "Euro von Hand", "EUR", false);
    let synced = wallet(&v, "Euro", "EUR", true);
    assert_eq!(
        wallet_targets(&v, &wallets_db(false)),
        [(Some(synced), false), (None, false)]
    );
    // one without a currency that both wallets fit: neither order decides
    for usd_first in [false, true] {
        let v = vault();
        wallet(&v, "Ohne Währung", "", false);
        assert_eq!(
            wallet_targets(&v, &wallets_db(usd_first)),
            [(None, true), (None, true)],
            "usd first: {usd_first}"
        );
    }
}

#[test]
fn an_earlier_import_now_in_another_currency_gets_an_account_of_its_own() {
    // #1993: the account an earlier import made now has another currency (a fetch changed
    // it): not suggested, and "Neues Konto" makes one under its own reference instead of
    // landing in it again (the same reference would merge the two on other devices)
    let v = vault();
    let import = |v: &Vault| {
        let path = wallets_db(false);
        let p = v
            .preview_moneymoney_database(path.clone(), String::new(), None)
            .unwrap();
        let eur = p.accounts.iter().find(|a| a.name == "Wallet EUR").unwrap();
        let suggested = (eur.existing_account_id, eur.target_needs_choice);
        let r = v
            .import_moneymoney_database(path, String::new(), options_from(&p, false))
            .unwrap();
        (suggested, r.accounts_created, r.bookings_new)
    };
    import(&v);
    let old = account_by_name(&v, "Wallet EUR").id;
    v.db()
        .unwrap()
        .execute("UPDATE accounts SET currency = 'GBP' WHERE id = ?1", [old])
        .unwrap();
    assert_eq!(import(&v), ((None, false), 1, 4));
    let new = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Wallet EUR" && a.id != old)
        .unwrap();
    assert_eq!(booking_currencies(&v, new.id), vec!["EUR"; 4]);
    // the old one keeps the first import's bookings, no second set
    assert_eq!(booking_currencies(&v, old).len(), 4);
    let ext: String = v
        .db()
        .unwrap()
        .query_row(
            "SELECT external_ref FROM accounts WHERE id = ?1",
            [new.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(ext.ends_with(":EUR"), "{ext}");
    // the next import finds it again
    assert_eq!(import(&v), ((Some(new.id), false), 0, 0));
}

#[test]
fn an_account_of_its_own_stays_when_the_old_one_is_back_in_its_currency() {
    // #2134: the old account is set back to euro (or has no currency): the account of its
    // own stays the target, the old one is not suggested and gets nothing a second time
    for back in ["EUR", ""] {
        let v = vault();
        let import = |v: &Vault| {
            let path = wallets_db(false);
            let p = v
                .preview_moneymoney_database(path.clone(), String::new(), None)
                .unwrap();
            let eur = p.accounts.iter().find(|a| a.name == "Wallet EUR").unwrap();
            let suggested = (eur.existing_account_id, eur.target_needs_choice);
            let r = v
                .import_moneymoney_database(path, String::new(), options_from(&p, false))
                .unwrap();
            (suggested, r.accounts_created, r.bookings_new)
        };
        let set_currency = |v: &Vault, id: i64, cur: &str| {
            v.db()
                .unwrap()
                .execute(
                    "UPDATE accounts SET currency = ?1 WHERE id = ?2",
                    params![cur, id],
                )
                .unwrap();
        };
        import(&v);
        let old = account_by_name(&v, "Wallet EUR").id;
        set_currency(&v, old, "GBP");
        import(&v);
        let new = v
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Wallet EUR" && a.id != old)
            .unwrap();
        set_currency(&v, old, back);
        assert_eq!(
            import(&v),
            ((Some(new.id), false), 0, 0),
            "back to {back:?}"
        );
        assert_eq!(booking_currencies(&v, new.id).len(), 4, "back to {back:?}");
        assert_eq!(booking_currencies(&v, old).len(), 4, "back to {back:?}");
    }
}

#[test]
fn a_deleted_account_is_not_found_by_its_iban_alone() {
    let v = vault();
    let eur = wallet(&v, "Euro", "EUR", false);
    v.db()
        .unwrap()
        .execute("UPDATE accounts SET deleted_ms = 1 WHERE id = ?1", [eur])
        .unwrap();
    assert_eq!(
        wallet_targets(&v, &wallets_db(false)),
        [(None, false), (None, false)]
    );
}

#[cfg(unix)]
#[test]
fn statement_lookup_rejects_symlinks_leaving_the_import_folder() {
    use std::os::unix::fs::symlink;
    let outside = temp("mm-symlink-outside");
    std::fs::create_dir_all(&outside).unwrap();
    let secret = pdf("GEHEIM");
    std::fs::write(outside.join("secret.pdf"), &secret).unwrap();
    let folder = temp("mm-symlink-root");
    let bank = folder.join("Statements").join("Bank");
    std::fs::create_dir_all(&bank).unwrap();
    std::fs::write(bank.join("ok.pdf"), pdf("OK")).unwrap();
    // a file link, a folder link and a link found only by checksum
    symlink(outside.join("secret.pdf"), bank.join("link.pdf")).unwrap();
    symlink(&outside, folder.join("Statements").join("Linked")).unwrap();
    let doc = |dir: &str, name: &str, digest: String| SrcDoc {
        account_key: 1,
        directory: dir.into(),
        filename: name.into(),
        created_ts: None,
        digest,
    };
    let mut files = StatementFiles::new(Some(folder.join("Statements")), &[], true);
    assert!(files.find(&doc("Bank", "ok.pdf", String::new())).is_some());
    assert!(
        files
            .find(&doc("Bank", "link.pdf", String::new()))
            .is_none()
    );
    assert!(
        files
            .find(&doc("Linked", "secret.pdf", String::new()))
            .is_none()
    );
    // the digest fallback must not hand out the linked outside file either
    let digest = sha256_hex(&secret);
    assert!(files.find(&doc("", "other.pdf", digest)).is_none());
}

/// A MoneyMoney account folded into the bank account that took it over (see
/// `sync_merge::twins`): importing MoneyMoney again goes to the bank account
/// instead of reviving the twin.
#[test]
fn import_goes_to_the_bank_account_a_twin_was_folded_into() {
    let v = vault();
    let c = v
        .add_bank_connection(ConnectorKind::Comdirect, String::new(), "login".into())
        .unwrap();
    let ext = format!("{EXT_PREFIX}1:{}", fnv("20041111|0102211000"));
    let mut ids = Vec::new();
    {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Girokonten", "building.columns", 1).unwrap();
        for r in ["API1", ext.as_str()] {
            db.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency, kind, balance_cents)
                 VALUES (?1, ?2, ?3, 'Girokonto', 'DE53200411110102211000', 'EUR', 'checking', 0)",
                params![c, gid, r],
            )
            .unwrap();
            let id = db.last_insert_rowid();
            db.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents)
                 VALUES (?1, 'mm-1', '2026-01-01', -5)",
                [id],
            )
            .unwrap();
            ids.push(id);
        }
        assert_eq!(crate::sync_merge::twins::fold_twins(&db).unwrap(), 1);
    }
    let path = temp("twin-src.db").to_string_lossy().to_string();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute_batch(
        "INSERT INTO accounts (rowid, account, bankcode, iban, currency, name, kind, type, sort) VALUES
           (1, '0102211000', '20041111', 'DE53 2004 1111 0102 2110 00', 'EUR', 'Girokonto', 0, 0, 1);",
    )
    .unwrap();
    drop(conn);
    let p = v
        .preview_moneymoney_database(path, String::new(), None)
        .unwrap();
    assert_eq!(p.accounts[0].existing_account_id, Some(ids[0]));
    // "new account" goes there too: a bank-synced account, so it links no login (#1437)
    assert_eq!(p.accounts[0].reused_account_id, Some(ids[0]));
    assert!(!p.owned_account_ids.contains(&ids[0]));
}

// ------------------------------------------------------- transfer templates (#579)

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// One `payments` row; `data` is a MoneyMoney-style template blob.
#[allow(clippy::too_many_arguments)]
fn payment_row(
    rowid: i64,
    typ: i64,
    tombstone: i64,
    name: &str,
    iban: &str,
    bic: &str,
    amount: f64,
    currency: &str,
    purpose: &str,
) -> String {
    let cents = (amount.abs() * 100.0).round() as i64;
    let blob = templates::encode_template_blob(name, iban, bic, cents, purpose);
    let (sched, group) = if typ == 12 {
        ("NULL", 1)
    } else {
        ("1772712000", 0)
    };
    format!(
        "INSERT INTO payments (rowid, version, tombstone, type, sender, recipient, name, purpose, amount, currency, \
         category, scheduled_or_transmitted, \"transaction\", template_group, data) VALUES \
         ({rowid}, 1.0, {tombstone}, {typ}, 1, 0, '{name}', '{purpose}', {amount}, '{currency}', 0, {sched}, 0, {group}, X'{}');\n",
        hex(&blob)
    )
}

fn templates_db() -> String {
    let mut extra = String::from(
        "INSERT INTO template_groups (rowid, version, tombstone) VALUES (1, 1.0, 0);\n",
    );
    // usable: with BIC and amount / without amount and BIC
    extra += &payment_row(
        1,
        12,
        0,
        "Erika Mustermann",
        "DE89 3704 0044 0532 0130 00",
        "COBADEFFXXX",
        -720.0,
        "EUR",
        "Miete Mai",
    );
    extra += &payment_row(
        2,
        12,
        0,
        "Muster Verein e.V.",
        "DE02120300000000202051",
        "",
        0.0,
        "EUR",
        "Mitgliedsbeitrag",
    );
    // not usable: wrong checksum, foreign currency
    extra += &payment_row(
        3,
        12,
        0,
        "Tippfehler GmbH",
        "DE89370400440532013001",
        "",
        -1.0,
        "EUR",
        "x",
    );
    extra += &payment_row(
        4,
        12,
        0,
        "Muster Inc",
        "DE02120300000000202051",
        "",
        -10.0,
        "USD",
        "y",
    );
    // deleted template, sent order (type 7)
    extra += &payment_row(
        5,
        12,
        1,
        "Gelöscht AG",
        "DE02120300000000202051",
        "",
        -5.0,
        "EUR",
        "z",
    );
    extra += &payment_row(
        6,
        7,
        0,
        "Gesendet GmbH",
        "DE02120300000000202051",
        "",
        -9.0,
        "EUR",
        "Rechnung 1",
    );
    fake_db_with(false, &extra)
}

fn templates_of(v: &Vault) -> Vec<(String, String, String, String, Option<i64>, String)> {
    v.list_transfer_templates()
        .unwrap()
        .into_iter()
        .map(|t| {
            (
                t.name,
                t.recipient_name,
                t.recipient_iban,
                t.recipient_bic,
                t.default_amount_cents,
                t.default_purpose,
            )
        })
        .collect()
}

#[test]
fn transfer_templates_are_taken_over_once() {
    let path = templates_db();
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.transfer_template_count, 2);

    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(
        (
            r.transfer_templates_created,
            r.transfer_templates_existing,
            r.transfer_templates_skipped
        ),
        (2, 0, 2)
    );
    let expected = vec![
        (
            "Erika Mustermann".to_string(),
            "Erika Mustermann".to_string(),
            "DE89370400440532013000".to_string(),
            "COBADEFFXXX".to_string(),
            Some(72_000),
            "Miete Mai".to_string(),
        ),
        (
            "Muster Verein e.V.".to_string(),
            "Muster Verein e.V.".to_string(),
            "DE02120300000000202051".to_string(),
            String::new(),
            None,
            "Mitgliedsbeitrag".to_string(),
        ),
    ];
    assert_eq!(templates_of(&v), expected);

    // second run: nothing new
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(
        (r.transfer_templates_created, r.transfer_templates_existing),
        (0, 2)
    );
    assert_eq!(templates_of(&v), expected);
}

#[test]
fn transfer_templates_only_when_chosen() {
    let path = templates_db();
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let options = MoneyMoneyDbImportOptions {
        import_transfer_templates: false,
        ..options_from(&p, false)
    };
    let r = v
        .import_moneymoney_database(path, PW.into(), options)
        .unwrap();
    assert_eq!(
        r.transfer_templates_created + r.transfer_templates_skipped,
        0
    );
    assert!(v.list_transfer_templates().unwrap().is_empty());
}

#[test]
fn databases_without_payments_have_no_templates() {
    let path = fake_db_with(false, "DROP TABLE payments;");
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.transfer_template_count, 0);
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.transfer_templates_created, 0);
}

#[test]
fn template_name_and_purpose_fall_back_to_the_blob() {
    let mut extra = payment_row(
        1,
        12,
        0,
        "Erika Mustermann",
        "DE89370400440532013000",
        "",
        -1.5,
        "EUR",
        "Miete",
    );
    extra += "UPDATE payments SET name = NULL, purpose = NULL;";
    let path = fake_db_with(false, &extra);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    let t = &v.list_transfer_templates().unwrap()[0];
    assert_eq!(
        (
            t.recipient_name.as_str(),
            t.default_purpose.as_str(),
            t.default_amount_cents
        ),
        ("Erika Mustermann", "Miete", Some(150))
    );
}

/// Sent orders carry complete SEPA messages in `data`: their blobs must
/// never be evaluated, only those of templates.
#[test]
fn blobs_of_sent_orders_are_never_read() {
    let mut extra = String::new();
    extra += &payment_row(
        1,
        12,
        0,
        "Erika Mustermann",
        "DE89370400440532013000",
        "",
        -1.0,
        "EUR",
        "Miete",
    );
    extra += &payment_row(
        2,
        7,
        0,
        "Gesendet GmbH",
        "DE02120300000000202051",
        "",
        -9.0,
        "EUR",
        "Rechnung",
    );
    extra += r#"
ALTER TABLE payments RENAME TO payments_data;
CREATE VIEW payments AS SELECT rowid, version, uuid, tombstone, type, sender, recipient, name, purpose, amount,
  currency, category, scheduled_or_transmitted, standing_order_end, "transaction", template_group,
  CASE WHEN type = 12 THEN data ELSE json('x') END AS data FROM payments_data;
"#;
    let path = fake_db_with(false, &extra);
    // positive control: evaluating the blob of the sent order fails
    let c = open_source(&path, &SecretString::new(PW.into())).unwrap();
    assert!(
        c.query_row("SELECT data FROM payments WHERE type = 7", [], |r| r
            .get::<_, Vec<u8>>(0))
            .is_err()
    );
    drop(c);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.transfer_template_count, 1);
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.transfer_templates_created, 1);
}

/// `portfolio_chart` of the depot (account 3): days at 12:00, starting 2026-03-07.
const VALUE_HISTORY: &str = "
CREATE TABLE portfolio_chart (account_key INTEGER, currency TEXT, timestamp INTEGER, balance REAL, securities_key INTEGER);
-- a position sold and bought again: a second row of the same ISIN
INSERT INTO securities (rowid, account_key, ident, isin, quantity, amount, deleted) VALUES
  (4, 3, 'Muster World ETF', 'IE00B4L5Y983', 0, 0, 1);
-- depot total: sold out on day 4, then zeros on
INSERT INTO portfolio_chart VALUES
  (3,'EUR',1772884800,1005,0),(3,'EUR',1772971200,1015,0),(3,'EUR',1773057600,1020,0),
  (3,'EUR',1773144000,0,0),(3,'EUR',1773230400,0,0),(3,'EUR',1773316800,0,0);
-- ETF: row 1 and the sold twin (row 4) disagree on day 2, the larger one wins
INSERT INTO portfolio_chart VALUES
  (3,'EUR',1772884800,700,1),(3,'EUR',1772971200,710,1),(3,'EUR',1773057600,720,1),
  (3,'EUR',1773144000,0,1),(3,'EUR',1773230400,0,1),
  (3,'EUR',1772884800,0,4),(3,'EUR',1772971200,800,4);
-- cash without ISIN; a 0 before its first value is no point
INSERT INTO portfolio_chart VALUES
  (3,'EUR',1772798400,0,2),(3,'EUR',1772884800,300,2),(3,'EUR',1772971200,300,2),(3,'EUR',1773057600,300,2),(3,'EUR',1773144000,0,2);
-- sold position: its closing 0 is a point, the zeros after it are not
INSERT INTO portfolio_chart VALUES
  (3,'EUR',1772884800,5,3),(3,'EUR',1772971200,5,3),(3,'EUR',1773057600,0,3),(3,'EUR',1773144000,0,3);
";

#[test]
fn value_history_of_a_depot_is_imported_as_delivered_and_once() {
    let v = vault();
    let path = fake_db_with(false, VALUE_HISTORY);
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let depot = p.accounts.iter().find(|a| a.name == "Depot").unwrap();
    // every row: total 6 + ETF 7 + cash 5 + sold 4
    assert_eq!(depot.value_history_count, 22);
    let r = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.value_history_imported, 22);
    let id = account_by_name(&v, "Depot").id;
    let total = v.depot_value_history(vec![id], 10_000).unwrap();
    assert_eq!(total[0].date, "2026-03-07");
    assert_eq!(
        total[..4].iter().map(|p| p.value_cents).collect::<Vec<_>>(),
        [100_500, 101_500, 102_000, 0]
    );
    assert!(
        total[4..].iter().all(|p| p.value_cents == 0),
        "a sold-out depot stays at 0"
    );
    let series = |key: &str| -> Vec<i64> {
        v.position_value_history(id, key.into())
            .unwrap()
            .iter()
            .map(|p| p.value_cents)
            .collect()
    };
    assert_eq!(
        series("IE00B4L5Y983"),
        [70_000, 80_000, 72_000, 0],
        "the larger of two rows of one ISIN; the series ends with the sale"
    );
    assert_eq!(
        series("cash"),
        [30_000, 30_000, 30_000, 0],
        "no point for the 0 before the first value"
    );
    // no valid ISIN: keyed by its name
    assert_eq!(
        series("name:verkauft ag"),
        [500, 500, 0],
        "one closing zero"
    );

    // a second run adds nothing
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let r2 = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r2.value_history_imported, 0);
    let n: i64 = v
        .db()
        .unwrap()
        .query_row("SELECT count(*) FROM depot_observations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 22);
}

#[test]
fn a_database_without_value_history_imports_as_before() {
    let v = vault();
    let path = fake_db();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert!(p.accounts.iter().all(|a| a.value_history_count == 0));
    let r = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap();
    assert_eq!(r.value_history_imported, 0);
}

/// Two old Amex cards and the active one under one login, imported with the old
/// cards' `refresh` value (16 and up: closed in MoneyMoney); `prepare` runs before
/// the first portal sync. That sync must take the active card over instead of
/// adding a fourth account.
fn amex_portal_sync_adopts_the_active_card(old_refresh: i64, prepare: impl FnOnce(&Vault)) {
    let extra = format!(
        "
INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage) VALUES
  (30, 'DE', '', 'amex-login', '', 'GEHEIM-30', 'American Express', 'SYS', 'LS');
INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred, refresh) VALUES
  (30, 30, 'xxxx-11001', '', 0, '', 'EUR', 'Amex Alt 1', 'Max Mustermann', 0, 3, 30, 0, 1, 'GEHEIM', {old_refresh}),
  (31, 30, 'xxxx-21002', '', 0, '', 'EUR', 'Amex Alt 2', 'Max Mustermann', 0, 3, 31, 0, 1, 'GEHEIM', {old_refresh}),
  (32, 30, 'xxxx-31003', '', 0, '', 'EUR', 'Amex Aktiv', 'Max Mustermann', 0, 3, 32, 0, 1, 'GEHEIM', 3);
"
    );
    let v = vault();
    import_with(&v, &fake_db_with(false, &extra), |o| {
        o.create_connections = true
    });
    prepare(&v);
    let active = account_by_name(&v, "Amex Aktiv");
    let conn = active.connection_id.unwrap();
    let before = v.list_accounts().unwrap().len();
    let body = r#"{"summary":{"total_balance":{"amount":"50,00"}},"transactions":[{"post_date":"2026-11-01","billing_amount":"12,34","description":"Shop","reference_number":"R1"}]}"#;
    v.clone()
        .import_portal_capture(conn, vec![body.to_string()], "[]".into())
        .unwrap();
    assert_eq!(v.list_accounts().unwrap().len(), before);
    assert_eq!(bookings(&v, active.id).len(), 1);
}

#[test]
fn order_import_defaults_off_and_keeps_explicit_opt_in_on_reimport() {
    for initial in [AccountKind::Checking, AccountKind::Order] {
        let v = vault();
        let path = fake_db();
        let preview = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        let mut options = options_from(&preview, false);
        for c in &mut options.accounts {
            c.import = c.mm_id == 2;
            c.kind = initial;
        }
        v.import_moneymoney_database(path.clone(), PW.into(), options.clone())
            .unwrap();
        for c in &mut options.accounts {
            c.kind = AccountKind::Order;
        }
        confirm_targets(&v, &path, &mut options);
        v.import_moneymoney_database(path.clone(), PW.into(), options.clone())
            .unwrap();
        let account = account_by_name(&v, "Visa-Karte");
        assert_eq!(account.kind, AccountKind::Order);
        assert!(!account.include_in_total);
        v.set_account_include_in_total(account.id, true).unwrap();
        v.import_moneymoney_database(path.clone(), PW.into(), options.clone())
            .unwrap();
        assert!(account_by_name(&v, "Visa-Karte").include_in_total);
        // round trip through another kind: the explicit opt-in survives the
        // way back into the order kind (only never-touched accounts default
        // excluded, review point on #1471)
        let mut switched = options.clone();
        for c in &mut switched.accounts {
            c.kind = AccountKind::Checking;
        }
        v.import_moneymoney_database(path.clone(), PW.into(), switched)
            .unwrap();
        assert!(account_by_name(&v, "Visa-Karte").include_in_total);
        v.import_moneymoney_database(path, PW.into(), options)
            .unwrap();
        assert!(
            account_by_name(&v, "Visa-Karte").include_in_total,
            "the explicit opt-in survives the way back into the order kind"
        );
    }
}

#[test]
fn portal_sync_adopts_the_active_card_next_to_closed_ones() {
    // #816: the cards closed in MoneyMoney are archived on import
    amex_portal_sync_adopts_the_active_card(19, |v| {
        for name in ["Amex Alt 1", "Amex Alt 2"] {
            assert!(account_by_name(v, name).archived_unix.is_some(), "{name}");
        }
    });
}

#[test]
fn portal_sync_prefers_cards_whose_state_is_known() {
    // #816 after the #998 repair: the old cards are active again until the next
    // import says whether they are closed
    amex_portal_sync_adopts_the_active_card(3, |v| {
        let old: Vec<i64> = ["Amex Alt 1", "Amex Alt 2"]
            .iter()
            .map(|n| account_by_name(v, n).id)
            .collect();
        note_archive_unknown(&v.db().unwrap(), &old).unwrap();
    });
}

#[test]
fn a_known_card_with_an_iban_wins_over_a_reactivated_one_without() {
    // the known-state preference spans both lookups: the reactivated old card is the only
    // one without an IBAN, the active card has the IBAN MoneyMoney stored for it
    let v = vault();
    let conn_id = v
        .add_bank_connection(
            ConnectorKind::AmazonVisa,
            String::new(),
            "visa-login".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Kreditkarten", "creditcard", 1).unwrap();
    let card = |ext: &str, iban: &str| -> i64 {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, currency, kind, balance_cents)
             VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', 'credit_card', 0)",
            params![conn_id, gid, ext, iban],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let old = card("moneymoney-db:30:aaaa", "");
    let active = card("moneymoney-db:32:bbbb", "DE89370400440532013000");
    let adopt = || {
        adopt_account(
            &db,
            conn_id,
            "visa:1",
            "",
            "",
            "EUR",
            AccountKind::CreditCard,
            &[],
        )
        .unwrap()
    };
    // without the note the card without an IBAN is the one (#1114)
    assert_eq!(adopt(), Some(old));
    db.execute(
        "UPDATE accounts SET external_ref = 'moneymoney-db:30:aaaa' WHERE id = ?1",
        [old],
    )
    .unwrap();
    note_archive_unknown(&db, &[old]).unwrap();
    assert_eq!(adopt(), Some(active));
    // a card without an IBAN in another currency is never taken, known or not
    db.execute_batch(
        "UPDATE accounts SET external_ref = 'moneymoney-db:32:bbbb' WHERE external_ref = 'visa:1';",
    )
    .unwrap();
    db.execute(
        "UPDATE accounts SET archive_unknown = 0 WHERE id = ?1",
        [old],
    )
    .unwrap();
    db.execute("UPDATE accounts SET currency = 'USD' WHERE id = ?1", [old])
        .unwrap();
    assert_eq!(adopt(), Some(active));
}

/// A login with imported cards for the `adopt_account` tests: (vault, connection id, credit card group id).
fn cards_login() -> (Arc<Vault>, i64, i64) {
    let v = vault();
    let conn_id = v
        .add_bank_connection(
            ConnectorKind::AmazonVisa,
            String::new(),
            "visa-login".into(),
        )
        .unwrap();
    let gid = Vault::ensure_group(&v.db().unwrap(), "Kreditkarten", "creditcard", 1).unwrap();
    (v, conn_id, gid)
}

fn insert_card(
    db: &Connection,
    conn_id: i64,
    gid: i64,
    ext: &str,
    iban: &str,
    number: &str,
    currency: &str,
) -> i64 {
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, account_number, currency, kind, balance_cents)
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 'credit_card', 0)",
        params![conn_id, gid, ext, iban, number, currency],
    )
    .unwrap();
    db.last_insert_rowid()
}

#[test]
fn a_reactivated_card_is_no_fallback_while_known_ones_are_ambiguous() {
    // two known cards with an IBAN fit equally well: no guess, and certainly not the
    // reactivated one without an IBAN (it may be a closed card)
    let (v, conn_id, gid) = cards_login();
    let db = v.db().unwrap();
    let old = insert_card(&db, conn_id, gid, "moneymoney-db:30:aaaa", "", "", "EUR");
    insert_card(
        &db,
        conn_id,
        gid,
        "moneymoney-db:31:bbbb",
        "DE89370400440532013000",
        "",
        "EUR",
    );
    insert_card(
        &db,
        conn_id,
        gid,
        "moneymoney-db:32:cccc",
        "DE02120300000000202051",
        "",
        "EUR",
    );
    note_archive_unknown(&db, &[old]).unwrap();
    let adopted = adopt_account(
        &db,
        conn_id,
        "visa:1",
        "",
        "",
        "EUR",
        AccountKind::CreditCard,
        &[],
    )
    .unwrap();
    assert_eq!(adopted, None);
}

#[test]
fn a_card_number_in_another_currency_is_not_taken_over() {
    // the number matches the USD card, the fetch is in EUR: the EUR card is the one
    let (v, conn_id, gid) = cards_login();
    let db = v.db().unwrap();
    let usd = insert_card(
        &db,
        conn_id,
        gid,
        "moneymoney-db:40:dddd",
        "",
        "4871000011112222",
        "USD",
    );
    let eur = insert_card(
        &db,
        conn_id,
        gid,
        "moneymoney-db:41:eeee",
        "",
        "5232000033334444",
        "EUR",
    );
    let adopted = adopt_account(
        &db,
        conn_id,
        "visa:2",
        "",
        "4871000011112222",
        "EUR",
        AccountKind::CreditCard,
        &["4871000011112222"],
    )
    .unwrap();
    assert_ne!(adopted, Some(usd));
    assert_eq!(adopted, Some(eur));
}

#[test]
fn a_foreign_closed_account_leaves_the_repair_note_of_its_target() {
    // #998: the closed Visa-Karte is merged into another account the repair noted; that
    // one's state comes from its own MoneyMoney account, not from this one
    let v = vault();
    let other = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Kreditkarten", "creditcard", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, currency, kind, balance_cents)
             VALUES (?1, 'moneymoney-db:99:ffff', 'Andere Karte', 'EUR', 'credit_card', 0)",
            [gid],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        note_archive_unknown(&db, &[id]).unwrap();
        id
    };
    let path = fake_db_with(false, "UPDATE accounts SET refresh = 16 WHERE rowid = 2;");
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    for c in o.accounts.iter_mut().filter(|c| c.mm_id == 2) {
        c.target_account_id = Some(other);
    }
    v.import_moneymoney_database(path, PW.into(), o).unwrap();
    let db = v.db().unwrap();
    let archived: Option<i64> = db
        .query_row(
            "SELECT archived_unix FROM accounts WHERE id = ?1",
            [other],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(archived, None);
    assert_eq!(archive_unknown(&db).unwrap(), vec![other]);
}

/// A bank account with the fixture Girokonto's IBAN, as a fetch leaves it after taking over an
/// import of v0.8.5: the bank's reference, archived like that import did (or `archived` = None).
fn taken_over_giro(v: &Vault, archived: Option<(i64, i64)>) -> i64 {
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Giro & Tagesgeld", "building.columns", 1).unwrap();
    let (unix, ms) = archived.map_or((None, 0), |(u, m)| (Some(u), m));
    db.execute(
        "INSERT INTO accounts(group_id, external_ref, name, iban, currency, kind, balance_cents, archived_unix, archived_ms)
         VALUES (?1, 'fints:0532013000', 'Mein Giro', 'DE89370400440532013000', 'EUR', 'checking', 0, ?2, ?3)",
        params![gid, unix, ms],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn archived_unix(v: &Vault, id: i64) -> Option<i64> {
    v.db()
        .unwrap()
        .query_row(
            "SELECT archived_unix FROM accounts WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn a_taken_over_account_without_imported_bookings_returns_when_its_source_is_open() {
    // #998: step 38 cannot see it (no reference, no imported bookings); its own MoneyMoney
    // account, found by IBAN, can – open brings it back, closed keeps it archived. Both are
    // stamped as step 38 and a following import would leave them: a repair of the account
    // that arrives from another device later (stamped 1_790_001_000_124) does not undo the
    // closed result
    for (closed, unix, ms) in [
        (false, None, 1_790_001_000_124),
        (true, Some(1_790_001_000), 1_790_001_000_125),
    ] {
        let v = vault();
        let giro = taken_over_giro(&v, Some((1_790_000_000, 1_790_001_000_123)));
        let extra = if closed {
            "UPDATE accounts SET refresh = 16 WHERE rowid = 1;"
        } else {
            ""
        };
        import_with(&v, &fake_db_with(false, extra), |_| {});
        let state: (Option<i64>, i64, bool) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT archived_unix, archived_ms, archive_unknown != 0 FROM accounts WHERE id = ?1",
                [giro],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, (unix, ms, false), "closed: {closed}");
    }
}

#[test]
fn an_explicit_import_into_a_deleted_target_is_refused() {
    let v = vault();
    import_with(&v, &fake_db(), |o| o.create_connections = true);
    let giro = account_by_name(&v, "Girokonto");
    note_archive_unknown(&v.db().unwrap(), &[giro.id]).unwrap();
    v.delete_bank_connection(giro.connection_id.unwrap())
        .unwrap();
    let result = try_import_with(
        &v,
        &fake_db_with(false, "UPDATE accounts SET refresh = 16 WHERE rowid = 2;"),
        |o| {
            o.accounts.retain(|c| c.mm_id == 2);
            for c in o.accounts.iter_mut() {
                c.target_account_id = Some(giro.id);
            }
        },
    );
    assert!(matches!(result, Err(CoreError::NotFound { .. })));
    assert_eq!(archive_unknown(&v.db().unwrap()).unwrap(), vec![giro.id]);
}

#[test]
fn a_source_without_a_closed_state_settles_nothing() {
    // a database without `refresh` cannot say whether an account is in use: the repair mark
    // stays, and so does an archive the import of v0.8.5 left
    let v = vault();
    import_with(&v, &fake_db(), |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    note_archive_unknown(&v.db().unwrap(), &[giro]).unwrap();
    let no_state = "ALTER TABLE accounts DROP COLUMN refresh;";
    import_with(&v, &fake_db_with(false, no_state), |_| {});
    assert_eq!(archive_unknown(&v.db().unwrap()).unwrap(), vec![giro]);

    let v = vault();
    let taken = taken_over_giro(&v, Some((1_790_000_000, 1_790_001_000_123)));
    import_with(&v, &fake_db_with(false, no_state), |_| {});
    assert_eq!(archived_unix(&v, taken), Some(1_790_000_000));
}

#[test]
fn an_iban_two_sources_share_leaves_the_state_alone() {
    // MoneyMoney keeps a closed and an open account with the Girokonto's IBAN (#94): the IBAN
    // names no source, so neither the wrong archive nor the repair note is resolved by it –
    // whichever of the two comes first
    for first_closed in [false, true] {
        for noted in [false, true] {
            let v = vault();
            let giro = taken_over_giro(&v, (!noted).then_some((1_790_000_000, 1_790_001_000_123)));
            if noted {
                note_archive_unknown(&v.db().unwrap(), &[giro]).unwrap();
            }
            let sort = if first_closed { 0 } else { 9 };
            import_with(
                &v,
                &fake_db_with(
                    false,
                    &format!(
                        "INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred, refresh)
                           VALUES (6, 1, '0532013000', '20041111', 0, 'DE89 3704 0044 0532 0130 00', 'EUR', 'Girokonto alt', 'Max Mustermann', 0, 0, {sort}, 0, 1, 'GEHEIM', 16);"
                    ),
                ),
                |_| {},
            );
            let case = format!("first closed: {first_closed}, noted: {noted}");
            assert_eq!(archived_unix(&v, giro).is_some(), !noted, "{case}");
            assert_eq!(
                archive_unknown(&v.db().unwrap()).unwrap().contains(&giro),
                noted,
                "{case}"
            );
        }
    }
}

#[test]
fn the_iban_names_the_source_only_of_a_taken_over_account_in_its_currency() {
    // an account with the Girokonto's IBAN in another currency (a wallet next to it), or one
    // still under another MoneyMoney account's reference, is not the Girokonto a fetch took
    // over: the closed Girokonto merged into it leaves its state and its repair mark alone
    for (ext, currency) in [
        ("fints:0532013000", "USD"),
        ("moneymoney-db:999:ffff", "EUR"),
    ] {
        let v = vault();
        let id = taken_over_giro(&v, None);
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET external_ref = ?2, currency = ?3, archive_unknown = 1 WHERE id = ?1",
                params![id, ext, currency],
            )
            .unwrap();
        let r = try_import_with(
            &v,
            &fake_db_with(false, "UPDATE accounts SET refresh = 16 WHERE rowid = 1;"),
            |o| {
                for c in o.accounts.iter_mut().filter(|c| c.mm_id == 1) {
                    c.target_account_id = Some(id);
                }
            },
        );
        // in another currency the import is refused before it writes anything (#1993)
        assert_eq!(r.is_err(), currency != "EUR", "{ext} {currency}");
        assert_eq!(archived_unix(&v, id), None, "{ext} {currency}");
        assert_eq!(
            archive_unknown(&v.db().unwrap()).unwrap(),
            vec![id],
            "{ext} {currency}"
        );
    }
}

#[test]
fn a_confirmed_archive_is_not_taken_back_by_an_import() {
    // the user archives the account that still carries the old import's archive: the next
    // import from its open source leaves that choice alone
    let v = vault();
    let giro = taken_over_giro(&v, Some((1_790_000_000, 1_790_001_000_123)));
    v.set_account_archived(giro, true).unwrap();
    import_with(&v, &fake_db(), |_| {});
    assert!(archived_unix(&v, giro).is_some());
}

/// Archived after a change from a device whose clock is ahead: the stamp then lies well after
/// the archive time, like that of a wrong archive (#998).
#[test]
fn an_archive_chosen_under_a_clock_ahead_stays_and_keeps_its_time() {
    let v = vault();
    let giro = taken_over_giro(&v, None);
    let now = crate::dates::now_ms();
    let ahead = "UPDATE accounts SET archived_ms = ?1 WHERE id = ?2";
    v.db()
        .unwrap()
        .execute(ahead, [now + 600_000, giro])
        .unwrap();
    v.set_account_archived(giro, true).unwrap();
    let chosen = archive_state(&v, giro);
    assert!(chosen.0.unwrap() * 1000 < now + 60_000, "the real time");
    v.set_account_archived(giro, true).unwrap();
    import_with(&v, &fake_db(), |_| {});
    assert_eq!(archive_state(&v, giro), chosen);
}

#[test]
fn a_noted_account_taken_over_by_iban_takes_its_sources_state() {
    // the repair noted it after a fetch had taken it over: its own source (same IBAN) decides
    let v = vault();
    let giro = taken_over_giro(&v, None);
    note_archive_unknown(&v.db().unwrap(), &[giro]).unwrap();
    import_with(
        &v,
        &fake_db_with(false, "UPDATE accounts SET refresh = 16 WHERE rowid = 1;"),
        |_| {},
    );
    assert!(archived_unix(&v, giro).is_some());
    assert!(archive_unknown(&v.db().unwrap()).unwrap().is_empty());
}

/// The fixture's Visa card (4711, no IBAN) on the comdirect login the import set up, marked by
/// step 38 (stamped 1_790_001_000_124) and then taken over by a fetch of the card `fetched`:
/// the bank's reference, still the number the import stored. Returns its id.
fn taken_over_card(v: &Vault, fetched: &str) -> i64 {
    import_with(v, &fake_db(), |o| o.create_connections = true);
    let visa = account_by_name(v, "Visa-Karte");
    let db = v.db().unwrap();
    db.execute(
        "UPDATE accounts SET archived_ms = 1790001000124, archive_unknown = 1 WHERE id = ?1",
        [visa.id],
    )
    .unwrap();
    let login = visa.connection_id.unwrap();
    let card = AccountKind::CreditCard;
    let adopted = adopt_account(&db, login, "card-1", "", fetched, "EUR", card, &[fetched]);
    assert_eq!(adopted.unwrap(), Some(visa.id), "{fetched}");
    visa.id
}

/// (archived_unix, archived_ms, marked) of an account.
fn archive_state(v: &Vault, id: i64) -> (Option<i64>, i64, bool) {
    v.db()
        .unwrap()
        .query_row(
            "SELECT archived_unix, archived_ms, archive_unknown != 0 FROM accounts WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

#[test]
fn a_marked_card_taken_over_by_its_number_takes_its_sources_state() {
    // #1691: no reference and no IBAN left, but the number names its own MoneyMoney card on
    // the login the import finds for it – also after a replacement card with a new number
    // took it over. Closed: archived just after the repair; open: known, stamp unchanged
    for fetched in ["5232000000004711", "5232000000008888"] {
        for closed in [true, false] {
            let v = vault();
            let card = taken_over_card(&v, fetched);
            let extra = if closed { CARD_CLOSED } else { "" };
            import_with(&v, &fake_db_with(false, extra), |_| {});
            let expected = match closed {
                true => (Some(1_790_001_000), 1_790_001_000_125, false),
                false => (None, 1_790_001_000_124, false),
            };
            assert_eq!(
                archive_state(&v, card),
                expected,
                "{fetched} closed: {closed}"
            );
        }
    }
}

/// #2607 review: an IBAN the user typed into the taken-over card is no IBAN of the bank:
/// the closed source still archives it.
#[test]
fn a_card_with_a_typed_iban_taken_over_by_its_number_takes_its_sources_state() {
    let v = vault();
    let card = taken_over_card(&v, "5232000000004711");
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET iban = 'DE02120300000000202051', iban_ms = 5 WHERE id = ?1",
            [card],
        )
        .unwrap();
    import_with(&v, &fake_db_with(false, CARD_CLOSED), |_| {});
    assert_eq!(
        archive_state(&v, card),
        (Some(1_790_001_000), 1_790_001_000_125, false)
    );
}

/// #2607 review: a fetched account with the bank's IBAN takes over an imported account
/// whose IBAN the user typed in only when the kind fits too: the typed one may belong to
/// another account. The same account (same kind) is still taken over.
#[test]
fn a_typed_iban_binds_only_an_imported_account_of_the_fetched_kind() {
    let (v, login, ids) = login_with_imported_depots(&["4711"]);
    let db = v.db().unwrap();
    db.execute(
        "UPDATE accounts SET kind = 'credit_card', iban = 'DE02120300000000202051', iban_ms = 5
          WHERE id = ?1",
        [ids[0]],
    )
    .unwrap();
    let fetch = |kind| {
        adopt_account(
            &db,
            login,
            "giro-1",
            "DE02 1203 0000 0000 2020 51",
            "",
            "EUR",
            kind,
            &[],
        )
        .unwrap()
    };
    assert_eq!(fetch(AccountKind::Checking), None, "another kind");
    assert_eq!(fetch(AccountKind::CreditCard), Some(ids[0]));
}

#[test]
fn a_card_number_two_sources_share_leaves_the_mark() {
    // MoneyMoney keeps a second card ending in 4711, masked: the number names no source
    let v = vault();
    let card = taken_over_card(&v, "5232000000004711");
    let second = "INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
                    VALUES (6, 1, 'XXXX XXXX XXXX 4711', '20041111', 0, '', 'EUR', 'Visa-Karte alt', 'Max Mustermann', 0, 3, 6, 0, 1, 'GEHEIM');";
    import_with(
        &v,
        &fake_db_with(false, &format!("{CARD_CLOSED} {second}")),
        |_| {},
    );
    assert_eq!(archive_state(&v, card), (None, 1_790_001_000_124, true));
}

#[test]
fn a_card_number_names_the_source_only_on_its_login_and_in_its_currency() {
    // the card in another currency, or on another login (the user chose it as target): not
    // the Visa card's own account, the closed source leaves state and mark alone
    for other_login in [false, true] {
        let v = vault();
        let card = taken_over_card(&v, "5232000000004711");
        let (login, currency) = if other_login {
            let other = v
                .add_bank_connection(ConnectorKind::AmazonVisa, String::new(), "visa".into())
                .unwrap();
            (other, "EUR")
        } else {
            (account_by_id(&v, card).connection_id.unwrap(), "USD")
        };
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET connection_id = ?2, currency = ?3 WHERE id = ?1",
                params![card, login, currency],
            )
            .unwrap();
        let r = try_import_with(&v, &fake_db_with(false, CARD_CLOSED), |o| {
            for c in o.accounts.iter_mut().filter(|c| c.mm_id == 2) {
                c.target_account_id = Some(card);
            }
        });
        // in another currency the import is refused before it writes anything (#1993)
        assert_eq!(r.is_err(), currency != "EUR", "other login: {other_login}");
        assert_eq!(
            archive_state(&v, card),
            (None, 1_790_001_000_124, true),
            "other login: {other_login}"
        );
    }
}

#[test]
fn a_card_on_a_login_the_import_set_up_another_way_takes_its_sources_state() {
    // the import connected the card's bank through the comdirect FinTS alternative or Enable
    // Banking, and that login's fetch took the marked card over by its number: still a login
    // the import links the bank to, so the preview proposes the card (#1935) and the closed
    // card is archived
    let c24 = "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage)
                 VALUES (30, 'DE', '50024024', 'c24-login', '', 'GEHEIM-30', 'C24 Bank', 'SYS', 'LS');
               INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
                 VALUES (30, 30, '1234567890', '50024024', 0, 'DE02 5002 4024 1234 5678 90', 'EUR', 'C24 Smartkonto', 'Max Mustermann', 0, 0, 30, 0, 0, 'GEHEIM'),
                        (31, 30, '5232 XXXX XXXX 4242', '50024024', 0, '', 'EUR', 'C24 Kreditkarte', 'Max Mustermann', 0, 3, 31, 0, 0, 'GEHEIM');";
    for (bank, mm_card, name, fetched, via) in [
        (
            1,
            2,
            "Visa-Karte",
            "5232000000004711",
            MoneyMoneyDbConnectionVia::FinTs,
        ),
        (
            30,
            31,
            "C24 Kreditkarte",
            "5232000000004242",
            MoneyMoneyDbConnectionVia::EnableBanking,
        ),
    ] {
        let v = vault();
        let path = fake_db_with(false, c24);
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        let way = p.banks.iter().find(|b| b.mm_id == bank).unwrap();
        let way = way.connection_options.iter().find(|o| o.via == via);
        let mut o = options_from(&p, true);
        o.bank_choices = vec![MoneyMoneyDbBankChoice {
            mm_bank_id: bank,
            connection: way.cloned(),
        }];
        v.import_moneymoney_database(path, PW.into(), o).unwrap();
        let card = account_by_name(&v, name);
        {
            let db = v.db().unwrap();
            db.execute(
                "UPDATE accounts SET archived_ms = 1790001000124, archive_unknown = 1 WHERE id = ?1",
                [card.id],
            )
            .unwrap();
            let login = card.connection_id.expect(name);
            let kind = AccountKind::CreditCard;
            let adopted = adopt_account(&db, login, "card-1", "", fetched, "EUR", kind, &[fetched]);
            assert_eq!(adopted.unwrap(), Some(card.id), "{name}");
        }
        let closed = format!("{c24} UPDATE accounts SET refresh = 19 WHERE rowid = {mm_card};");
        let p = v
            .preview_moneymoney_database(fake_db_with(false, &closed), PW.into(), None)
            .unwrap();
        let proposed = p.accounts.iter().find(|a| a.mm_id == mm_card).unwrap();
        assert_eq!(proposed.existing_account_id, Some(card.id), "{name}");
        import_with(&v, &fake_db_with(false, &closed), |_| {});
        assert_eq!(
            archive_state(&v, card.id),
            (Some(1_790_001_000), 1_790_001_000_125, false),
            "{name}"
        );
    }
}

#[test]
fn preview_never_guesses_a_card_number_synced_on_two_linked_logins() {
    // Hanseatic Bank's FinTS login and its Enable Banking login both sync a card with the number
    // MoneyMoney shows: the import links the bank to both, so neither is proposed (#1935)
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage)
           VALUES (40, 'DE', '12030000', 'hb-login', '', 'GEHEIM-40', 'Hanseatic Bank', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
           VALUES (41, 40, '5232 XXXX XXXX 4242', '12030000', 0, '', 'EUR', 'Hanseatic Kreditkarte', 'Max Mustermann', 0, 3, 41, 0, 0, 'GEHEIM');",
    );
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let ways = &p
        .banks
        .iter()
        .find(|b| b.mm_id == 40)
        .unwrap()
        .connection_options;
    let way = |via| ways.iter().find(|o| o.via == via).unwrap().clone();
    let own = way(MoneyMoneyDbConnectionVia::FinTs);
    let psd2 = way(MoneyMoneyDbConnectionVia::EnableBanking);
    let proposed = || {
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        p.accounts
            .iter()
            .find(|a| a.mm_id == 41)
            .unwrap()
            .existing_account_id
    };
    let mut cards = Vec::new();
    for (o, external_ref) in [(&psd2, "psd2-card"), (&own, "own-card")] {
        let db = v.db().unwrap();
        let (login, _) = Vault::add_bank_connection_keyed(
            &db,
            o.connector,
            &o.key,
            Some("12030000"),
            "Hanseatic Bank".into(),
            "hb-login".into(),
        )
        .unwrap();
        let gid = Vault::ensure_group(&db, "Karten", "creditcard", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
             VALUES (?1, ?2, ?3, ?3, '5232000000004242', 'EUR', 'credit_card')",
            params![login, gid, external_ref],
        )
        .unwrap();
        cards.push(db.last_insert_rowid());
        drop(db);
        if cards.len() == 1 {
            // one login: its card is proposed
            assert_eq!(proposed(), Some(cards[0]));
        }
    }
    assert_eq!(proposed(), None);
}

#[test]
fn preview_proposes_a_card_only_without_iban_and_in_its_currency() {
    // #1976: like `card_taken_over_from`, a card in another currency or with an IBAN is not the
    // MoneyMoney card, not even for a tie, on a linked login (Enable Banking) as on the own one
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage)
           VALUES (40, 'DE', '12030000', 'hb-login', '', 'GEHEIM-40', 'Hanseatic Bank', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
           VALUES (41, 40, '5232 XXXX XXXX 4242', '12030000', 0, '', 'EUR', 'Hanseatic Kreditkarte', 'Max Mustermann', 0, 3, 41, 0, 0, 'GEHEIM');",
    );
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    let psd2 = p.banks.iter().find(|b| b.mm_id == 40).unwrap();
    let psd2 = psd2
        .connection_options
        .iter()
        .find(|o| o.via == MoneyMoneyDbConnectionVia::EnableBanking)
        .unwrap();
    let (login, gid) = {
        let db = v.db().unwrap();
        let (login, _) = Vault::add_bank_connection_keyed(
            &db,
            psd2.connector,
            &psd2.key,
            Some("12030000"),
            "Hanseatic Bank".into(),
            "hb-login".into(),
        )
        .unwrap();
        (
            login,
            Vault::ensure_group(&db, "Karten", "creditcard", 1).unwrap(),
        )
    };
    let card = |name: &str, currency: &str, iban: &str| -> i64 {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, iban, kind)
             VALUES (?1, ?2, ?3, ?3, '5232000000004242', ?4, ?5, 'credit_card')",
            params![login, gid, name, currency, iban],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    card("usd-card", "usd", "");
    card("iban-card", "EUR", "DE02 1203 0000 0000 4242 42");
    let proposed = || {
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        p.accounts
            .iter()
            .find(|a| a.mm_id == 41)
            .unwrap()
            .existing_account_id
    };
    assert_eq!(proposed(), None);
    let eur = card("eur-card", "EUR", "");
    // neither other card ties with it
    assert_eq!(proposed(), Some(eur));
}

/// Device A imported the fixture and step 38 marked its Girokonto; device B has it from A by
/// merge. Returns (A, B, Girokonto on A, Girokonto on B).
fn repaired_on_two_devices() -> (Arc<Vault>, Arc<Vault>, i64, i64) {
    let (a, b) = (vault(), vault());
    import_with(&a, &fake_db(), |_| {});
    let giro_of = |v: &Vault| -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT id FROM accounts WHERE external_ref LIKE 'moneymoney-db:1:%'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    let giro = giro_of(&a);
    // what step 38 leaves
    a.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET archived_ms = 1790001000124, archive_unknown = 1 WHERE id = ?1",
            [giro],
        )
        .unwrap();
    b.merge_other_vault(a.file_path(), vec![7u8; 32]).unwrap();
    let giro_b = giro_of(&b);
    (a, b, giro, giro_b)
}

#[test]
fn a_choice_made_after_the_repair_wins_over_an_import_on_another_device() {
    // B keeps the account active on purpose; A imports MoneyMoney's "closed" before it has
    // that choice. A's archive is stamped just after the repair, so B's choice wins on both
    let (a, b, giro, giro_b) = repaired_on_two_devices();
    b.set_account_archived(giro_b, false).unwrap();
    import_with(
        &a,
        &fake_db_with(false, "UPDATE accounts SET refresh = 16 WHERE rowid = 1;"),
        |_| {},
    );
    assert!(archived_unix(&a, giro).is_some());
    a.merge_other_vault(b.file_path(), vec![7u8; 32]).unwrap();
    b.merge_other_vault(a.file_path(), vec![7u8; 32]).unwrap();
    for (v, id) in [(&a, giro), (&b, giro_b)] {
        assert_eq!(archived_unix(v, id), None);
        assert!(archive_unknown(&v.db().unwrap()).unwrap().is_empty());
    }
}

#[test]
fn a_device_that_gets_a_repaired_account_by_sync_takes_its_sources_state() {
    // #1591: the repair ran on A only, B gets the account through the vault merge with its mark;
    // B's import gives it MoneyMoney's state, and the merge carries that back to A (found open:
    // same stamp as the repair, the known state wins)
    for closed in [true, false] {
        let (a, b, giro, giro_b) = repaired_on_two_devices();
        assert_eq!(archive_unknown(&b.db().unwrap()).unwrap(), vec![giro_b]);
        let extra = if closed {
            "UPDATE accounts SET refresh = 16 WHERE rowid = 1;"
        } else {
            ""
        };
        import_with(&b, &fake_db_with(false, extra), |_| {});
        a.merge_other_vault(b.file_path(), vec![7u8; 32]).unwrap();
        for (v, id) in [(&a, giro), (&b, giro_b)] {
            assert_eq!(archived_unix(v, id).is_some(), closed, "closed: {closed}");
            assert!(
                archive_unknown(&v.db().unwrap()).unwrap().is_empty(),
                "closed: {closed}"
            );
        }
    }
}

#[test]
fn external_refs_never_change() {
    // Imported accounts are matched again by this ref on the next import.
    assert_eq!(fnv("12345678|0532013000"), "663cb359");
}

#[test]
fn own_api_banks_without_fints_entry_map_by_name() {
    let extra = "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, server, systemid, local_storage) \
             VALUES (4, 'DE', '77777777', 'max.m', 'max.m', 'GEHEIM-4', 'Alte Leipziger Bauspar', '', 'SYS', 'LS');
             INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, server, systemid, local_storage) \
             VALUES (5, 'DE', '77777777', 'max.m', 'max.m', 'GEHEIM-5', 'Ford Money Tagesgeld', '', 'SYS', 'LS');
             INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) \
             VALUES (5, 4, 'A4', '', 0, '', 'EUR', 'AlteLeipziger-Konto', 'Max', 1, 0, 5, 0, 1, 'GEHEIM');
             INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, server, systemid, local_storage) \
             VALUES (6, 'DE', '77777777', 'max.m', 'max.m', 'GEHEIM-6', 'Opel Direktbank', '', 'SYS', 'LS');
             INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) \
             VALUES (6, 5, 'A5', '', 0, '', 'EUR', 'Ford-Konto', 'Max', 0, 0, 6, 0, 1, 'GEHEIM');
             INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, server, systemid, local_storage) \
             VALUES (8, 'DE', '77777777', 'max.m', 'max.m', 'GEHEIM-8', 'Advanzia Bank', '', 'SYS', 'LS');
             INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) \
             VALUES (9, 8, 'A9', '', 0, '', 'EUR', 'Advanzia-Karte', 'Max', 0, 0, 9, 0, 1, 'GEHEIM');
             INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, server, systemid, local_storage) \
             VALUES (7, 'DE', '77777777', 'max.m', 'max.m', 'GEHEIM-7', 'Opel Direktbank Tagesgeld', '', 'SYS', 'LS');
             INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred) \
             VALUES (7, 6, 'A6', '', 0, '', 'EUR', 'Opel-Konto', 'Max', 0, 0, 7, 0, 1, 'GEHEIM');";
    let path = fake_db_with(false, extra);
    let v = vault();
    let p = v
        .preview_moneymoney_database(path, PW.into(), None)
        .unwrap();
    let kind_of = |name: &str| p.banks.iter().find(|b| b.name == name).unwrap().connector;
    assert_eq!(
        kind_of("Alte Leipziger Bauspar"),
        Some(ConnectorKind::AlteLeipziger)
    );
    assert_eq!(
        kind_of("Ford Money Tagesgeld"),
        Some(ConnectorKind::FordMoney)
    );
    assert_eq!(
        kind_of("Opel Direktbank"),
        Some(ConnectorKind::OpelDirektbank)
    );
    assert_eq!(
        kind_of("Opel Direktbank Tagesgeld"),
        Some(ConnectorKind::OpelDirektbank)
    );
    assert_eq!(kind_of("Advanzia Bank"), Some(ConnectorKind::Advanzia));
    // ohne Treffer bleibt None (PSD2-Vorschlag), wie die Muster-Sparkasse
    // ohne Verbindungsdaten
    let sparkasse = p.banks.iter().find(|b| b.mm_id == 3).unwrap();
    assert_eq!(sparkasse.connector, None);
}

#[test]
fn adopt_account_reuses_imported_trade_republic_checking_account_without_iban() {
    let _p_dir = crate::test_support::TempDir::new("girocrab-tr-1114");
    let v = Vault::open(
        _p_dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let conn_id = v
        .add_bank_connection(
            ConnectorKind::TradeRepublic,
            String::new(),
            "+491701234567".into(),
        )
        .unwrap();
    {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Girokonten", "banknote", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, iban, currency, kind, balance_cents, balance_date, sf_symbol, sort_order, created_ms)
             VALUES (?1, ?2, 'moneymoney-db:tr-cash-1', 'Verrechnungskonto', 'Trade Republic', 'DE02100123450000000001', 'EUR', 'checking', 12345, '2026-11-18', 'banknote', 1, 1000)",
            params![conn_id, gid],
        )
        .unwrap();
        let adopted = super::adopt_account(
            &db,
            conn_id,
            "tr:cash",
            "",
            "",
            "EUR",
            AccountKind::Checking,
            &[],
        )
        .unwrap();
        assert!(
            adopted.is_some(),
            "imported TR checking account must be adopted"
        );
        let ext: String = db
            .query_row(
                "SELECT external_ref FROM accounts WHERE id = ?1",
                params![adopted.unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ext, "tr:cash");
    }
}

#[test]
fn adopt_account_reuses_imported_scalable_checking_account_without_iban() {
    let _p_dir = crate::test_support::TempDir::new("girocrab-sc-adopt");
    let v = Vault::open(
        _p_dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let conn_id = v
        .add_bank_connection(
            ConnectorKind::ScalableCapital,
            String::new(),
            "user@example.org".into(),
        )
        .unwrap();
    {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Girokonten", "banknote", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, iban, currency, kind, balance_cents, balance_date, sf_symbol, sort_order, created_ms)
             VALUES (?1, ?2, 'moneymoney-db:sc-cash-1', 'Verrechnungskonto', 'Scalable Capital', 'DE02100123450000000001', 'EUR', 'checking', 12345, '2026-11-18', 'banknote', 1, 1000)",
            params![conn_id, gid],
        )
        .unwrap();
        let adopted = super::adopt_account(
            &db,
            conn_id,
            "sc:cash:portfolio",
            "",
            "",
            "EUR",
            AccountKind::Checking,
            &["sc:cash:portfolio"],
        )
        .unwrap();
        assert!(
            adopted.is_some(),
            "imported Scalable checking account must be adopted"
        );
        let ext: String = db
            .query_row(
                "SELECT external_ref FROM accounts WHERE id = ?1",
                params![adopted.unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ext, "sc:cash:portfolio");
    }
}

/// Imported depots (no IBAN) with these numbers on a fresh quirion login.
fn login_with_imported_depots(numbers: &[&str]) -> (Arc<Vault>, i64, Vec<i64>) {
    let v = vault();
    let login = v
        .add_bank_connection(
            ConnectorKind::Quirion,
            String::new(),
            "nutzer@example.org".into(),
        )
        .unwrap();
    let ids = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Depots", "chart.line.uptrend.xyaxis", 1).unwrap();
        numbers
            .iter()
            .enumerate()
            .map(|(i, number)| {
                db.execute(
                    "INSERT INTO accounts(connection_id, group_id, external_ref, name, account_number, currency, kind)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'EUR', 'brokerage')",
                    params![
                        login,
                        gid,
                        format!("moneymoney-db:dep-{i}"),
                        format!("Depot {i}"),
                        *number
                    ],
                )
                .unwrap();
                db.last_insert_rowid()
            })
            .collect()
    };
    (v, login, ids)
}

#[test]
fn bitpanda_wallets_adopt_the_imported_cash_accounts_by_currency() {
    // MoneyMoney's import files "Bitpanda Cash (EUR)" as cash (its name); the
    // connector reports the wallet as a checking account. Two wallets: the
    // currency decides, the depot finds the imported depot.
    let _p_dir = crate::test_support::TempDir::new("girocrab-bitpanda-adopt");
    let v = Vault::open(
        _p_dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let conn_id = v
        .add_bank_connection(ConnectorKind::Bitpanda, String::new(), String::new())
        .unwrap();
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Krypto", "bitcoinsign.circle", 1).unwrap();
    for (ext, name, currency, kind) in [
        ("moneymoney-db:bp-eur", "Bitpanda Cash (EUR)", "EUR", "cash"),
        ("moneymoney-db:bp-usd", "Bitpanda Cash (USD)", "USD", "cash"),
        (
            "moneymoney-db:bp-depot",
            "Bitpanda Depot",
            "EUR",
            "brokerage",
        ),
    ] {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, iban, currency, kind, balance_cents, balance_date, sf_symbol, sort_order, created_ms)
             VALUES (?1, ?2, ?3, ?4, 'Bitpanda', '', ?5, ?6, 0, '2026-11-01', 'banknote', 1, 1000)",
            params![conn_id, gid, ext, name, currency, kind],
        )
        .unwrap();
    }
    let adopt = |ext: &str, currency: &str, kind: AccountKind| {
        let id = super::adopt_account(&db, conn_id, ext, "", "", currency, kind, &[]).unwrap();
        id.map(|id| {
            db.query_row(
                "SELECT name FROM accounts WHERE id = ?1",
                params![id],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
        })
    };
    assert_eq!(
        adopt("bitpanda:fiat:USD", "USD", AccountKind::Checking).as_deref(),
        Some("Bitpanda Cash (USD)")
    );
    assert_eq!(
        adopt("bitpanda:fiat:EUR", "EUR", AccountKind::Checking).as_deref(),
        Some("Bitpanda Cash (EUR)")
    );
    assert_eq!(
        adopt("bitpanda:depot", "EUR", AccountKind::Brokerage).as_deref(),
        Some("Bitpanda Depot")
    );
    // other connectors still need the same kind: a cash account is no checking account
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, iban, currency, kind, balance_cents, balance_date, sf_symbol, sort_order, created_ms)
         VALUES (?1, ?2, 'moneymoney-db:bp-chf', 'Bitpanda Cash (CHF)', 'Bitpanda', '', 'CHF', 'cash', 0, '2026-11-01', 'banknote', 1, 1000)",
        params![conn_id, gid],
    )
    .unwrap();
    assert_eq!(adopt("other:chf", "CHF", AccountKind::Checking), None);
}

/// #2112: a depot number matches without leading zeros and spaces, never when
/// nothing but zeros is left.
#[test]
fn depot_numbers_compare_by_digits_without_leading_zeros() {
    let adopt = |db: &rusqlite::Connection,
                 login: i64,
                 external_ref: &str,
                 number: &str,
                 fetched: &[&str]| {
        adopt_account(
            db,
            login,
            external_ref,
            "",
            number,
            "EUR",
            AccountKind::Brokerage,
            fetched,
        )
        .unwrap()
    };
    let (v, login, ids) = login_with_imported_depots(&["0012345678", "998 877 66"]);
    let db = v.db().unwrap();
    let fetched = ["99887766", "12345678"];
    assert_eq!(
        adopt(&db, login, "depot:1", "99887766", &fetched),
        Some(ids[1])
    );
    assert_eq!(
        adopt(&db, login, "depot:2", "12345678", &fetched),
        Some(ids[0])
    );
    drop(db);
    let (v, login, _) = login_with_imported_depots(&["000"]);
    let db = v.db().unwrap();
    let fetched = ["0", "11112222"];
    assert_eq!(adopt(&db, login, "depot:1", "0", &fetched), None);
}

/// #2112: several depots on a login are matched by their number, never handed
/// to whichever is fetched first; one to one stays as it was.
#[test]
fn depots_without_iban_are_adopted_by_their_number() {
    let adopt = |db: &rusqlite::Connection,
                 login: i64,
                 external_ref: &str,
                 number: &str,
                 fetched: &[&str]| {
        adopt_account(
            db,
            login,
            external_ref,
            "",
            number,
            "EUR",
            AccountKind::Brokerage,
            fetched,
        )
        .unwrap()
    };
    // one imported, two fetched: only the one with its number takes it over
    let (v, login, ids) = login_with_imported_depots(&["0012345678"]);
    let db = v.db().unwrap();
    let fetched = ["87654321", "12345678"];
    assert_eq!(adopt(&db, login, "depot:1", "87654321", &fetched), None);
    assert_eq!(
        adopt(&db, login, "depot:2", "12345678", &fetched),
        Some(ids[0])
    );
    drop(db);
    // one imported, two fetched, no number fits: nothing is taken over
    let (v, login, _) = login_with_imported_depots(&["4711"]);
    let db = v.db().unwrap();
    let fetched = ["11112222", "33334444"];
    assert_eq!(adopt(&db, login, "depot:1", "11112222", &fetched), None);
    assert_eq!(adopt(&db, login, "depot:2", "33334444", &fetched), None);
    drop(db);
    // two imported, two fetched: each its own, whatever the order
    let (v, login, ids) = login_with_imported_depots(&["11112222", "33334444"]);
    let db = v.db().unwrap();
    let fetched = ["33334444", "11112222"];
    assert_eq!(
        adopt(&db, login, "depot:1", "33334444", &fetched),
        Some(ids[1])
    );
    assert_eq!(
        adopt(&db, login, "depot:2", "11112222", &fetched),
        Some(ids[0])
    );
    drop(db);
    // two imported, one fetched, no number fits: no guess either
    let (v, login, _) = login_with_imported_depots(&["4711", "5822"]);
    let db = v.db().unwrap();
    assert_eq!(adopt(&db, login, "depot:1", "9988", &["9988"]), None);
    drop(db);
    // one imported, one fetched: taken over as before, whatever its number
    let (v, login, ids) = login_with_imported_depots(&["4711"]);
    let db = v.db().unwrap();
    assert_eq!(
        adopt(&db, login, "depot:1", "99887766", &["99887766"]),
        Some(ids[0])
    );
}

/// #2607 review: an IBAN typed in on another device (synced before the first
/// fetch) is no IBAN of the bank: the fetched depot without IBAN still takes
/// the imported one over by its number.
#[test]
fn a_typed_iban_does_not_keep_the_first_fetch_from_adopting_the_depot() {
    let (v, login, ids) = login_with_imported_depots(&["0012345678"]);
    let db = v.db().unwrap();
    db.execute(
        "UPDATE accounts SET iban = 'DE02120300000000202051', iban_ms = 5 WHERE id = ?1",
        [ids[0]],
    )
    .unwrap();
    let adopted = adopt_account(
        &db,
        login,
        "depot:1",
        "",
        "12345678",
        "EUR",
        AccountKind::Brokerage,
        &["12345678", "87654321"],
    )
    .unwrap();
    assert_eq!(adopted, Some(ids[0]));
}

/// #2112 through the first fetch: two depots, the imported one fits neither
/// number, so it keeps its history to itself.
#[test]
fn first_fetch_with_two_depots_does_not_guess_the_imported_one() {
    let (v, login, ids) = login_with_imported_depots(&["4711"]);
    // an unlinked depot of the same bank: the name fallback must not guess either
    let unlinked = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, iban, currency, kind, balance_cents, balance_date, sf_symbol, sort_order, created_ms)
             SELECT NULL, group_id, 'manual:altes-depot', 'Altes Depot', bank_name, '', 'EUR', kind, 0, '2026-11-20', sf_symbol, 2, 1000
             FROM accounts WHERE id = ?1",
            params![ids[0]],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let depot = |external_ref: &str, number: &str| crate::connectors::RemoteAccount {
        external_ref: external_ref.into(),
        name: external_ref.into(),
        owner: "Max Mustermann".into(),
        iban: String::new(),
        account_number: number.into(),
        currency: "EUR".into(),
        kind: AccountKind::Brokerage,
        balance_cents: 100,
        balance_date: "2026-11-20".into(),
    };
    crate::connectors::store_fetch(
        &v,
        ConnectorKind::Quirion,
        login,
        crate::connectors::FetchResult {
            accounts: vec![depot("depot:1", "11112222"), depot("depot:2", "33334444")],
            ..Default::default()
        },
    )
    .unwrap();
    let db = v.db().unwrap();
    let external_ref: String = db
        .query_row(
            "SELECT external_ref FROM accounts WHERE id = ?1",
            params![ids[0]],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(external_ref, "moneymoney-db:dep-0");
    let linked: Option<i64> = db
        .query_row(
            "SELECT connection_id FROM accounts WHERE id = ?1",
            params![unlinked],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(linked, None);
}

/// An imported PayPal account (payment service, EUR, no IBAN) on `connection`.
fn imported_paypal(db: &rusqlite::Connection, connection: i64, mm_id: &str) -> i64 {
    let gid = Vault::ensure_group(db, "Zahlungsdienste", "creditcard", 1).unwrap();
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, iban, currency, kind, balance_cents, balance_date, sf_symbol, sort_order, created_ms)
         VALUES (?1, ?2, ?3, 'PayPal', 'PayPal', '', 'EUR', 'payment_service', 1000, '2026-11-20', 'creditcard', 1, 1000)",
        params![connection, gid, format!("moneymoney-db:{mm_id}")],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn enable_banking_login(db: &rusqlite::Connection, bank: &str, login: &str) -> i64 {
    Vault::add_bank_connection_keyed(
        db,
        ConnectorKind::EnableBanking,
        &ConnectorKind::enable_banking_key("DE", bank),
        None,
        bank.to_string(),
        login.to_string(),
    )
    .unwrap()
    .0
}

fn adopt_paypal(db: &rusqlite::Connection, connection: i64, currency: &str) -> Option<i64> {
    super::adopt_account(
        db,
        connection,
        &format!("eb:paypal-{currency}"),
        "",
        "",
        currency,
        AccountKind::PaymentService,
        &[],
    )
    .unwrap()
}

#[test]
fn paypal_through_enable_banking_adopts_the_import_of_the_direct_login() {
    // #834: the import put PayPal on a direct login; the user sets PayPal up
    // through Enable Banking instead, and its first fetch takes the account over
    let _dir = crate::test_support::TempDir::new("girocrab-paypal-834");
    let v = Vault::open(
        _dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let direct = v
        .add_bank_connection(
            ConnectorKind::PayPal,
            String::new(),
            "erika@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    let imported = imported_paypal(&db, direct, "pp-1");
    let eb = enable_banking_login(&db, "PayPal", "Privat");
    // another currency of the same PayPal account is another account
    assert_eq!(adopt_paypal(&db, eb, "USD"), None);
    assert_eq!(adopt_paypal(&db, eb, "EUR"), Some(imported));
    let (connection, ext): (i64, String) = db
        .query_row(
            "SELECT connection_id, external_ref FROM accounts WHERE id = ?1",
            params![imported],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((connection, ext.as_str()), (eb, "eb:paypal-EUR"));
}

#[test]
fn own_import_wins_over_an_unsynced_twin_login() {
    let _dir = crate::test_support::TempDir::new("girocrab-paypal-834d");
    let v = Vault::open(
        _dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let direct = v
        .add_bank_connection(
            ConnectorKind::PayPal,
            String::new(),
            "erika@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    imported_paypal(&db, direct, "pp-1");
    let eb = enable_banking_login(&db, "PayPal", "Privat");
    let own = imported_paypal(&db, eb, "pp-own");
    assert_eq!(adopt_paypal(&db, eb, "EUR"), Some(own));
}

#[test]
fn imports_of_used_or_unrelated_logins_are_not_taken_over() {
    let _dir = crate::test_support::TempDir::new("girocrab-paypal-834b");
    let v = Vault::open(
        _dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let direct = v
        .add_bank_connection(
            ConnectorKind::PayPal,
            String::new(),
            "erika@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    imported_paypal(&db, direct, "pp-1");
    // another bank through Enable Banking never takes a PayPal account
    let c24 = enable_banking_login(&db, "C24", "Konto");
    assert_eq!(adopt_paypal(&db, c24, "EUR"), None);
    // the direct login already synced: its accounts are in use
    db.execute(
        "UPDATE bank_connections SET last_sync_unix = 1 WHERE id = ?1",
        params![direct],
    )
    .unwrap();
    let eb = enable_banking_login(&db, "PayPal", "Privat");
    assert_eq!(adopt_paypal(&db, eb, "EUR"), None);
}

#[test]
fn two_imported_paypal_logins_are_never_guessed() {
    let _dir = crate::test_support::TempDir::new("girocrab-paypal-834c");
    let v = Vault::open(
        _dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let a = v
        .add_bank_connection(
            ConnectorKind::PayPal,
            String::new(),
            "erika@example.org".into(),
        )
        .unwrap();
    let b = v
        .add_bank_connection(
            ConnectorKind::PayPal,
            String::new(),
            "max@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    imported_paypal(&db, a, "pp-1");
    imported_paypal(&db, b, "pp-2");
    let eb = enable_banking_login(&db, "PayPal", "Privat");
    assert_eq!(adopt_paypal(&db, eb, "EUR"), None);
}

/// Visa-Karte closed in MoneyMoney (bit 16 of `refresh`, the low bits are its
/// refresh settings), Girokonto open.
const CARD_CLOSED: &str = "UPDATE accounts SET refresh = 19 WHERE rowid = 2;
     UPDATE accounts SET refresh = 3 WHERE rowid = 1;";

#[test]
fn account_with_a_cancelled_refresh_is_imported_active() {
    // #998: `cancel_tsp` is when MoneyMoney's last refresh of the account was
    // cancelled (next to `error_tsp`, `balance_tsp` …), e.g. a TAN not confirmed
    // after the start-up refresh. Such an account is in use, not closed.
    let v = vault();
    import_with(
        &v,
        &fake_db_with(
            false,
            "UPDATE accounts SET cancel_tsp = 1700000000 WHERE rowid IN (1, 2);",
        ),
        |_| {},
    );
    for name in ["Girokonto", "Visa-Karte"] {
        let a = account_by_name(&v, name);
        assert!(a.archived_unix.is_none(), "{name}");
        assert!(a.in_total, "{name}");
    }
}

#[test]
fn account_closed_in_moneymoney_is_imported_archived() {
    let v = vault();
    import_with(&v, &fake_db_with(false, CARD_CLOSED), |_| {});
    let card = account_by_name(&v, "Visa-Karte");
    assert!(card.archived_unix.is_some());
    assert!(!card.in_total);
    assert!(!bookings(&v, card.id).is_empty(), "bookings imported");
    assert!(account_by_name(&v, "Girokonto").archived_unix.is_none());
    // time and stamp from the same second, like an archive in the app: the import of
    // v0.8.5 left an older time next to a newer stamp (#998)
    let (unix, ms): (i64, i64) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT archived_unix, archived_ms FROM accounts WHERE id = ?1",
            [card.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(unix, ms / 1000, "{unix} {ms}");
}

#[test]
fn reimport_keeps_the_archive_state_of_existing_accounts() {
    // #890: the state in GiroCrab is the user's choice, whatever MoneyMoney says
    let v = vault();
    import_with(&v, &fake_db(), |_| {});
    let card = account_by_name(&v, "Visa-Karte").id;
    v.set_account_archived(account_by_name(&v, "Girokonto").id, true)
        .unwrap();
    import_with(&v, &fake_db_with(false, CARD_CLOSED), |_| {});
    let again = account_by_name(&v, "Visa-Karte");
    assert_eq!(again.id, card);
    assert!(again.archived_unix.is_none());
    assert!(account_by_name(&v, "Girokonto").archived_unix.is_some());
}

#[test]
fn deleted_closed_account_comes_back_archived() {
    // A fresh import of a closed source account starts archived.
    let v = vault();
    import_with(&v, &fake_db_with(false, CARD_CLOSED), |_| {});
    let card = account_by_name(&v, "Visa-Karte").id;
    v.delete_account(card).unwrap();
    import_with(&v, &fake_db_with(false, CARD_CLOSED), |_| {});
    let revived = account_by_name(&v, "Visa-Karte");
    assert_ne!(revived.id, card);
    assert!(revived.archived_unix.is_some());
    assert!(!bookings(&v, revived.id).is_empty());
}

#[test]
fn accounts_the_repair_reactivated_take_moneymoney_state_on_the_next_import() {
    // #998 step 38 cannot tell a closed account: the next import can
    let v = vault();
    import_with(&v, &fake_db(), |_| {});
    let giro = account_by_name(&v, "Girokonto").id;
    let card = account_by_name(&v, "Visa-Karte").id;
    note_archive_unknown(&v.db().unwrap(), &[giro, card]).unwrap();
    import_with(&v, &fake_db_with(false, CARD_CLOSED), |_| {});
    assert!(account_by_name(&v, "Visa-Karte").archived_unix.is_some());
    assert!(account_by_name(&v, "Girokonto").archived_unix.is_none());
    assert!(archive_unknown(&v.db().unwrap()).unwrap().is_empty());
    // from now on the user's choice stays (#890)
    v.set_account_archived(card, false).unwrap();
    import_with(&v, &fake_db_with(false, CARD_CLOSED), |_| {});
    assert!(account_by_name(&v, "Visa-Karte").archived_unix.is_none());
}

#[test]
fn the_users_archive_choice_ends_the_repair_note() {
    // #890 after the #998 repair: once the user decides, the next import keeps it
    let v = vault();
    import_with(&v, &fake_db(), |_| {});
    let card = account_by_name(&v, "Visa-Karte").id;
    note_archive_unknown(&v.db().unwrap(), &[card]).unwrap();
    v.set_account_archived(card, false).unwrap();
    assert!(archive_unknown(&v.db().unwrap()).unwrap().is_empty());
    import_with(&v, &fake_db_with(false, CARD_CLOSED), |_| {});
    assert!(account_by_name(&v, "Visa-Karte").archived_unix.is_none());
}

#[test]
fn archiving_an_archived_account_keeps_its_time_and_stamp() {
    // otherwise the old time next to a new stamp looks like the #998 pattern
    let v = vault();
    import_with(&v, &fake_db(), |_| {});
    let card = account_by_name(&v, "Visa-Karte").id;
    let pair = || -> (Option<i64>, i64) {
        v.db()
            .unwrap()
            .query_row(
                "SELECT archived_unix, archived_ms FROM accounts WHERE id = ?1",
                [card],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    v.set_account_archived(card, true).unwrap();
    // an archive from a minute ago
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET archived_unix = archived_unix - 60, archived_ms = archived_ms - 60000 WHERE id = ?1",
            [card],
        )
        .unwrap();
    let first = pair();
    assert!(first.0.is_some());
    v.set_account_archived(card, true).unwrap();
    assert_eq!(pair(), first);
    v.set_account_archived(card, false).unwrap();
    assert_eq!(pair().0, None);
    assert!(pair().1 >= first.1);
}

/// #1002: a fixed-term deposit is told from a savings account by its name.
#[test]
fn suggests_time_deposit_for_festgeld_names() {
    let bank_named = |name: &str| SrcBank {
        name: name.into(),
        ..SrcBank::default()
    };
    let kind = |name: &str| {
        let mut a = src_acc(1, "123", "50050201", "", "EUR");
        a.name = name.into();
        suggest_kind(&a, Some(&bank_named("Testbank")))
    };
    assert_eq!(kind("Festgeld 12 Monate"), AccountKind::TimeDeposit);
    assert_eq!(kind("Termingeldkonto"), AccountKind::TimeDeposit);
    assert_eq!(kind("Tagesgeld"), AccountKind::Savings);
    // the bank name must not turn a Festgeld into a card
    let mut a = src_acc(1, "123", "50050201", "", "EUR");
    a.name = "Festgeld 12 Monate".into();
    assert_eq!(
        suggest_kind(&a, Some(&bank_named("American Express"))),
        AccountKind::TimeDeposit
    );
    assert_eq!(kind("Girokonto"), AccountKind::Checking);
}

/// Two categories of the database on one path (also when only the case
/// differs) name no single category: the preview lists the path, the import
/// with categories stores nothing, and one without them works (#1992).
#[test]
fn ambiguous_database_categories_stop_the_import() {
    let path = fake_db_with(
        false,
        "INSERT INTO categories (rowid, name, type, group_key, sort) VALUES
           (6, 'supermarkt', 1, 1, 2),  -- Haushalt › Supermarkt in other case
           (7, 'Strom', 1, 3, 2);       -- Wohnen › Nebenkosten › Strom again",
    );
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(
        p.ambiguous_category_paths,
        ["Haushalt › Supermarkt", "Wohnen › Nebenkosten › Strom"]
    );
    let err = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("Kategorien: Haushalt › Supermarkt, Wohnen › Nebenkosten › Strom."),
        "{err}"
    );
    assert!(v.list_accounts().unwrap().is_empty(), "nothing is stored");
    assert!(v.list_categories(None, None).unwrap().is_empty());

    let mut o = options_from(&p, false);
    o.import_categories = false;
    let r = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert!(r.bookings_new > 0);
}

/// #2229: a category and a group sharing a path are ambiguous, even if the
/// category is hidden from diagrams, case differs, or the group is empty.
#[test]
fn categories_named_like_groups_stop_the_import() {
    for (name, parent, expected) in [
        ("Haushalt", 0, "Haushalt"),
        ("haushalt", 0, "haushalt"),
        ("LEER", 2, "Wohnen › LEER"),
    ] {
        let path = fake_db_with(
            false,
            &format!(
                "ALTER TABLE categories ADD COLUMN showInDiagrams INTEGER DEFAULT 1;
                 INSERT INTO category_groups (rowid, name, group_key, sort)
                   VALUES (9, 'Leer', 2, 2);
                 INSERT INTO categories (rowid, name, type, group_key, sort, showInDiagrams) VALUES
                   (8, '{name}', 1, {parent}, 99, 0),
                   (9, 'Haushalt', 1, 2, 99, 1);
                 UPDATE transactions SET category_key = 8 WHERE rowid = 2;"
            ),
        );
        let v = vault();
        v.seed_starter_categories().unwrap();
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        assert!(p.replaces_starter_categories);
        assert_eq!(p.ambiguous_category_paths, [expected]);

        let mut options = options_from(&p, false);
        let err = v
            .import_moneymoney_database(path.clone(), PW.into(), options.clone())
            .unwrap_err()
            .to_string();
        assert!(err.contains(&format!("Kategorien: {expected}.")), "{err}");
        assert!(v.list_accounts().unwrap().is_empty());
        assert!(
            v.list_transactions(BookingFilter::default())
                .unwrap()
                .transactions
                .is_empty()
        );
        {
            let db = v.db().unwrap();
            assert!(crate::demo::is_untouched_starter(&db).unwrap());
        }

        options.import_categories = false;
        let result = v
            .import_moneymoney_database(path, PW.into(), options)
            .unwrap();
        assert!(result.accounts_created > 0);
        assert!(result.bookings_new > 0);
        assert_eq!(result.categories_created, 0);
    }
}

/// When the reader keeps only the last 32 ancestors, the import can create
/// a root group whose source path is nested.
#[test]
fn truncated_category_group_prefix_is_ambiguous() {
    let path = fake_db_with(
        false,
        "WITH RECURSIVE nested(id) AS (
             VALUES (100)
             UNION ALL SELECT id + 1 FROM nested WHERE id < 132
         )
         INSERT INTO category_groups (rowid, name, group_key, sort)
         SELECT id, 'Gruppe ' || (id - 99), CASE WHEN id = 100 THEN 0 ELSE id - 1 END, 1
         FROM nested;
         ALTER TABLE categories ADD COLUMN showInDiagrams INTEGER DEFAULT 1;
         INSERT INTO categories (rowid, name, type, group_key, sort, showInDiagrams) VALUES
           (8, 'Gruppe 2', 1, 0, 99, 0),
           (9, 'Ausgabe', 1, 132, 1, 1);",
    );
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.ambiguous_category_paths, ["Gruppe 2"]);

    let err = v
        .import_moneymoney_database(path, PW.into(), options_from(&p, false))
        .unwrap_err()
        .to_string();
    assert!(err.contains("Kategorien: Gruppe 2."), "{err}");
    assert!(v.list_categories(None, None).unwrap().is_empty());
}

/// Vault categories whose names differ only in case: the import cannot tell
/// which one a path means while the vault keeps its tree (#1992).
#[test]
fn case_only_twins_in_the_vault_are_ambiguous() {
    let v = vault();
    // bookings first, so the vault keeps its tree
    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    o.import_categories = false;
    v.import_moneymoney_database(fake_db(), PW.into(), o)
        .unwrap();
    let own = v
        .create_category("haushalt".into(), None, "tag".into(), "#123456".into())
        .unwrap();
    let twin = v
        .create_category("HAUSHALT".into(), None, "tag".into(), "#123456".into())
        .unwrap();

    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    assert!(!p.replaces_starter_categories);
    assert_eq!(p.ambiguous_category_paths, ["Haushalt"]);
    let err = v
        .import_moneymoney_database(fake_db(), PW.into(), options_from(&p, false))
        .unwrap_err()
        .to_string();
    assert!(err.contains("Kategorien: Haushalt."), "{err}");
    assert_eq!(v.list_categories(None, None).unwrap().len(), 2);

    // a distinct name resolves it: the path finds the one category left
    v.update_category(
        twin,
        "Haushalt 2".into(),
        None,
        "tag".into(),
        "#123456".into(),
    )
    .unwrap();
    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    assert!(p.ambiguous_category_paths.is_empty());
    v.import_moneymoney_database(fake_db(), PW.into(), options_from(&p, false))
        .unwrap();
    let cats = v.list_categories(None, None).unwrap();
    let supermarkt = cats.iter().find(|c| c.name == "Supermarkt").unwrap();
    assert_eq!(supermarkt.parent_id, Some(own));
}

/// Twins that differ in a non-ASCII letter's case are ambiguous too (#1992).
#[test]
fn unicode_twins_are_ambiguous() {
    let v = vault();
    let p = v
        .preview_moneymoney_database(fake_db(), PW.into(), None)
        .unwrap();
    let mut o = options_from(&p, false);
    o.import_categories = false;
    v.import_moneymoney_database(fake_db(), PW.into(), o)
        .unwrap();
    for name in ["Ärzte", "ärzte"] {
        v.create_category(name.into(), None, "tag".into(), "#123456".into())
            .unwrap();
    }
    let path = fake_db_with(false, DOCTORS);
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.ambiguous_category_paths, ["Ärzte"]);
    assert!(
        v.import_moneymoney_database(path, PW.into(), options_from(&p, false))
            .is_err()
    );
    assert_eq!(v.list_categories(None, None).unwrap().len(), 2);
}

/// A category "Ärzte" in the database.
const DOCTORS: &str = "INSERT INTO categories (rowid, name, type, group_key, sort)
                       VALUES (6, 'Ärzte', 1, 0, 4);";

/// A transfer from the card (2) to the own current account (1) without a
/// category: the import puts it into the transfer category. `booked` 0 =
/// still pending, which the import skips.
pub(crate) fn card_transfer(booked: u8) -> String {
    format!(
        "INSERT INTO transactions (rowid, local_account_key, account, amount, currency, timestamp,
           booked, unformatted_purpose, name, splitted, split_key, category_key)
         VALUES (10, 2, 'DE89370400440532013000', -50.0, 'EUR', 1772712000,
           {booked}, 'Ausgleich', 'Max Mustermann', 0, 10, 1);"
    )
}

/// A vault that keeps its tree, with twins of the transfer category.
pub(crate) fn vault_with_transfer_twins() -> Arc<Vault> {
    let v = vault();
    for name in ["Umbuchungen", "UMBUCHUNGEN"] {
        v.create_category(name.into(), None, "tag".into(), "#123456".into())
            .unwrap();
    }
    v
}

/// Twins of the transfer category stop only an import whose chosen accounts
/// have a booking for it (#2133): the current account alone goes through with
/// its categories, and the twins stay apart.
#[test]
fn transfer_twins_count_only_for_chosen_accounts() {
    let v = vault_with_transfer_twins();
    let path = fake_db_with(false, &card_transfer(1));
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    // only the card's bookings go to the transfer category
    assert!(
        p.ambiguous_category_paths.is_empty(),
        "{:?}",
        p.ambiguous_category_paths
    );

    let err = v
        .import_moneymoney_database(path.clone(), PW.into(), options_from(&p, false))
        .unwrap_err();
    assert!(err.to_string().contains("Umbuchungen"), "{err}");
    assert_eq!(v.list_categories(None, None).unwrap().len(), 2);

    let mut o = options_from(&p, false);
    for c in &mut o.accounts {
        c.import = c.mm_id == 1;
    }
    let res = v.import_moneymoney_database(path, PW.into(), o).unwrap();
    assert!(res.categories_created > 0);
    let twins = v
        .list_categories(None, None)
        .unwrap()
        .into_iter()
        .filter(|c| c.edit_name.to_lowercase() == "umbuchungen")
        .count();
    assert_eq!(twins, 2);
}

/// #3667: categories the database import creates start as investment when all their bookings
/// are investments (Geldanlage) or by their name (Wertpapierverkäufe). A dividend category
/// below one of them starts as income.
#[test]
fn created_investment_categories_start_as_investment() {
    let v = vault();
    let mm = fake_db_with(
        false,
        "INSERT INTO category_groups (rowid, name, group_key, sort) VALUES (10, 'Wertpapierverkäufe', 0, 4);
         INSERT INTO categories (rowid, name, type, group_key, sort) VALUES
           (10, 'Geldanlage', 1, 0, 10),
           (11, 'Ausschüttungen', 1, 10, 11);
         INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
           (90, 1, '', '', -50.0, 'EUR', 1772884800, 0, '', 1, 'LASTSCHRIFT', 'Sparplan Januar', 'Musterbank', 0, 0, 90, 10),
           (91, 1, '', '', 30.0, 'EUR', 1772884800, 0, '', 1, 'GUTSCHRIFT', 'Dividende', 'Musterbank', 0, 0, 91, 11);",
    );
    import_with(&v, &mm, |_| {});
    let cats = v.list_categories(None, None).unwrap();
    let role = |name: &str| cats.iter().find(|c| c.name == name).unwrap().role;
    use crate::models::CategoryRole;
    assert_eq!(role("Geldanlage"), Some(CategoryRole::Investment));
    assert_eq!(role("Wertpapierverkäufe"), Some(CategoryRole::Investment));
    assert_eq!(role("Ausschüttungen"), Some(CategoryRole::Income));
    assert_eq!(role("Supermarkt"), None);
}

/// #931: categories hidden from diagrams (`showInDiagrams = 0`) import with
/// `CategoryRole::Neutral`; visible ones stay `None` (`Consumption`), and a
/// re-import does not overwrite an explicit role set in GiroCrab.
#[test]
fn show_in_diagrams_zero_maps_to_neutral_role() {
    let v = vault();
    let mm = fake_db_with(
        false,
        "ALTER TABLE categories ADD COLUMN showInDiagrams INTEGER DEFAULT 1;
         INSERT INTO categories (rowid, name, type, group_key, sort, showInDiagrams) VALUES
           (10, 'Ausgelegt', 1, 0, 10, 0),
           (11, 'Kino', 1, 0, 11, 1);",
    );
    import_with(&v, &mm, |_| {});
    let find = |name: &str| {
        v.list_categories(None, None)
            .unwrap()
            .into_iter()
            .find(|c| c.name == name)
            .unwrap()
    };
    let outlay = find("Ausgelegt");
    assert_eq!(outlay.role, Some(crate::models::CategoryRole::Neutral));
    assert_eq!(outlay.effective_role, crate::models::CategoryRole::Neutral);
    // No user choice: stamp 0 like a seeded role, so a choice made on another
    // device wins on sync even when it is older than this import.
    let role_ms: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT role_ms FROM categories WHERE id = ?1",
            [outlay.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(role_ms, 0);
    let cinema = find("Kino");
    assert_eq!(cinema.role, None);
    assert_eq!(
        cinema.effective_role,
        crate::models::CategoryRole::Consumption
    );

    // Explicit user edit in GiroCrab (both a different role and resetting to
    // inherit with `None`, which stamps `role_ms > 0`) survives a re-import.
    v.set_category_role(outlay.id, Some(crate::models::CategoryRole::Consumption))
        .unwrap();
    import_with(&v, &mm, |_| {});
    assert_eq!(
        find("Ausgelegt").role,
        Some(crate::models::CategoryRole::Consumption)
    );

    v.set_category_role(outlay.id, None).unwrap();
    import_with(&v, &mm, |_| {});
    assert_eq!(find("Ausgelegt").role, None);
    assert_eq!(
        find("Ausgelegt").effective_role,
        crate::models::CategoryRole::Consumption
    );

    // Sync precedence: an explicit reset to inherit on another device beats
    // the role this import set, although the reset is older than the import.
    let remote_dir = crate::test_support::TempDir::new("mm-role-sync-remote");
    let local_dir = crate::test_support::TempDir::new("mm-role-sync-local");
    let remote = Vault::open(
        remote_dir.join("v.db").to_string_lossy().into(),
        vec![7; 32],
    )
    .unwrap();
    let local = Vault::open(local_dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    let r_id = remote
        .create_category("Ausgelegt".into(), None, "tag".into(), "".into())
        .unwrap();
    let l_id = local
        .create_category("Ausgelegt".into(), None, "tag".into(), "".into())
        .unwrap();
    remote
        .db()
        .unwrap()
        .execute(
            "UPDATE categories SET uuid = 'uuid-ausgelegt', role = NULL, role_ms = 1700000000000 WHERE id = ?1",
            [r_id],
        )
        .unwrap();
    local
        .db()
        .unwrap()
        .execute(
            "UPDATE categories SET uuid = 'uuid-ausgelegt', role = NULL, role_ms = 0 WHERE id = ?1",
            [l_id],
        )
        .unwrap();
    // Seed a dummy booking on `local` so the importer updates the existing category
    // tree instead of replacing an empty vault's tree.
    let grp: i64 = local
        .db()
        .unwrap()
        .query_row(
            "INSERT INTO account_groups(name, sf_symbol, sort_order) VALUES ('G', 'bank', 1) RETURNING id",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let acc: i64 = local
        .db()
        .unwrap()
        .query_row(
            "INSERT INTO accounts(group_id, external_ref, name) VALUES (?1, 'a1', 'Giro') RETURNING id",
            [grp],
            |r| r.get(0),
        )
        .unwrap();
    local
        .db()
        .unwrap()
        .execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents) VALUES (?1, 't1', '2026-01-01', -100)",
            [acc],
        )
        .unwrap();
    import_with(&local, &mm, |_| {});
    // The import marks the existing category, as a role nobody chose.
    let (role, role_ms): (Option<String>, i64) = local
        .db()
        .unwrap()
        .query_row(
            "SELECT role, role_ms FROM categories WHERE uuid = 'uuid-ausgelegt'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((role.as_deref(), role_ms), (Some("neutral"), 0));
    local
        .merge_other_vault(
            remote_dir.join("v.db").to_string_lossy().into(),
            vec![7; 32],
        )
        .unwrap();
    let merged = local
        .list_categories(None, None)
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Ausgelegt")
        .unwrap();
    assert_eq!(merged.role, None);
    assert_eq!(
        merged.effective_role,
        crate::models::CategoryRole::Consumption
    );
}

#[test]
fn category_only_reimport_keeps_explicit_roles_and_resets() {
    use crate::models::CategoryRole;

    let local_dir = crate::test_support::TempDir::new("mm-roles-local");
    let peer_dir = crate::test_support::TempDir::new("mm-roles-peer");
    let local = Vault::open(local_dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    let peer = Vault::open(peer_dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    let mm = fake_db_with(
        false,
        "ALTER TABLE categories ADD COLUMN showInDiagrams INTEGER DEFAULT 1;
         INSERT INTO categories (rowid, name, type, group_key, sort, showInDiagrams) VALUES
           (10, 'Ausgelegt', 1, 0, 10, 0),
           (11, 'Vorschuss', 1, 0, 11, 0);",
    );
    let import = |replaces| {
        let preview = local
            .preview_moneymoney_database(mm.clone(), PW.into(), None)
            .unwrap();
        assert_eq!(preview.replaces_starter_categories, replaces);
        let mut options = options_from(&preview, false);
        options.accounts.clear();
        local
            .import_moneymoney_database(mm.clone(), PW.into(), options)
            .unwrap();
        assert_eq!(
            local
                .list_transactions(BookingFilter::default())
                .unwrap()
                .total_count,
            0
        );
    };
    let state = |vault: &Vault| {
        let entries = vault.list_categories(None, None).unwrap();
        let db = vault.db().unwrap();
        ["Ausgelegt", "Vorschuss"].map(|name| {
            let cat = entries.iter().find(|c| c.name == name).unwrap();
            let stamp: i64 = db
                .query_row(
                    "SELECT role_ms FROM categories WHERE id = ?1",
                    [cat.id],
                    |r| r.get(0),
                )
                .unwrap();
            (cat.id, cat.role, cat.effective_role, stamp)
        })
    };

    local.seed_starter_categories().unwrap();
    import(true);
    let [outlay, advance] = state(&local);
    assert_eq!(outlay.1, Some(CategoryRole::Neutral));
    assert_eq!(advance.1, Some(CategoryRole::Neutral));

    local.set_category_role(outlay.0, None).unwrap();
    let cleared = state(&local);
    assert_eq!(cleared[0].1, None);
    assert_eq!(cleared[0].2, CategoryRole::Consumption);
    assert!(cleared[0].3 > 0);
    import(false);
    assert_eq!(state(&local), cleared);

    local
        .set_category_role(advance.0, Some(CategoryRole::Loan))
        .unwrap();
    let expected = state(&local);
    assert_eq!(expected[0].1, None);
    assert_eq!(expected[0].2, CategoryRole::Consumption);
    assert_eq!(expected[1].1, Some(CategoryRole::Loan));
    assert_eq!(expected[1].2, CategoryRole::Loan);
    assert!(expected.iter().all(|row| row.3 > 0));

    import(false);
    assert_eq!(state(&local), expected);
    peer.merge_other_vault(local_dir.join("v.db").to_string_lossy().into(), vec![7; 32])
        .unwrap();
    let roles = |rows: [(i64, Option<CategoryRole>, CategoryRole, i64); 2]| {
        rows.map(|(_, role, effective, stamp)| (role, effective, stamp))
    };
    assert_eq!(roles(state(&peer)), roles(expected));
    local
        .merge_other_vault(peer_dir.join("v.db").to_string_lossy().into(), vec![7; 32])
        .unwrap();
    assert_eq!(state(&local), expected);
}

/// A role choice on the untouched starter tree, even a reset to inherit,
/// keeps the tree on the first import: without it the import would replace it.
#[test]
fn role_reset_on_the_starter_tree_keeps_it_on_first_import() {
    let dir = crate::test_support::TempDir::new("mm-roles-starter-reset");
    let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    let mm = fake_db_with(
        false,
        "INSERT INTO categories (rowid, name, type, group_key, sort) VALUES
           (10, 'Ausgelegt', 1, 0, 10);",
    );
    v.seed_starter_categories().unwrap();
    let preview = v
        .preview_moneymoney_database(mm.clone(), PW.into(), None)
        .unwrap();
    assert!(preview.replaces_starter_categories);

    let cat = v
        .list_categories(None, None)
        .unwrap()
        .into_iter()
        .find(|c| c.parent_id.is_some())
        .unwrap();
    v.set_category_role(cat.id, None).unwrap();
    let stamp = |v: &Vault| -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT role_ms FROM categories WHERE id = ?1 AND deleted_ms IS NULL",
                [cat.id],
                |r| r.get(0),
            )
            .unwrap()
    };
    let chosen = stamp(&v);
    assert!(chosen > 0);

    let preview = v
        .preview_moneymoney_database(mm.clone(), PW.into(), None)
        .unwrap();
    assert!(!preview.replaces_starter_categories);
    let mut options = options_from(&preview, false);
    options.accounts.clear();
    v.import_moneymoney_database(mm, PW.into(), options)
        .unwrap();

    let after = v
        .list_categories(None, None)
        .unwrap()
        .into_iter()
        .find(|c| c.id == cat.id)
        .unwrap();
    assert_eq!((after.name, after.role), (cat.name, None));
    assert_eq!(stamp(&v), chosen);
}

#[test]
fn adopt_account_replaces_deleted_scalable_duplicates() {
    for (kind, reference) in [
        (AccountKind::Checking, "sc:cash:portfolio"),
        (AccountKind::Brokerage, "sc:depot:portfolio"),
        (AccountKind::Savings, "sc:overnight:account"),
        (AccountKind::Savings, "sc:fixedterm:account"),
    ] {
        let v = vault();
        let login = v
            .add_bank_connection(
                ConnectorKind::ScalableCapital,
                String::new(),
                "user@example.org".into(),
            )
            .unwrap();
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Konten", "banknote", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind)
             VALUES (?1, ?2, 'moneymoney-db:original', 'Original', 'EUR', ?3)",
            params![login, gid, kind.as_str()],
        )
        .unwrap();
        let original = db.last_insert_rowid();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, deleted_ms)
             VALUES (?1, ?2, ?3, 'Duplicate', 'EUR', ?4, ?5)",
            // deleted on a device whose clock runs ahead
            params![login, gid, reference, kind.as_str(), crate::dates::now_ms() + 600_000],
        ).unwrap();
        let deleted = db.last_insert_rowid();
        assert_eq!(
            super::adopt_deleted_scalable(&db, login, deleted, reference, "EUR", kind, 2).unwrap(),
            None
        );
        assert_eq!(
            super::adopt_deleted_scalable(&db, login, deleted, reference, "EUR", kind, 1).unwrap(),
            Some(original)
        );
        let ext: String = db
            .query_row(
                "SELECT external_ref FROM accounts WHERE id = ?1",
                [original],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ext, reference);
        // newer than the deletion under this key, or the next sync deletes the account
        let newer: bool = db
            .query_row(
                "SELECT a.created_ms > d.deleted_ms FROM accounts a, accounts d WHERE a.id = ?1 AND d.id = ?2",
                [original, deleted],
                |r| r.get(0),
            )
            .unwrap();
        assert!(newer);
    }
}

#[test]
fn adopt_account_first_fetch_all_scalable_kinds() {
    for (kind, reference) in [
        (AccountKind::Checking, "sc:cash:portfolio"),
        (AccountKind::Brokerage, "sc:depot:portfolio"),
        (AccountKind::Savings, "sc:overnight:account"),
        (AccountKind::Savings, "sc:fixedterm:account"),
    ] {
        let v = vault();
        let login = v
            .add_bank_connection(
                ConnectorKind::ScalableCapital,
                String::new(),
                "user@example.org".into(),
            )
            .unwrap();
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Konten", "banknote", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, iban)
             VALUES (?1, ?2, 'moneymoney-db:original', 'Original', 'EUR', ?3, 'DE02100123450000000001')",
            params![login, gid, kind.as_str()],
        ).unwrap();
        let original = db.last_insert_rowid();
        assert_eq!(
            super::adopt_account(
                &db,
                login,
                reference,
                "",
                "",
                "EUR",
                kind,
                &[reference, "other"]
            )
            .unwrap(),
            None
        );
        assert_eq!(
            super::adopt_account(&db, login, reference, "", "", "EUR", kind, &[reference]).unwrap(),
            Some(original)
        );
    }
}

#[test]
fn adopt_account_unlinked_scalable_kinds() {
    for (kind, reference) in [
        (AccountKind::Checking, "sc:cash:portfolio"),
        (AccountKind::Brokerage, "sc:depot:portfolio"),
        (AccountKind::Savings, "sc:overnight:account"),
        (AccountKind::Savings, "sc:fixedterm:account"),
    ] {
        let v = vault();
        let login = v
            .add_bank_connection(
                ConnectorKind::ScalableCapital,
                String::new(),
                "user@example.org".into(),
            )
            .unwrap();
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Konten", "banknote", 1).unwrap();
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, iban, bank_name)
             VALUES (NULL, ?1, 'moneymoney-db:original', 'Original', 'EUR', ?2, 'DE02100123450000000001', 'Scalable Capital')",
            params![gid, kind.as_str()],
        ).unwrap();
        let original = db.last_insert_rowid();
        let state = |db: &rusqlite::Connection| -> (Option<i64>, String) {
            db.query_row(
                "SELECT connection_id, external_ref FROM accounts WHERE id = ?1",
                [original],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(
            super::adopt_account(
                &db,
                login,
                reference,
                "",
                "",
                "EUR",
                kind,
                &[reference, "other"]
            )
            .unwrap(),
            None
        );
        // an ambiguous fetch leaves the imported account untouched
        assert_eq!(state(&db), (None, "moneymoney-db:original".to_string()));
        assert_eq!(
            super::adopt_account(&db, login, reference, "", "", "EUR", kind, &[reference]).unwrap(),
            Some(original)
        );
        // adopted: now on this login under the fetched reference
        assert_eq!(state(&db), (Some(login), reference.to_string()));
    }
}

#[test]
fn adopt_account_rejects_ambiguous_unlinked_scalable_accounts() {
    let v = vault();
    let login = v
        .add_bank_connection(
            ConnectorKind::ScalableCapital,
            String::new(),
            "user@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Konten", "banknote", 1).unwrap();
    for reference in ["moneymoney-db:first", "moneymoney-db:second"] {
        db.execute(
            "INSERT INTO accounts(group_id, external_ref, name, currency, kind, bank_name)
             VALUES (?1, ?2, 'Original', 'EUR', ?3, 'Scalable Capital')",
            params![gid, reference, AccountKind::Checking.as_str()],
        )
        .unwrap();
    }
    let reference = "sc:cash:portfolio";
    assert_eq!(
        super::adopt_account(
            &db,
            login,
            reference,
            "",
            "",
            "EUR",
            AccountKind::Checking,
            &[reference],
        )
        .unwrap(),
        None
    );
}

/// Nothing shows which depot an import is: a Wealth portfolio never takes it over, neither
/// on the first fetch nor for a deleted duplicate, also as the only one fetched.
#[test]
fn scalable_wealth_never_takes_over_an_import() {
    use crate::connectors::scalable::push_wealth;
    use serde_json::{Value, json};
    for (deleted_duplicate, portfolios) in [(false, 1), (false, 2), (true, 1), (true, 2)] {
        let v = vault();
        let login = v
            .add_bank_connection(
                ConnectorKind::ScalableCapital,
                String::new(),
                "user@example.org".into(),
            )
            .unwrap();
        let original = {
            let db = v.db().unwrap();
            let gid = Vault::ensure_group(&db, "Depots", "banknote", 1).unwrap();
            db.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, balance_cents)
                 VALUES (?1, ?2, 'moneymoney-db:original', 'Original', 'EUR', 'brokerage', 4200)",
                params![login, gid],
            )
            .unwrap();
            let original = db.last_insert_rowid();
            if deleted_duplicate {
                db.execute(
                    "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, deleted_ms)
                     VALUES (?1, ?2, 'sc:wealth:w1', 'Duplicate', 'EUR', 'brokerage', 1000)",
                    params![login, gid],
                )
                .unwrap();
            }
            original
        };
        let mut fetch = crate::connectors::FetchResult::default();
        let value = json!({"portfolioOverview": {"realTimeValuation": {"valuation": "100.00"}}});
        push_wealth(&mut fetch, "w1", &json!({}), &value);
        if portfolios == 2 {
            push_wealth(&mut fetch, "w2", &json!({}), &Value::Null);
        }
        crate::connectors::store_fetch(&v, ConnectorKind::ScalableCapital, login, fetch).unwrap();
        let kept: (String, i64) = v
            .db()
            .unwrap()
            .query_row(
                "SELECT external_ref, balance_cents FROM accounts WHERE id = ?1",
                [original],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            kept,
            ("moneymoney-db:original".to_string(), 4200),
            "deleted duplicate: {deleted_duplicate}, portfolios: {portfolios}"
        );
    }
}

/// A broker depot takes the only imported depot over, but not when the list of Wealth
/// portfolios failed: the import may be one of them.
#[test]
fn scalable_broker_leaves_an_import_alone_when_depots_are_missing() {
    for (deleted_duplicate, incomplete) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let v = vault();
        let login = v
            .add_bank_connection(
                ConnectorKind::ScalableCapital,
                String::new(),
                "user@example.org".into(),
            )
            .unwrap();
        let original = {
            let db = v.db().unwrap();
            let gid = Vault::ensure_group(&db, "Depots", "banknote", 1).unwrap();
            db.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind)
                 VALUES (?1, ?2, 'moneymoney-db:original', 'Original', 'EUR', 'brokerage')",
                params![login, gid],
            )
            .unwrap();
            let original = db.last_insert_rowid();
            if deleted_duplicate {
                db.execute(
                    "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, deleted_ms)
                     VALUES (?1, ?2, 'sc:depot:p1', 'Duplicate', 'EUR', 'brokerage', 1000)",
                    params![login, gid],
                )
                .unwrap();
            }
            original
        };
        let fetch = crate::connectors::FetchResult {
            accounts: vec![crate::connectors::RemoteAccount {
                external_ref: "sc:depot:p1".into(),
                name: "Depot".into(),
                owner: String::new(),
                iban: String::new(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Brokerage,
                balance_cents: 100_00,
                balance_date: crate::dates::today_iso(),
            }],
            depots_incomplete: incomplete,
            ..Default::default()
        };
        crate::connectors::store_fetch(&v, ConnectorKind::ScalableCapital, login, fetch).unwrap();
        let reference: String = v
            .db()
            .unwrap()
            .query_row(
                "SELECT external_ref FROM accounts WHERE id = ?1",
                [original],
                |r| r.get(0),
            )
            .unwrap();
        let expected = if incomplete {
            "moneymoney-db:original"
        } else {
            "sc:depot:p1"
        };
        assert_eq!(
            reference, expected,
            "deleted duplicate: {deleted_duplicate}, incomplete: {incomplete}"
        );
    }
}

/// The German easybank cards (bank code of the former issuer, listed as BAWAG)
/// go to the easybank login, not to the Austrian BAWAG at Enable Banking (#2256).
#[test]
fn german_easybank_card_uses_the_easybank_login() {
    // the first fetch takes the imported card over instead of adding a second
    // one, with or without an IBAN from the portal
    for fetched_iban in ["DE36201306001234567890", ""] {
        let v = vault();
        let path = fake_db_with(
            false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage)
           VALUES (30, 'DE', '20130600', 'karte-login', '', 'GEHEIM-30', 'BAWAG', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
           VALUES (30, 30, '1234567890', '20130600', 0, 'DE36 2013 0600 1234 5678 90', 'EUR', 'Easybank Kreditkarte', 'Max Mustermann', 0, 0, 30, 0, 0, 'GEHEIM');",
        );
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        let bank = p.banks.iter().find(|b| b.mm_id == 30).unwrap();
        assert_eq!(bank.connector, Some(ConnectorKind::Easybank));
        let keys: Vec<&str> = bank
            .connection_options
            .iter()
            .map(|o| o.key.as_str())
            .collect();
        assert_eq!(keys, ["easybank"]);

        v.import_moneymoney_database(path, PW.into(), options_from(&p, true))
            .unwrap();

        let card = account_by_name(&v, "Easybank Kreditkarte").id;
        let db = v.db().unwrap();
        let connection: i64 = db
            .query_row(
                "SELECT connection_id FROM accounts WHERE id = ?1",
                [card],
                |r| r.get(0),
            )
            .unwrap();
        let adopted = adopt_account(
            &db,
            connection,
            "card:1234567890",
            fetched_iban,
            "1234567890",
            "EUR",
            AccountKind::CreditCard,
            &["1234567890"],
        )
        .unwrap();
        assert_eq!(adopted, Some(card), "IBAN {fetched_iban:?}");
    }
}

/// A login with a German bank code is not offered a bank of another country.
#[test]
fn german_bank_code_is_not_matched_to_a_foreign_psd2_bank() {
    let v = vault();
    let path = fake_db_with(
        false,
        "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage)
           VALUES (30, 'DE', '12345679', 'a', '', 'GEHEIM-30', 'BAWAG', 'SYS', 'LS'),
                  (31, 'AT', '14000', 'b', '', 'GEHEIM-31', 'BAWAG', 'SYS', 'LS');
         INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
           VALUES (30, 30, '1000', '12345679', 0, '', 'EUR', 'Konto DE', 'Max Mustermann', 0, 0, 30, 0, 0, 'GEHEIM'),
                  (31, 31, '2000', '14000', 0, '', 'EUR', 'Konto AT', 'Max Mustermann', 0, 0, 31, 0, 0, 'GEHEIM');",
    );
    let p = v
        .preview_moneymoney_database(path, PW.into(), None)
        .unwrap();
    assert!(eb_option(&p, 30).is_none());
    let austrian = eb_option(&p, 31).and_then(|o| o.psd2_bank).unwrap();
    assert_eq!(austrian.country, "AT");
}

/// An old card login and the one set up after the move to easybank, both with the
/// same IBAN: the bank code may be in the accounts' IBAN only (#2256).
#[test]
fn german_easybank_card_is_recognised_by_its_iban() {
    // the portal may report the card without its IBAN: then the kind has to match
    for (bankcode, fetched_iban) in [("", "DE36201306001234567890"), ("BARCDEHA", "")] {
        let v = vault();
        let path = fake_db_with(
            false,
            &format!(
                "INSERT INTO banks (rowid, country, bankcode, username, customer, credential, name, systemid, local_storage)
                   VALUES (30, 'DE', '{bankcode}', 'alt', '', 'GEHEIM-30', 'BAWAG', 'SYS', 'LS'),
                          (31, 'DE', '{bankcode}', 'neu', '', 'GEHEIM-31', 'BAWAG', 'SYS', 'LS');
                 INSERT INTO accounts (rowid, bank_key, account, bankcode, portfolio, iban, currency, name, owner, kind, type, sort, initial_balance, group_key, cred)
                   VALUES (30, 30, '1111', '', 0, 'DE36201306001234567890', 'EUR', 'Karte alt', 'Max Mustermann', 0, 3, 30, 0, 0, 'GEHEIM'),
                          (31, 31, '2222', '', 0, 'DE36201306001234567890', 'EUR', 'Karte neu', 'Max Mustermann', 0, 3, 31, 0, 0, 'GEHEIM');"
            ),
        );
        let p = v
            .preview_moneymoney_database(path.clone(), PW.into(), None)
            .unwrap();
        for id in [30, 31] {
            let bank = p.banks.iter().find(|b| b.mm_id == id).unwrap();
            let keys: Vec<&str> = bank
                .connection_options
                .iter()
                .map(|o| o.key.as_str())
                .collect();
            assert_eq!(keys, ["easybank"], "bank {id}, code {bankcode:?}");
        }
        // a card although neither its name nor the bank's says so
        for account in &p.accounts {
            if [30, 31].contains(&account.mm_id) {
                assert_eq!(account.suggested_kind, AccountKind::CreditCard);
            }
        }
        // only the new card is connected: its first fetch takes that one over
        let mut o = options_from(&p, true);
        o.bank_choices = vec![MoneyMoneyDbBankChoice {
            mm_bank_id: 30,
            connection: None,
        }];
        v.import_moneymoney_database(path, PW.into(), o).unwrap();
        let card = account_by_name(&v, "Karte neu").id;
        let db = v.db().unwrap();
        let connection: i64 = db
            .query_row(
                "SELECT connection_id FROM accounts WHERE id = ?1",
                [card],
                |r| r.get(0),
            )
            .unwrap();
        let adopted = adopt_account(
            &db,
            connection,
            "card:2222",
            fetched_iban,
            "2222",
            "EUR",
            AccountKind::CreditCard,
            &["2222"],
        )
        .unwrap();
        assert_eq!(adopted, Some(card));
    }
}

/// Files found elsewhere on the computer (#2260): every file of a listed name
/// is checked against the checksum, not only the first; names match ignoring
/// case and Unicode form; what is still missing is listed once per name.
#[test]
fn extra_statement_files_are_matched_by_name_and_checksum() {
    let digest = |t: &str| sha256(&pdf(t));
    let db = fake_db_with(
        false,
        &format!(
            "INSERT INTO statements (rowid, account_key, name, directory, filename, created_tsp, deleted, digest) VALUES
               (1, 1, 'Girokonto', 'Musterbank', 'Kontoauszug_2026_001.pdf', 1767225600, 0, '{}'),
               (2, 1, 'Girokonto', 'Musterbank', 'Steuerbescheinigung_2025.pdf', 1767312000, 0, '{}'),
               (3, 1, 'Girokonto', 'Musterbank', 'Kreditkartenabrechnung_2026_01.pdf', 1767398400, 0, '{}'),
               (5, 2, 'Visa-Karte', 'Musterbank', 'Vertragsinformationen.pdf', 1767484800, 0, '{}'),
               (6, 1, 'Girokonto', 'Musterbank', 'Vertragsübersicht.pdf', 1767225600, 0, '{}');",
            digest("A"),
            digest("B"),
            digest("C"),
            digest("D"),
            digest("V")
        ),
    );
    let (wrong, right) = (temp("mm-extra-wrong"), temp("mm-extra-right"));
    std::fs::create_dir_all(&wrong).unwrap();
    std::fs::create_dir_all(&right).unwrap();
    let files = [
        // same name, other content: skipped for the next candidate
        (wrong.join("Kontoauszug_2026_001.pdf"), pdf("X")),
        (right.join("KONTOAUSZUG_2026_001.pdf"), pdf("A")),
        (right.join("Steuerbescheinigung_2025.pdf"), pdf("B")),
        // decomposed `ü` (as some sync folders store it) for a listed `ü`
        (right.join("Vertragsu\u{308}bersicht.pdf"), pdf("V")),
    ];
    for (path, bytes) in &files {
        std::fs::write(path, bytes).unwrap();
    }
    let paths: Vec<String> = files
        .iter()
        .map(|(p, _)| p.to_string_lossy().into_owned())
        .collect();
    let v = vault();

    let before = v
        .preview_moneymoney_database_with_files(db.clone(), PW.into(), None, vec![], false)
        .unwrap();
    assert_eq!((before.statement_count, before.statements_found), (5, 0));
    assert_eq!(before.missing_statement_filenames.len(), 5);

    let p = v
        .preview_moneymoney_database_with_files(db.clone(), PW.into(), None, paths.clone(), true)
        .unwrap();
    assert_eq!(p.statements_found, 3);
    assert_eq!(
        p.missing_statement_filenames,
        [
            "Kreditkartenabrechnung_2026_01.pdf",
            "Vertragsinformationen.pdf"
        ]
    );

    let mut opts = options_from(&p, false);
    opts.extra_statement_files = paths;
    let r = v.import_moneymoney_database(db, PW.into(), opts).unwrap();
    assert_eq!((r.documents_imported, r.documents_missing), (3, 2));
    assert!(docs(&v).iter().any(|d| d.0 == "Kontoauszug_2026_001.pdf"));
}

#[test]
fn adopt_account_scalable_exact_switch_before_count_guard() {
    let v = vault();
    let login = v
        .add_bank_connection(
            ConnectorKind::ScalableCapital,
            String::new(),
            "user@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Konten", "banknote", 1).unwrap();
    let reference = "sc:depot:portfolio";
    let marked = format!("{}{reference}", crate::vault::connections::SWITCH_MARK);
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind)
         VALUES (?1, ?2, ?3, 'Depot', 'EUR', 'brokerage')",
        params![login, gid, marked],
    )
    .unwrap();
    let original = db.last_insert_rowid();
    assert_eq!(
        super::adopt_account(
            &db,
            login,
            reference,
            "",
            "",
            "EUR",
            AccountKind::Brokerage,
            &[reference, "sc:depot:other"],
        )
        .unwrap(),
        Some(original)
    );
}

#[test]
fn adopt_account_scalable_mixed_candidates_are_ambiguous() {
    let v = vault();
    let login = v
        .add_bank_connection(
            ConnectorKind::ScalableCapital,
            String::new(),
            "user@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Konten", "banknote", 1).unwrap();
    for (connection, reference) in [
        (Some(login), "moneymoney-db:linked"),
        (None, "moneymoney-db:unlinked"),
    ] {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, bank_name)
             VALUES (?1, ?2, ?3, 'Depot', 'EUR', 'brokerage', 'Scalable Capital')",
            params![connection, gid, reference],
        ).unwrap();
    }
    let reference = "sc:depot:portfolio";
    let mut ambiguous = false;
    assert_eq!(
        super::adopt_account_checked(
            &db,
            login,
            reference,
            "",
            "",
            "EUR",
            AccountKind::Brokerage,
            &[reference],
            &mut ambiguous,
        )
        .unwrap(),
        None
    );
    assert!(ambiguous);
}

#[test]
fn adopt_account_scalable_deleted_unlinked_replacement() {
    let v = vault();
    let login = v
        .add_bank_connection(
            ConnectorKind::ScalableCapital,
            String::new(),
            "user@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Konten", "banknote", 1).unwrap();
    db.execute(
        "INSERT INTO accounts(group_id, external_ref, name, currency, kind, bank_name)
         VALUES (?1, 'moneymoney-db:original', 'Original', 'EUR', 'savings', 'Scalable Capital')",
        [gid],
    )
    .unwrap();
    let original = db.last_insert_rowid();
    let reference = "sc:fixedterm:account";
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, deleted_ms)
         VALUES (?1, ?2, ?3, 'Duplicate', 'EUR', 'savings', 1000)",
        params![login, gid, reference],
    ).unwrap();
    let deleted = db.last_insert_rowid();
    assert_eq!(
        super::adopt_deleted_scalable(
            &db,
            login,
            deleted,
            reference,
            "EUR",
            AccountKind::Savings,
            1,
        )
        .unwrap(),
        Some(original)
    );
}

#[test]
fn adopt_account_scalable_deleted_mixed_candidates_rejected() {
    let v = vault();
    let login = v
        .add_bank_connection(
            ConnectorKind::ScalableCapital,
            String::new(),
            "user@example.org".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    let gid = Vault::ensure_group(&db, "Konten", "banknote", 1).unwrap();
    for (connection, reference) in [
        (Some(login), "moneymoney-db:linked"),
        (None, "moneymoney-db:unlinked"),
    ] {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, bank_name)
             VALUES (?1, ?2, ?3, 'Depot', 'EUR', 'brokerage', 'Scalable Capital')",
            params![connection, gid, reference],
        ).unwrap();
    }
    let reference = "sc:depot:portfolio";
    db.execute(
        "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, deleted_ms)
         VALUES (?1, ?2, ?3, 'Duplicate', 'EUR', 'brokerage', 1000)",
        params![login, gid, reference],
    ).unwrap();
    let deleted = db.last_insert_rowid();
    assert_eq!(
        super::adopt_deleted_scalable(
            &db,
            login,
            deleted,
            reference,
            "EUR",
            AccountKind::Brokerage,
            1,
        )
        .unwrap(),
        None
    );
}

#[test]
fn adopt_account_scalable_fetch_blocks_ambiguous_fallback() {
    let v = vault();
    let login = v
        .add_bank_connection(
            ConnectorKind::ScalableCapital,
            String::new(),
            "user@example.org".into(),
        )
        .unwrap();

    let ids = {
        let db = v.db().unwrap();
        let gid = Vault::ensure_group(&db, "Depots", "chart.line.uptrend.xyaxis", 1).unwrap();
        let mut ids = Vec::new();
        for (connection, reference) in [
            (Some(login), "moneymoney-db:linked"),
            (None, "moneymoney-db:unlinked"),
        ] {
            db.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, currency, kind, bank_name)
                 VALUES (?1, ?2, ?3, 'Depot', 'EUR', 'brokerage', 'Scalable Capital')",
                params![connection, gid, reference],
            ).unwrap();
            ids.push(db.last_insert_rowid());
        }
        ids
    };

    let reference = "sc:depot:portfolio";

    crate::connectors::store_fetch(
        &v,
        ConnectorKind::ScalableCapital,
        login,
        crate::connectors::FetchResult {
            accounts: vec![crate::connectors::RemoteAccount {
                external_ref: reference.into(),
                name: "Depot".into(),
                owner: "Max Mustermann".into(),
                iban: String::new(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Brokerage,
                balance_cents: 100,
                balance_date: "2026-11-20".into(),
            }],
            ..Default::default()
        },
    )
    .unwrap();

    let db = v.db().unwrap();

    for (id, expected_connection, expected_ref) in [
        (ids[0], Some(login), "moneymoney-db:linked"),
        (ids[1], None, "moneymoney-db:unlinked"),
    ] {
        let actual: (Option<i64>, String) = db
            .query_row(
                "SELECT connection_id, external_ref FROM accounts WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();

        assert_eq!(actual, (expected_connection, expected_ref.to_string()));
    }

    let fetched_id: i64 = db
        .query_row(
            "SELECT id FROM accounts WHERE connection_id = ?1 AND external_ref = ?2",
            params![login, reference],
            |r| r.get(0),
        )
        .unwrap();

    assert!(!ids.contains(&fetched_id));
}

/// Two categories with the same path (#2260): the preview lists each with its
/// own bookings; moving one of them makes the import possible, and each keeps
/// its own bookings, rule, colour and role (no lookup by the shared path).
#[test]
fn category_edits_separate_twins_with_their_own_rule_colour_and_role() {
    let path = fake_db_with(
        false,
        "ALTER TABLE categories ADD COLUMN showInDiagrams INTEGER DEFAULT 1;
         UPDATE categories SET rules = 'Lampe', color = '#34c759' WHERE rowid = 4;
         INSERT INTO categories (rowid, name, type, group_key, sort, rules, color, showInDiagrams)
           VALUES (7, 'Strom', 1, 3, 2, 'Brötchen', '#ff3b30', 0);  -- Wohnen › Nebenkosten › Strom again
         UPDATE transactions SET category_key = 7 WHERE rowid = 3;
         UPDATE transactions SET category_key = 4 WHERE rowid = 2;",
    );
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    assert_eq!(p.ambiguous_category_paths, ["Wohnen › Nebenkosten › Strom"]);
    let twins: Vec<&MoneyMoneyDbCategory> = p
        .categories
        .iter()
        .filter(|c| c.path == ["Wohnen", "Nebenkosten", "Strom"])
        .collect();
    assert_eq!(twins.len(), 2);
    let (first, second) = (twins[0], twins[1]);
    assert_eq!((first.source_id, second.source_id), (4, 7));
    assert_eq!(first.counterparties, ["Kaufhaus Muster", "REWE Markt"]);
    assert_eq!(second.counterparties, ["Bäckerei Schmidt"]);
    assert_eq!((first.booking_count, second.booking_count), (2, 1));
    let giro = p.accounts.iter().find(|a| a.name == "Girokonto").unwrap();
    let in_accounts = |c: &MoneyMoneyDbCategory| -> Vec<(i64, u32)> {
        c.accounts
            .iter()
            .map(|a| (a.mm_id, a.booking_count))
            .collect()
    };
    assert_eq!(in_accounts(first), [(giro.mm_id, 2)]);
    assert_eq!(in_accounts(second), [(giro.mm_id, 1)]);
    assert!(
        p.category_group_paths
            .contains(&vec!["Wohnen".to_string(), "Nebenkosten".to_string()])
    );
    assert_eq!(second.first_date.as_deref(), Some("2026-03-06"));
    assert!(first.has_rule && second.has_rule);

    // the second one moves into a new group; the first keeps its path
    let mut o = options_from(&p, false);
    o.category_edits = vec![MoneyMoneyDbCategoryEdit {
        source_id: 7,
        path: vec![" Objekt A ".into(), "Strom".into()],
    }];
    v.import_moneymoney_database(path, PW.into(), o).unwrap();

    let tx = v.list_transactions(BookingFilter::default()).unwrap();
    let category_of = |who: &str| {
        let t = tx.transactions.iter().find(|t| t.counterparty == who);
        t.map(|t| t.category_path.clone()).unwrap_or_default()
    };
    assert_eq!(category_of("Bäckerei Schmidt"), "Objekt A › Strom");
    assert_eq!(category_of("REWE Markt"), "Wohnen › Nebenkosten › Strom");
    let db = v.db().unwrap();
    let strom = |parent: &str| -> (String, Option<String>, String) {
        db.query_row(
            "SELECT c.color_hex, c.role, r.pattern FROM categories c
               JOIN categories p ON p.id = c.parent_id
               JOIN rules r ON r.category_id = c.id AND r.deleted_ms IS NULL
              WHERE c.name = 'Strom' AND p.name = ?1 AND c.deleted_ms IS NULL",
            [parent],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    };
    assert_eq!(
        strom("Nebenkosten"),
        ("#34C759".into(), None, "Lampe".into())
    );
    assert_eq!(
        strom("Objekt A"),
        ("#FF3B30".into(), Some("neutral".into()), "Brötchen".into())
    );
}

/// A moved category still may not share a path with a group (#1992), and an
/// empty name is refused; both before anything is stored (#2260).
#[test]
fn category_edits_that_stay_ambiguous_or_are_empty_stop_the_import() {
    let path = fake_db_with(
        false,
        "INSERT INTO categories (rowid, name, type, group_key, sort) VALUES (7, 'Strom', 1, 3, 2);",
    );
    let v = vault();
    let p = v
        .preview_moneymoney_database(path.clone(), PW.into(), None)
        .unwrap();
    for (edit, expected) in [
        (vec!["Haushalt".to_string()], "Kategorien: Haushalt."),
        (vec!["Wohnen".into(), " ".into()], "leeren Namen"),
    ] {
        let mut o = options_from(&p, false);
        o.category_edits = vec![MoneyMoneyDbCategoryEdit {
            source_id: 7,
            path: edit,
        }];
        let err = v
            .import_moneymoney_database(path.clone(), PW.into(), o)
            .unwrap_err()
            .to_string();
        assert!(err.contains(expected), "{err}");
        assert!(v.list_accounts().unwrap().is_empty(), "nothing is stored");
    }
}

/// #931: a category the import creates that took in more than it paid out starts as income
/// (stamp 0); one that already existed in the vault keeps its role.
#[test]
fn created_earning_categories_start_as_income() {
    for existing in [false, true] {
        let v = vault();
        if existing {
            v.create_category("Gehalt".into(), None, "tag".into(), "".into())
                .unwrap();
        }
        import_with(&v, &fake_db(), |_| {});
        let cats = v.list_categories(None, None).unwrap();
        let find = |name: &str| cats.iter().find(|c| c.name == name).unwrap();
        let salary = find("Gehalt");
        let want = (!existing).then_some(crate::models::CategoryRole::Income);
        assert_eq!(salary.role, want, "existing={existing}");
        assert_eq!(find("Supermarkt").role, None);
        let role_ms: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT role_ms FROM categories WHERE id = ?1",
                [salary.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(role_ms, 0);
    }
}

/// A part of 0.00 that never came over as a booking is not a missing part: the user
/// deleted the other old parts, nothing is reported (as without such a part).
#[test]
fn reimport_misses_no_part_of_zero() {
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (90, 1, '', '', 0.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf Tüte', 'Kaufhaus Muster', 0, 0, 5, 2);
"#;
    let path = fake_db_with(false, extra);
    let v = vault();
    let giro = import_giro(&v, &path, true);
    for id in pre_877_parts(&v, giro, OLD_PARTS) {
        v.db()
            .unwrap()
            .execute("UPDATE transactions SET deleted_ms = 1 WHERE id = ?1", [id])
            .unwrap();
    }
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0);
    assert_eq!(issue_kinds(&r), vec![]);
}

#[test]
fn a_deleted_part_stands_for_itself_only() {
    // two parts of the same date and amount (other payees), one old booking for the
    // second, deleted: it does not stand for the first too, which is missing
    let extra = r#"
INSERT INTO transactions (rowid, local_account_key, account, bankcode, amount, currency, timestamp, value_timestamp, comment, booked, unformatted_type, unformatted_purpose, name, checkmark, splitted, split_key, category_key) VALUES
  (40, 1, '', '', -80.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Einkauf', 'Markt Z', 0, 1, 40, 1),
  (41, 1, '', '', -40.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Teil eins', 'Kiosk Y', 0, 0, 40, 2),
  (42, 1, '', '', -40.0, 'EUR', 1772884800, 0, '', 1, 'KARTENZAHLUNG', 'Teil zwei', 'Markt Z', 0, 0, 40, 4);
"#;
    let path = fake_db_with(false, extra);
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let whole = one_booking(&v, giro, -8_000).id;
    let db = v.db().unwrap();
    db.execute("DELETE FROM transactions WHERE id = ?1", [whole])
        .unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose, deleted_ms)
         VALUES (?1, 'mm-z-0', '2026-03-07', -4000, 'Markt Z', 'Teil zwei', 1)",
        [giro],
    )
    .unwrap();
    drop(db);
    let r = import_with(&v, &path, |_| {});
    assert_eq!(
        issue_kinds(&r),
        vec![MoneyMoneyDbIssueKind::OldPartsIncomplete]
    );
}

#[test]
fn reimport_misses_no_deleted_part_with_other_texts() {
    // old parts with other texts than the database's, deleted: here by date and amount,
    // so the split booking is taken apart and nothing is missing
    let path = fake_db_with(false, "");
    let v = vault();
    let giro = import_giro(&v, &path, true);
    let renamed = [
        ("mm-a-0", -6000, "KAUFHAUS MUSTER GMBH", "alt"),
        ("mm-b-0", -4000, "KAUFHAUS MUSTER GMBH", "alt"),
    ];
    for id in pre_877_parts(&v, giro, &renamed) {
        v.db()
            .unwrap()
            .execute("UPDATE transactions SET deleted_ms = 1 WHERE id = ?1", [id])
            .unwrap();
    }
    let r = import_with(&v, &path, |_| {});
    assert_eq!(r.bookings_new, 0);
    assert_eq!(issue_kinds(&r), vec![]);
}
