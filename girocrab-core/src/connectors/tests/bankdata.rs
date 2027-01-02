//! Bank data fixtures (ADR 0009): standard cases and anonymised booking patterns
//! of real banks, replayed through `store_fetch` into a new vault (starter
//! categories and rules) and compared with a golden file. One folder per case
//! under `tests/bankdata/` (`<bank>/<case>/`
//! or `standard/<area>/<case>/`):
//! `case.json` (connector and the fetches in order) and `expected.json`.
//!
//! The fixture format is its own, not `FetchResult`: internal types may change
//! without invalidating every fixture. `BANKDATA_UPDATE=1` rewrites the golden
//! files; a changed `expected.json` is reviewed by a reviewer of that bank.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::connectors::*;
use crate::models::{AccountKind, BookingFilter, ConnectorKind, TransactionSplitInput};
use crate::vault::Vault;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    /// `ConnectorKind::as_str`, e.g. "fints", "comdirect", "ayvens".
    connector: String,
    /// What the case shows and where it comes from (issue, bank, access path).
    #[allow(dead_code)]
    description: String,
    /// Accounts already in the vault before the first fetch, on the case's
    /// connection, e.g. from an import (#3304).
    #[serde(default)]
    start_accounts: Vec<StartAccount>,
    fetches: Vec<Fetch>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct StartAccount {
    /// As stored, e.g. `moneymoney-db:1` for an account of the database import.
    external_ref: String,
    name: String,
    /// `AccountKind::as_str`, e.g. "brokerage".
    kind: String,
    iban: String,
    account_number: String,
    currency: String,
    balance_cents: i64,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Fetch {
    accounts: Vec<Account>,
    transactions: Vec<Tx>,
    /// Accounts whose bookings came via MT940 instead of camt in this fetch.
    mt940_accounts: Vec<String>,
    balances_unknown: Vec<String>,
    accounts_complete: bool,
    /// Set when the fetch lists all open holds: id prefix of these bookings.
    hold_prefix: Option<String>,
    /// Accounts whose list of holds is not complete although `hold_prefix` is set.
    holds_incomplete: Vec<String>,
    /// Bookings the user splits after this fetch.
    splits: Vec<Split>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Split {
    /// As stored, unique in the case.
    external_id: String,
    parts: Vec<Part>,
}

/// A part of a split booking, in the input and in the golden file.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Part {
    /// Path of a starter category, e.g. "Lebensmittel › Supermarkt"; empty = none.
    category: String,
    amount_cents: i64,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Account {
    external_ref: String,
    name: String,
    owner: String,
    iban: String,
    account_number: String,
    currency: String,
    /// `AccountKind::as_str`, e.g. "checking".
    kind: String,
    balance_cents: i64,
    balance_date: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Tx {
    account_ref: String,
    /// Bank id; empty = the core derives a content id (ADR 0001).
    external_id: String,
    booking_date: String,
    value_date: String,
    amount_cents: i64,
    currency: String,
    counterparty: String,
    counterparty_iban: String,
    purpose: String,
    booking_text: String,
    purpose_code: String,
    gvc: String,
    end_to_end_id: String,
    mandate_id: String,
    creditor_id: String,
}

impl Fetch {
    fn into_result(self) -> FetchResult {
        FetchResult {
            accounts: self
                .accounts
                .into_iter()
                .map(|a| RemoteAccount {
                    external_ref: a.external_ref,
                    name: a.name,
                    owner: a.owner,
                    iban: a.iban,
                    account_number: a.account_number,
                    currency: a.currency,
                    kind: AccountKind::from_str(&a.kind),
                    balance_cents: a.balance_cents,
                    balance_date: a.balance_date,
                })
                .collect(),
            transactions: self
                .transactions
                .into_iter()
                .map(|t| RemoteTransaction {
                    account_ref: t.account_ref,
                    external_id: t.external_id,
                    booking_date: t.booking_date,
                    value_date: t.value_date,
                    amount_cents: t.amount_cents,
                    currency: t.currency,
                    counterparty: t.counterparty,
                    counterparty_iban: t.counterparty_iban,
                    purpose: t.purpose,
                    booking_text: t.booking_text,
                    purpose_code: t.purpose_code,
                    gvc: t.gvc,
                    end_to_end_id: t.end_to_end_id,
                    mandate_id: t.mandate_id,
                    creditor_id: t.creditor_id,
                    ..Default::default()
                })
                .collect(),
            mt940_accounts: self.mt940_accounts,
            balances_unknown: self.balances_unknown,
            accounts_complete: self.accounts_complete,
            hold_prefix: self.hold_prefix,
            holds_incomplete: self.holds_incomplete,
            ..Default::default()
        }
    }
}

/// The golden file: the vault after each fetch, so a changed intermediate
/// result (e.g. a hold that disappears before it is booked) is visible too.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct Expected {
    after_fetch: Vec<State>,
}

/// The vault restricted to fields with a business meaning: no row ids, no
/// timestamps, sorted.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct State {
    accounts: Vec<ExpectedAccount>,
    bookings: Vec<ExpectedBooking>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct ExpectedAccount {
    name: String,
    kind: String,
    balance_cents: i64,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct ExpectedBooking {
    account: String,
    external_id: String,
    booking_date: String,
    value_date: String,
    amount_cents: i64,
    counterparty: String,
    purpose: String,
    purpose_code: String,
    category: String,
    flow: String,
    transfer_reason: String,
    is_salary: bool,
    is_pending: bool,
    // SEPA references and the transaction code: shown only when set, so a
    // case without them keeps a short golden file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    gvc: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    end_to_end_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    mandate_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    creditor_id: String,
    /// Parts of a split booking, in their order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parts: Vec<Part>,
}

fn run(case: Case) -> Expected {
    let kind = ConnectorKind::from_str(&case.connector)
        .unwrap_or_else(|| panic!("unknown connector {:?}", case.connector));
    let dir = crate::test_support::TempDir::new("girocrab-bankdata");
    let path = dir.join("v.db");
    let v = Vault::open(path.to_string_lossy().to_string(), vec![5u8; 32]).unwrap();
    // like a new vault in the apps: starter categories and rules
    v.seed_starter_categories().unwrap();
    let conn = v
        .add_bank_connection(kind, String::new(), "login".into())
        .unwrap();
    start(&v, conn, case.start_accounts);
    let after_fetch = case
        .fetches
        .into_iter()
        .map(|mut fetch| {
            let splits = std::mem::take(&mut fetch.splits);
            store_fetch(&v, kind, conn, fetch.into_result()).unwrap();
            splits.into_iter().for_each(|s| split(&v, s));
            state(&v)
        })
        .collect();
    Expected { after_fetch }
}

/// Stores the case's starting accounts on `conn`, before the first fetch.
fn start(v: &Vault, conn: i64, accounts: Vec<StartAccount>) {
    let db = v.db().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO account_groups(name) VALUES ('Konten')",
        [],
    )
    .unwrap();
    for a in accounts {
        db.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, iban,
                                  account_number, currency, balance_cents)
             VALUES (?1, (SELECT id FROM account_groups WHERE name = 'Konten'), ?2, ?3, ?4,
                     ?5, ?6, ?7, ?8)",
            rusqlite::params![
                conn,
                a.external_ref,
                a.name,
                AccountKind::from_str(&a.kind).as_str(),
                a.iban,
                a.account_number,
                if a.currency.is_empty() {
                    "EUR".into()
                } else {
                    a.currency
                },
                a.balance_cents,
            ],
        )
        .unwrap();
    }
}

