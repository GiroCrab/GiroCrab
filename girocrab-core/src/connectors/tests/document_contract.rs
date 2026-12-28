//! Contract test for document connectors (#4110): what every connector with
//! `Capability::Documents` must hold once its documents reach `store_fetch`. The rules are in
//! `.claude/skills/girocrab-connector/SKILL.md`, section "Dokumente".
//!
//! [`FakeBank`] stands in for the bank: it lists the same synthetic documents on every fetch,
//! the worst case of a connector that skips nothing it already knows. [`check`] runs it through
//! `store_fetch` and checks the rules the shared storage path decides. A new document connector
//! adds a [`Contract`] row to [`CONNECTORS`].

use crate::connectors::*;
use crate::documents::RemoteDocument;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

/// One document connector as `store_fetch` sees it.
struct Contract {
    kind: ConnectorKind,
    /// `bank_connections.connector` of its logins.
    connector: &'static str,
    /// The connector's own `source_url` prefix (rule 3).
    prefix: &'static str,
}

/// Document connectors that hand their documents to `store_fetch`.
const CONNECTORS: &[Contract] = &[
    Contract {
        kind: ConnectorKind::FinTsGeneric,
        connector: "fints:20041155",
        prefix: "comdirect:postbox:",
    },
    Contract {
        kind: ConnectorKind::FinTsGeneric,
        connector: "fints:50010517",
        prefix: crate::connectors::ing_postbox::SOURCE_PREFIX,
    },
    Contract {
        kind: ConnectorKind::FinTsGeneric,
        connector: "fints:76030080",
        prefix: crate::connectors::consorsbank_archive::SOURCE_PREFIX,
    },
    Contract {
        kind: ConnectorKind::FinTsGeneric,
        connector: "fints:12345678",
        prefix: "fints:hkkaa:",
    },
    Contract {
        kind: ConnectorKind::Ffb,
        connector: "ffb",
        prefix: crate::connectors::ffb::POSTFACH_SOURCE,
    },
    Contract {
        kind: ConnectorKind::OpelDirektbank,
        connector: "opeldirektbank",
        prefix: "opeldirektbank:postbox:",
    },
    Contract {
        kind: ConnectorKind::FordMoney,
        connector: "fordmoney",
        prefix: "fordmoney:postbox:",
    },
    Contract {
        kind: ConnectorKind::HanseaticBank,
        connector: "hanseatic",
        prefix: "hanseatic:postbox:",
    },
    Contract {
        kind: ConnectorKind::VolkswagenBank,
        connector: "volkswagenbank",
        prefix: "volkswagenbank:archive:",
    },
    Contract {
        kind: ConnectorKind::AlteLeipziger,
        connector: "fin4u",
        prefix: "fin4u:document:",
    },
    Contract {
        kind: ConnectorKind::Easybank,
        connector: "easybank",
        prefix: "easybank:statement:",
    },
    Contract {
        kind: ConnectorKind::Bunq,
        connector: "bunq",
        prefix: "bunq:statement:",
    },
];

const GIRO: &str = "contract:giro";
const SAVINGS: &str = "contract:savings";

/// The bank side: two accounts and their documents, listed alike on every fetch.
struct FakeBank {
    prefix: &'static str,
    documents: Vec<RemoteDocument>,
}

impl FakeBank {
    fn new(prefix: &'static str) -> Self {
        let mut bank = Self {
            prefix,
            documents: Vec::new(),
        };
        bank.add(GIRO, "1");
        bank.add(GIRO, "2");
        bank.add(SAVINGS, "3");
        // the bank names no account: the document stays without one
        bank.add("", "4");
        bank
    }

    fn add(&mut self, account_ref: &str, id: &str) {
        self.documents.push(document(self.prefix, account_ref, id));
    }

    fn fetch(&self) -> FetchResult {
        FetchResult {
            accounts: vec![
                account(GIRO, AccountKind::Checking),
                account(SAVINGS, AccountKind::Savings),
            ],
            documents: self.documents.clone(),
            ..Default::default()
        }
    }
}

fn account(external_ref: &str, kind: AccountKind) -> RemoteAccount {
    RemoteAccount {
        external_ref: external_ref.into(),
        name: external_ref.into(),
        owner: String::new(),
        iban: String::new(),
        account_number: String::new(),
        currency: "EUR".into(),
        kind,
        balance_cents: 0,
        balance_date: "2026-11-17".into(),
    }
}

fn document(prefix: &str, account_ref: &str, id: &str) -> RemoteDocument {
    RemoteDocument {
        account_ref: account_ref.into(),
        booking_external_id: None,
        title: format!("Dokument {id}"),
        doc_type: "postbox".into(),
        mime_type: "application/pdf".into(),
        file_name: format!("{id}.pdf"),
        bytes: format!("%PDF-1.4 contract {id}").into_bytes(),
        source_url: format!("{prefix}{id}"),
        date: "2026-11-10".into(),
        delivered: String::new(),
    }
}

/// A vault with one login of `c`.
fn login(c: &Contract) -> (crate::test_support::TempDir, std::sync::Arc<Vault>, i64) {
    let dir = crate::test_support::TempDir::new("girocrab-document-contract");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    let id = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name) VALUES (?1, 'Test', 'x')",
            [c.connector],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    (dir, v, id)
}