/// Splits a stored booking as the user does in the app.
fn split(v: &Vault, split: Split) {
    let id = &split.external_id;
    let page = v.list_transactions(BookingFilter::default()).unwrap();
    let found: Vec<_> = page
        .transactions
        .iter()
        .filter(|b| b.external_id == *id)
        .collect();
    assert_eq!(found.len(), 1, "split: bookings with external_id {id:?}");
    let paths = Vault::category_paths(&v.db().unwrap()).unwrap();
    let parts = split
        .parts
        .into_iter()
        .map(|p| TransactionSplitInput {
            uuid: None,
            category_id: (!p.category.is_empty()).then(|| {
                let path = paths.iter().find(|(_, c)| c.1 == p.category);
                *path
                    .unwrap_or_else(|| panic!("split: no category {:?}", p.category))
                    .0
            }),
            amount_cents: p.amount_cents,
            note: String::new(),
        })
        .collect();
    v.set_transaction_splits(found[0].id, parts).unwrap();
}

fn state(v: &Vault) -> State {
    let mut accounts: Vec<_> = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .map(|a| ExpectedAccount {
            name: a.name,
            kind: a.kind.as_str().into(),
            balance_cents: a.balance_cents,
        })
        .collect();
    accounts.sort_by(|a, b| a.name.cmp(&b.name));
    let page = v.list_transactions(BookingFilter::default()).unwrap();
    let mut bookings: Vec<_> = page
        .transactions
        .into_iter()
        .map(|b| ExpectedBooking {
            account: b.account_name,
            external_id: b.external_id,
            booking_date: b.booking_date,
            value_date: b.value_date,
            amount_cents: b.amount_cents,
            counterparty: b.counterparty,
            purpose: b.purpose,
            purpose_code: b.purpose_code,
            category: b.category_path,
            flow: format!("{:?}", b.flow),
            transfer_reason: b
                .transfer_reason
                .map(|r| format!("{r:?}"))
                .unwrap_or_default(),
            is_salary: b.is_salary,
            is_pending: b.is_pending,
            gvc: b.gvc,
            end_to_end_id: b.end_to_end_id,
            mandate_id: b.mandate_id,
            creditor_id: b.creditor_id,
            parts: b
                .parts
                .into_iter()
                .map(|p| Part {
                    category: p.category_path,
                    amount_cents: p.amount_cents,
                })
                .collect(),
        })
        .collect();
    bookings.sort_by(|a, b| {
        (&a.account, &a.booking_date, a.amount_cents, &a.external_id).cmp(&(
            &b.account,
            &b.booking_date,
            b.amount_cents,
            &b.external_id,
        ))
    });
    State { accounts, bookings }
}

/// Every folder below `root` that holds a `case.json`, at any depth
/// (`<bank>/<case>/`, `standard/<area>/<case>/`).
fn case_dirs(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let is_case = dir.join("case.json").is_file();
        if is_case {
            out.push(dir.to_path_buf());
        }
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            if entry.path().is_dir() {
                // a case inside a case would never be run
                assert!(!is_case, "{}: no folders inside a case", dir.display());
                walk(&entry.path(), out);
            }
        }
    }
    let mut dirs = Vec::new();
    walk(root, &mut dirs);
    dirs.sort();
    dirs
}

#[test]
fn bank_data_fixtures_match_their_golden_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bankdata");
    let update = std::env::var("BANKDATA_UPDATE").is_ok_and(|v| v == "1");
    let dirs = case_dirs(&root);
    assert!(!dirs.is_empty(), "no fixtures under {}", root.display());
    let mut failed = Vec::new();
    for dir in dirs {
        let name = dir.strip_prefix(&root).unwrap().display().to_string();
        let case: Case =
            serde_json::from_str(&std::fs::read_to_string(dir.join("case.json")).unwrap())
                .unwrap_or_else(|e| panic!("{name}/case.json: {e}"));
        let actual = run(case);
        let golden = dir.join("expected.json");
        if update {
            let text = serde_json::to_string_pretty(&actual).unwrap() + "\n";
            std::fs::write(&golden, text).unwrap();
            continue;
        }
        let expected: Expected = std::fs::read_to_string(&golden)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| {
                panic!("{name}/expected.json missing or unreadable; run with BANKDATA_UPDATE=1")
            });
        if actual != expected {
            eprintln!(
                "--- {name}/expected.json\n+++ actual\n{}",
                serde_json::to_string_pretty(&actual).unwrap()
            );
            failed.push(name);
        }
    }
    assert!(
        failed.is_empty(),
        "bank data fixtures differ from expected.json: {failed:?}; if intended, run with BANKDATA_UPDATE=1 and have a reviewer of the bank check the diff"
    );
}