/// Stored documents of the vault: `source_url` → external ref of their account.
fn stored(v: &Vault) -> std::collections::BTreeMap<String, Option<String>> {
    let db = v.db().unwrap();
    let mut st = db
        .prepare(
            "SELECT d.source_url, a.external_ref FROM booking_documents d
               LEFT JOIN accounts a ON a.id = d.account_id",
        )
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn document_id(v: &Vault, source_url: &str) -> i64 {
    v.db()
        .unwrap()
        .query_row(
            "SELECT id FROM booking_documents WHERE source_url = ?1",
            [source_url],
            |r| r.get(0),
        )
        .unwrap()
}

/// The rules of the shared storage path for one connector.
fn check(c: &Contract) {
    let name = c.prefix;
    let (_dir, v, login_id) = login(c);
    let bank = FakeBank::new(c.prefix);
    let run = || store_fetch(&v, c.kind, login_id, bank.fetch()).unwrap();

    // first fetch: every document once, the log counts them (rule 9) and warns of nothing
    let first = run();
    assert_eq!(first.documents_imported, 4, "{name}: first fetch");
    assert!(first.warnings.is_empty(), "{name}: {:?}", first.warnings);
    let after_first = stored(&v);
    assert_eq!(after_first.len(), 4, "{name}");
    assert!(
        after_first.keys().all(|k| k.starts_with(c.prefix)),
        "{name}: own prefix (rule 3)"
    );

    // assignment (rule 6): the account the bank names, none when it names none
    let at = |id: &str| after_first[&format!("{}{id}", c.prefix)].as_deref();
    assert_eq!(at("1"), Some(GIRO), "{name}");
    assert_eq!(at("3"), Some(SAVINGS), "{name}");
    assert_eq!(at("4"), None, "{name}: no account named, none taken");

    // second fetch with the same listing: nothing stored, nothing changed (rule 4/5)
    let second = run();
    assert_eq!(second.documents_imported, 0, "{name}: second fetch");
    assert!(second.warnings.is_empty(), "{name}: {:?}", second.warnings);
    assert_eq!(
        stored(&v),
        after_first,
        "{name}: second fetch changes nothing"
    );

    // rule 7 (#3020), storage side: a document deleted in GiroCrab and offered again is stored
    // again, exactly once and without a duplicate; the fetch after that stores nothing. Whether
    // the connector offers it again (no `KnownDocuments` entry left) is the connector's part.
    v.delete_document(document_id(&v, &format!("{}2", c.prefix)))
        .unwrap();
    assert_eq!(stored(&v).len(), 3, "{name}");
    let again = run();
    assert_eq!(
        again.documents_imported, 1,
        "{name}: deleted, offered again"
    );
    assert_eq!(stored(&v), after_first, "{name}");
    assert_eq!(run().documents_imported, 0, "{name}");
}

#[test]
fn every_document_connector_keeps_the_storage_rules() {
    for c in CONNECTORS {
        check(c);
    }
}

#[test]
fn a_failed_download_does_not_stop_the_others() {
    // rule 8: a document without bytes (download failed) is left out with a warning, the rest
    // is stored
    const WARNING: &str = "Ein Dokument konnte nicht geladen werden.";
    for c in CONNECTORS {
        let (_dir, v, login_id) = login(c);
        let mut data = FakeBank::new(c.prefix).fetch();
        data.documents[1].bytes.clear();
        data.warnings.push(WARNING.into());
        let summary = store_fetch(&v, c.kind, login_id, data).unwrap();
        assert_eq!(summary.documents_imported, 3, "{}", c.prefix);
        assert!(
            summary.warnings.iter().any(|w| w == WARNING),
            "{}: {:?}",
            c.prefix,
            summary.warnings
        );
        assert!(!stored(&v).contains_key(&format!("{}2", c.prefix)));
    }
}

/// Rule 6: a document whose account the login does not have stays without an account; it is
/// neither put on another account nor dropped. Today `store_fetch` takes any account of the
/// fetch for an unknown `account_ref`, and drops the document when the fetch lists no account
/// (plan for v1.0.0, step 3: assignment only on a unique match).
#[test]
#[ignore = "rule 6 not met yet: store_fetch falls back to an arbitrary account (#4110, step 3)"]
fn a_document_of_an_unknown_account_stays_without_one() {
    for c in CONNECTORS {
        let (_dir, v, login_id) = login(c);
        let mut bank = FakeBank::new(c.prefix);
        bank.add("contract:unknown", "5");
        store_fetch(&v, c.kind, login_id, bank.fetch()).unwrap();
        assert_eq!(
            stored(&v)[&format!("{}5", c.prefix)],
            None,
            "{}: unknown account, none taken",
            c.prefix
        );
        // a fetch that lists no account at all still keeps the document
        let data = FetchResult {
            documents: vec![document(c.prefix, "contract:unknown", "6")],
            ..Default::default()
        };
        store_fetch(&v, c.kind, login_id, data).unwrap();
        assert!(
            stored(&v).contains_key(&format!("{}6", c.prefix)),
            "{}: kept",
            c.prefix
        );
    }
}

/// Rule 5: a document imported before (other `source_url`, same bytes) is not stored again
/// when a connector fetches it. Today only the FinTS mailbox compares contents
/// (`fints::mailbox::stored_already`); the shared check in `store_fetch` is #4111.
#[test]
#[ignore = "needs the content check in store_fetch (#4111)"]
fn an_imported_document_with_the_same_content_is_not_stored_again() {
    for c in CONNECTORS {
        let (_dir, v, login_id) = login(c);
        let bank = FakeBank::new(c.prefix);
        // the same PDF, imported earlier from a file export
        let mut imported = bank.documents[0].clone();
        imported.source_url = "import:contract:1".into();
        let data = FetchResult {
            accounts: bank.fetch().accounts,
            documents: vec![imported],
            ..Default::default()
        };
        store_fetch(&v, c.kind, login_id, data).unwrap();
        let summary = store_fetch(&v, c.kind, login_id, bank.fetch()).unwrap();
        assert_eq!(summary.documents_imported, 3, "{}", c.prefix);
        assert_eq!(stored(&v).len(), 4, "{}", c.prefix);
    }
}
