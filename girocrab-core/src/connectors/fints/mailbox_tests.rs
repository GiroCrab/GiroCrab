//! The bank mailbox (HKPOF/HKKAA) against a mock bank over HTTP, through the vault: login with
//! app approval, list, documents, storing. Structure as at the DKB, all data invented.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use base64::Engine;

use super::accounts::account_label;
use super::syntax::{Segment, parse_response};
use super::tests::test_ctx;
use super::*;
use crate::connectors::{Documents, SyncSession, SyncStep, SyncSummary};
use crate::test_support::TempDir;
use crate::vault::Vault;

const GIRO: &str = "DE02120300000000202051";
const JOINT: &str = "DE77120300000000404040";
const DEPOT_A: &str = "500000001";
const DEPOT_B: &str = "500000002";

/// Bank and user parameters: HKKAA needs HKTAN, only the cash accounts allow HKEKP.
fn parameters() -> String {
    let cash = |iban: &str, number: &str| {
        format!(
            "HIUPD:20:6:4+{number}::280:12030000+{iban}+kunde+1+EUR+Muster++Girokonto++HKSAL:1+HKEKP:1+HKPOF:1+HKKAA:1+HKQTG:1'"
        )
    };
    let depot = |number: &str| {
        format!(
            "HIUPD:21:6:4+{number}::280:12030000++kunde+30+EUR+Muster++Depot++HKWPD:1+HKPOF:1+HKKAA:1'"
        )
    };
    [
        "HIBPA:5:3:4+1+280:12030000+Musterbank+1+1+300'".to_string(),
        "HISALS:6:7:4+1+1+0'HIEKPS:7:2:4+1+1+0+N:N:J:N'HIQTGS:8:1:4+1+1+0'".into(),
        "HIPOFS:9:1:4+1+1+0+N:J:000;Dokument'HIPOFS:10:2:4+1+1+0+N:J:N:N:N:000;Dokument'".into(),
        "HIKAAS:11:1:4+1+1+0+N:N:N:N:4;PDF;1'HIKAAS:12:2:4+1+1+0+N:N:N:N:N:4;PDF;1'".into(),
        "HITANS:13:7:4+1+1+1+N:N:0:946:2:SECUREGO:Decoupled::Banking-App:::Freigabe:2048:J:2:N:0:0:N:N:00:0:N:1:40:5:5:J:J'".into(),
        "HIPINS:14:1:4+1+1+0+5:20:6:Kennung::HKSAL:N:HKEKP:N:HKPOF:N:HKKAA:J:HKQTG:N'".into(),
        "HIRMS:15:2:4+3920::Zugelassene Verfahren:946'".into(),
        cash(GIRO, "0000202051"),
        cash(JOINT, "0000404040"),
        depot(DEPOT_A),
        depot(DEPOT_B),
    ]
    .concat()
}

/// One HIPOF entry: `account` is an IBAN, a depot number or "" for none.
fn entry(id: &str, subject: &str, day: &str, account: &str) -> String {
    let kti = match account {
        "" => String::new(),
        a if a.starts_with("DE") => format!("{a}:BYLADEM1001:{}::280:12030000", &a[12..]),
        a => format!("::{a}::280:12030000"),
    };
    format!("HIPOF:5:2:3+{id}++{subject}+{day}+N++0+++{kti}+20340105+++4:PDF:1'")
}

/// `n` depot settlements, listed oldest first: ids `<prefix>-1` … `<prefix>-n`.
fn settlements(prefix: &str, account: &str, n: u32) -> String {
    (1..=n)
        .map(|i| {
            let (m, d) = ((i - 1) / 28 + 1, (i - 1) % 28 + 1);
            entry(
                &format!("{prefix}-{i}"),
                &format!("Abrechnung Kauf WKN A1B2C3 vom {d:02}.{m:02}.2025 zu Depot {account} Ordernr. {i}"),
                &format!("2025{m:02}{d:02}"),
                account,
            )
        })
        .collect()
}

fn pdf(id: &str) -> Vec<u8> {
    format!("%PDF-1.4 '+:@ {id}").into_bytes()
}

/// HIKAA with the PDF of `id`, as the DKB answers: 3076 = no strong authentication needed.
fn document(id: &str) -> Vec<u8> {
    let bytes = pdf(id);
    let mut out =
        head("HIRMS:3:2:4+3076::Keine starke Authentifizierung erforderlich.'").into_bytes();
    out.extend(format!("HIKAA:5:2:3+{id}+4+@{}@", bytes.len()).bytes());
    out.extend(bytes);
    out.push(b'\'');
    out
}

fn head(rest: &str) -> String {
    format!("HNHBK:1:3+000000000000+300+DIALOG1+1'HIRMG:2:2+0010::Entgegengenommen.'{rest}")
}

fn refused(code: &str) -> Vec<u8> {
    format!("HNHBK:1:3+000000000000+300+DIALOG1+1'HIRMG:2:2+9050::Teilweise fehlerhaft.'HIRMS:3:2:3+{code}::Abgelehnt.'").into_bytes()
}

/// How the bank answers the n-th HKKAA (from 0) for a document; `None` drops the connection.
type OnDocument = Box<dyn FnMut(usize, &str) -> Option<Vec<u8>> + Send>;

#[derive(Default)]
struct Asked {
    /// Every business segment received, HKKAA with its document id.
    orders: Vec<String>,
}

impl Asked {
    fn documents(&self) -> Vec<&str> {
        let ids = self.orders.iter().filter_map(|o| o.strip_prefix("HKKAA "));
        ids.collect()
    }
    fn count(&self, id: &str) -> usize {
        self.orders.iter().filter(|o| *o == id).count()
    }
}

/// A bank that knows its dialog steps; returns its address and what it was asked for.
fn bank(pages: Vec<String>, on_document: OnDocument) -> (String, Arc<Mutex<Asked>>) {
    bank_with(parameters(), pages, on_document)
}

/// [`bank`] with bank and user parameters of its own.
fn bank_with(
    parameters: String,
    pages: Vec<String>,
    mut on_document: OnDocument,
) -> (String, Arc<Mutex<Asked>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/fints", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Asked::default()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let segments = parse_response(&read_request(&mut s)).unwrap_or_default();
            let find = |id: &str| segments.iter().find(|x: &&Segment| x.id() == id);
            let reply = {
                let mut log = log.lock().unwrap();
                for x in segments.iter().filter(|x| x.id().starts_with("HK")) {
                    log.orders.push(match x.id() {
                        "HKKAA" => format!("HKKAA {}", x.get(1, 0)),
                        id => id.to_string(),
                    });
                }
                if find("HKSYN").is_some() {
                    Some(head(&format!("{parameters}HISYN:30:4:5+SYSTEM1'")).into_bytes())
                } else if find("HKIDN").is_some() {
                    let ask = "HIRMS:3:2:4+3955::Bitte in der App freigeben.'HITAN:4:7:5+4++TASK1+Bitte freigeben.'";
                    Some(head(&format!("{ask}{parameters}")).into_bytes())
                } else if find("HKPOF").is_some() && pages.is_empty() {
                    Some(refused("9210"))
                } else if find("HKEKP").is_some() {
                    let bytes = pdf("ekp");
                    let mut out = head(&format!("HIEKP:5:2:3+@{}@", bytes.len())).into_bytes();
                    out.extend(bytes);
                    out.push(b'\'');
                    Some(out)
                } else if let Some(x) = find("HKPOF") {
                    let page = x.get(7, 0).parse::<usize>().unwrap_or(0);
                    let more = if page + 1 < pages.len() {
                        format!("HIRMS:4:2:3+3040::Weitere Einträge:{}'", page + 1)
                    } else {
                        String::new()
                    };
                    Some(head(&format!("{more}{}", pages[page])).into_bytes())
                } else if find("HKKAA").is_some() && find("HKTAN").is_none() {
                    // HIPINS: HKKAA:J
                    Some(refused("9075"))
                } else if let Some(x) = find("HKKAA") {
                    let n = log.documents().len() - 1;
                    on_document(n, x.get(1, 0))
                } else {
                    // status query of the approval, HKSAL, HKEND
                    Some(head("HIRMS:3:2:3+0020::Ausgeführt.'").into_bytes())
                }
            };
            if let Some(reply) = reply {
                let b64 = base64::engine::general_purpose::STANDARD.encode(reply);
                let len = b64.len();
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{b64}"
                );
            }
        }
    });
    (url, asked)
}

fn read_request(s: &mut std::net::TcpStream) -> Vec<u8> {
    let (mut buf, mut chunk) = (Vec::new(), [0u8; 8192]);
    loop {
        let k = s.read(&mut chunk).unwrap_or(0);
        buf.extend_from_slice(&chunk[..k]);
        let text = String::from_utf8_lossy(&buf).to_string();
        if let Some((top, body)) = text.split_once("\r\n\r\n") {
            let len = top.to_ascii_lowercase();
            let len = len.split("content-length:").nth(1);
            let len = len.and_then(|v| v.lines().next()?.trim().parse::<usize>().ok());
            if body.len() >= len.unwrap_or(0) || k == 0 {
                return base64::engine::general_purpose::STANDARD
                    .decode(body.trim())
                    .unwrap_or_default();
            }
        } else if k == 0 {
            return Vec::new();
        }
    }
}

struct Login {
    vault: Arc<Vault>,
    _dir: TempDir,
}

/// A vault with the login and its accounts at the mock bank.
fn login(url: &str) -> Login {
    let dir = TempDir::new("girocrab-mailbox");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let vault = Vault::open(path, vec![7u8; 32]).unwrap();
    let connection = vault
        .add_fints_connection(
            "12030000".into(),
            "https://bank.example/fints".into(),
            "Musterbank".into(),
            "kennung".into(),
            String::new(),
        )
        .unwrap();
    for (k, v) in [
        ("fints.url.12030000", url),
        ("fints.product_id", "TESTPRODUCT"),
    ] {
        vault.set_setting(k.into(), v.into()).unwrap();
    }
    let db = vault.db().unwrap();
    db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
        .unwrap();
    for (label, kind) in [
        (GIRO, "checking"),
        (JOINT, "checking"),
        (DEPOT_A, "depot"),
        (DEPOT_B, "depot"),
    ] {
        db.execute(
            "INSERT INTO accounts(group_id, connection_id, external_ref, name, kind)
             VALUES ((SELECT id FROM account_groups LIMIT 1), ?1, ?2, ?2, ?3)",
            rusqlite::params![connection, label, kind],
        )
        .unwrap();
    }
    drop(db);
    Login { vault, _dir: dir }
}

impl Login {
    fn account(&self, label: &str) -> i64 {
        let db = self.vault.db().unwrap();
        db.query_row(
            "SELECT id FROM accounts WHERE external_ref = ?1",
            [label],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// Titles stored for the account, in the order they came.
    fn titles(&self, label: &str) -> Vec<String> {
        let id = self.account(label);
        let db = self.vault.db().unwrap();
        let mut st = db
            .prepare("SELECT title FROM booking_documents WHERE account_id = ?1 ORDER BY id")
            .unwrap();
        let rows = st.query_map([id], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn state(&self) -> String {
        let db = self.vault.db().unwrap();
        db.query_row("SELECT state_json FROM bank_connections", [], |r| r.get(0))
            .unwrap()
    }

    fn session(&self, label: &str) -> Arc<SyncSession> {
        self.vault
            .clone()
            .fetch_account_statements(self.account(label), "12345".into(), false)
            .unwrap()
    }

    /// "Kontoauszüge abrufen" with the approval of the login given in the app.
    async fn fetch(&self, label: &str) -> CoreResult<SyncSummary> {
        let s = self.session(label);
        assert!(matches!(s.start().await?, SyncStep::NeedsChallenge { .. }));
        match s.poll().await? {
            SyncStep::Finished { summary } => Ok(summary),
            other => panic!("unexpected: {other:?}"),
        }
    }
}

fn all_documents() -> OnDocument {
    Box::new(|_, id| Some(document(id)))
}

#[tokio::test]
async fn documents_go_to_their_own_account_or_depot_only() {
    let list = [
        entry(
            "g1",
            "Kontoauszug    8/2025 vom 07.08.2025 zu Konto 0000202051",
            "20250808",
            GIRO,
        ),
        entry(
            "j1",
            "Kontoauszug    8/2025 vom 07.08.2025 zu Konto 0000404040",
            "20250808",
            JOINT,
        ),
        settlements("a", DEPOT_A, 2),
        settlements("b", DEPOT_B, 1),
        entry("tax", "Jahressteuerbescheinigung 2025", "20250901", ""),
        entry(
            "foreign",
            "Depotauszug vom 30.06.2025 zu Depot 599999999",
            "20250701",
            "599999999",
        ),
    ];
    // the list comes in two pages
    let (url, asked) = bank(
        vec![list[..3].concat(), list[3..].concat()],
        all_documents(),
    );
    let l = login(&url);

    let s = l.fetch(DEPOT_A).await.unwrap();
    assert_eq!(s.documents_imported, 2);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    assert_eq!(
        l.titles(DEPOT_A),
        [
            "Abrechnung Kauf WKN A1B2C3 vom 02.01.2025 Ordernr. 2",
            "Abrechnung Kauf WKN A1B2C3 vom 01.01.2025 Ordernr. 1",
        ]
    );
    l.fetch(DEPOT_B).await.unwrap();
    l.fetch(GIRO).await.unwrap();
    assert_eq!(l.titles(DEPOT_B).len(), 1);
    assert_eq!(l.titles(GIRO), ["Kontoauszug 8/2025 vom 07.08.2025"]);
    assert!(l.titles(JOINT).is_empty());

    let asked = asked.lock().unwrap();
    assert_eq!(asked.documents(), ["a-2", "a-1", "b-1", "g1"]);
    // nothing is acknowledged, no statement asked for a second way
    assert_eq!((asked.count("HKQTG"), asked.count("HKEKP")), (0, 0));

    let db = l.vault.db().unwrap();
    let (bytes, date, kind): (Vec<u8>, String, String) = db
        .query_row(
            "SELECT pdf_bytes, doc_date, doc_type FROM booking_documents WHERE source_url LIKE '%:a-2'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (bytes, date.as_str(), kind.as_str()),
        (pdf("a-2"), "2025-01-02", "abrechnung")
    );
}

#[tokio::test]
async fn a_fetch_is_limited_and_the_next_one_goes_on() {
    let (url, asked) = bank(vec![settlements("a", DEPOT_A, 60)], all_documents());
    let l = login(&url);
    let s = l.fetch(DEPOT_A).await.unwrap();
    assert_eq!(s.documents_imported as usize, mailbox::MAX_PER_FETCH);
    assert_eq!(s.warnings.len(), 1);
    assert!(s.warnings[0].contains(": 10."), "{:?}", s.warnings);
    assert_eq!(asked.lock().unwrap().documents()[0], "a-60", "newest first");

    let s = l.fetch(DEPOT_A).await.unwrap();
    assert_eq!(s.documents_imported, 10);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);

    let s = l.fetch(DEPOT_A).await.unwrap();
    assert_eq!(s.documents_imported, 0);
    assert!(s.hints[0].contains(": 60"), "{:?}", s.hints);
    assert_eq!(asked.lock().unwrap().documents().len(), 60, "none twice");

    // a deleted document comes again, the others do not
    let id: i64 = {
        let db = l.vault.db().unwrap();
        let sql = "SELECT id FROM booking_documents WHERE source_url LIKE '%:a-7'";
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    l.vault.delete_document(id).unwrap();
    assert_eq!(l.fetch(DEPOT_A).await.unwrap().documents_imported, 1);
    assert_eq!(asked.lock().unwrap().documents()[60..], ["a-7"]);
}

#[tokio::test]
async fn a_lost_connection_keeps_what_was_loaded() {
    let drops = |n: usize| -> OnDocument { Box::new(move |i, id| (i != n).then(|| document(id))) };
    let (url, asked) = bank(vec![settlements("a", DEPOT_A, 5)], drops(2));
    let l = login(&url);
    let s = l.fetch(DEPOT_A).await.unwrap();
    assert_eq!(s.documents_imported, 2);
    assert_eq!(s.warnings.len(), 2, "error and rest: {:?}", s.warnings);
    assert!(s.warnings[1].contains(": 3."), "{:?}", s.warnings);
    let s = l.fetch(DEPOT_A).await.unwrap();
    assert_eq!(s.documents_imported, 3);
    assert_eq!(
        asked.lock().unwrap().documents(),
        ["a-5", "a-4", "a-3", "a-2", "a-1", "a-3"]
    );

    // nothing came at all: an error, never "no new documents"
    let (url, _) = bank(vec![settlements("a", DEPOT_A, 5)], drops(0));
    let l = login(&url);
    let e = l.fetch(DEPOT_A).await.unwrap_err();
    assert!(matches!(e, CoreError::Network { .. }), "{e:?}");
}

#[tokio::test]
async fn a_refused_document_does_not_stop_the_others() {
    let refuse = |all: bool| -> OnDocument {
        Box::new(move |_, id| {
            Some(if all || id == "a-4" {
                refused("9160")
            } else {
                document(id)
            })
        })
    };
    let (url, _) = bank(vec![settlements("a", DEPOT_A, 5)], refuse(false));
    let l = login(&url);
    let s = l.fetch(DEPOT_A).await.unwrap();
    assert_eq!(s.documents_imported, 4);
    assert!(s.warnings[0].contains("9160"), "{:?}", s.warnings);

    let (url, asked) = bank(vec![settlements("a", DEPOT_A, 5)], refuse(true));
    let l = login(&url);
    assert!(matches!(
        l.fetch(DEPOT_A).await,
        Err(CoreError::Bank { .. })
    ));
    assert_eq!(asked.lock().unwrap().documents().len(), 3, "gives up");
}

#[tokio::test]
async fn a_statement_stored_before_is_not_stored_twice() {
    let list = entry(
        "g1",
        "Kontoauszug    8/2025 vom 07.08.2025 zu Konto 0000202051",
        "20250808",
        GIRO,
    );
    let (url, asked) = bank(vec![list], all_documents());
    let l = login(&url);
    let account = l.account(GIRO);
    {
        let db = l.vault.db().unwrap();
        crate::documents::insert_doc(
            &db,
            None,
            Some(account),
            "Alt",
            "kontoauszug",
            "application/pdf",
            "alt.pdf",
            &pdf("g1"),
            "fints:hkekp:x:1",
            "2025-08-07",
        )
        .unwrap();
    }
    assert_eq!(l.fetch(GIRO).await.unwrap().documents_imported, 0);
    assert_eq!(l.titles(GIRO), ["Alt"], "the stored one stays as it is");
    l.fetch(GIRO).await.unwrap();
    assert_eq!(
        asked.lock().unwrap().documents(),
        ["g1"],
        "not loaded again"
    );
}

/// The mailbox's name of a stored copy goes with that copy (#4111): deleting it lets the
/// document come once more (#3020).
#[tokio::test]
async fn a_deleted_copy_found_in_the_mailbox_comes_back_once() {
    let list = entry(
        "g1",
        "Kontoauszug    8/2025 vom 07.08.2025 zu Konto 0000202051",
        "20250808",
        GIRO,
    );
    let (url, asked) = bank(vec![list], all_documents());
    let l = login(&url);
    let account = l.account(GIRO);
    let copy = {
        let db = l.vault.db().unwrap();
        crate::documents::insert_doc(
            &db,
            None,
            Some(account),
            "Alt",
            "kontoauszug",
            "application/pdf",
            "alt.pdf",
            &pdf("g1"),
            "import:1",
            "2025-08-07",
        )
        .unwrap()
        .unwrap()
    };
    assert_eq!(l.fetch(GIRO).await.unwrap().documents_imported, 0);
    l.vault.delete_document(copy).unwrap();
    assert_eq!(l.fetch(GIRO).await.unwrap().documents_imported, 1);
    assert_eq!(l.fetch(GIRO).await.unwrap().documents_imported, 0);
    assert_eq!(asked.lock().unwrap().documents(), ["g1", "g1"]);
}

#[tokio::test]
async fn a_tan_for_a_document_is_asked_for_and_can_be_skipped() {
    const TAN: &str = "HIRMS:3:2:4+0030::Auftrag empfangen - TAN erforderlich.'HITAN:4:7:4+4++TASK2+Bitte TAN eingeben.'";
    let (url, asked) = bank(
        vec![settlements("a", DEPOT_A, 3)],
        Box::new(|n, id| {
            Some(if n == 1 {
                head(TAN).into_bytes()
            } else {
                document(id)
            })
        }),
    );
    let l = login(&url);
    let s = l.session(DEPOT_A);
    s.start().await.unwrap();
    let SyncStep::NeedsChallenge { challenge } = s.poll().await.unwrap() else {
        panic!("the TAN is asked for");
    };
    assert!(challenge.title.contains("Postfach"), "{}", challenge.title);
    let SyncStep::Finished { summary } = s.skip().await.unwrap() else {
        panic!("a skipped TAN ends the fetch");
    };
    assert_eq!(summary.documents_imported, 1, "the first one stays");
    assert_eq!(summary.warnings.len(), 2, "{:?}", summary.warnings);
    assert_eq!(
        asked.lock().unwrap().documents(),
        ["a-3", "a-2"],
        "no more TANs"
    );
    // the weekly fetch leaves the mailbox out until a document comes without a TAN; that the
    // login needs an approval each time does not matter
    assert!(l.state().contains(r#""sca_seen":["HKKAA"]"#));
    l.fetch(DEPOT_A).await.unwrap();
    assert!(!l.state().contains("HKKAA\"]"), "{}", l.state());
    assert_eq!(l.titles(DEPOT_A).len(), 3);
}

fn connector(blz: &str, versions: serde_json::Value) -> FinTsConnector {
    let mut c = FinTsConnector::new(blz);
    c.st = serde_json::from_value(serde_json::json!({"system_id": "1", "sec_func": "999", "tan_method_name": "", "tan_medium": "", "versions": versions, "tan_required": {}})).unwrap();
    c
}

fn account(iban: &str, number: &str, allowed: &[&str]) -> (SepaAccount, Option<UpdAccount>) {
    let acc = SepaAccount {
        iban: iban.into(),
        bic: String::new(),
        account_number: number.into(),
        sub_account: String::new(),
        blz: "12030000".into(),
        full_kti: false,
    };
    let upd = UpdAccount {
        iban: iban.into(),
        account_number: number.into(),
        allowed: allowed.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    (acc, Some(upd))
}

#[test]
fn only_accounts_without_another_way_use_the_mailbox_except_at_the_dkb() {
    let both = serde_json::json!({"HKPOF": [1, 2], "HKKAA": [1, 2], "HKEKP": [2]});
    let (_, giro) = account(GIRO, "202051", &["HKEKP", "HKPOF", "HKKAA"]);
    let (_, depot) = account("", DEPOT_A, &["HKWPD", "HKPOF", "HKKAA"]);
    let (_, denied) = account("", DEPOT_A, &["HKWPD", "HKPOF"]);
    let (_, unknown) = account("", DEPOT_A, &[]);
    let dkb = connector("12030000", both.clone());
    assert!(dkb.uses_mailbox(giro.as_ref()) && dkb.uses_mailbox(depot.as_ref()));
    for upd in [denied.as_ref(), unknown.as_ref(), None] {
        assert!(!dkb.uses_mailbox(upd), "{upd:?}");
    }
    // another bank: its HKEKP stays, the depot had nothing before
    let other = connector("12345678", both);
    assert!(!other.uses_mailbox(giro.as_ref()) && other.uses_mailbox(depot.as_ref()));
    // no HKPOF, or only in a version unknown here
    for versions in [
        serde_json::json!({"HKKAA": [2], "HKEKP": [2]}),
        serde_json::json!({"HKPOF": [9], "HKKAA": [2]}),
    ] {
        assert!(!connector("12030000", versions).uses_mailbox(depot.as_ref()));
    }
}

#[test]
fn an_entry_that_fits_several_accounts_belongs_to_none() {
    let read = |account: &str| {
        let segments = syntax::parse(entry("x", "Depotauszug", "20250701", account).as_bytes());
        mailbox::parse_entry(&segments.unwrap()[0]).unwrap()
    };
    let accounts = [account(GIRO, "0000202051", &[]), account("", DEPOT_A, &[])];
    let label = |i: usize| Some(account_label(&accounts[i].0));
    assert_eq!(mailbox::owner(&read(GIRO), &accounts), label(0));
    assert_eq!(mailbox::owner(&read(DEPOT_A), &accounts), label(1));
    assert_eq!(mailbox::owner(&read(DEPOT_B), &accounts), None);
    assert_eq!(mailbox::owner(&read(""), &accounts), None);
    // a missing bank code or sub-account is no wildcard, another bank's number no match
    let kti = |k: &str| {
        let raw = format!("HIPOF:5:2:3+x++Depotauszug+20250701+N++0+++{k}'");
        mailbox::parse_entry(&syntax::parse(raw.as_bytes()).unwrap()[0]).unwrap()
    };
    for (entry, fits) in [
        (format!("::{DEPOT_A}::280:12030000"), true),
        (format!("::{DEPOT_A}:00:280:12030000"), true),
        (format!("::{DEPOT_A}"), false),
        (format!("::{DEPOT_A}:01:280:12030000"), false),
        (format!("::{DEPOT_A}::280:10000000"), false),
    ] {
        let found = mailbox::owner(&kti(&entry), &accounts);
        assert_eq!(found.is_some(), fits, "{entry}");
    }
    let mut no_blz = accounts.clone();
    no_blz[1].0.blz.clear();
    assert_eq!(mailbox::owner(&read(DEPOT_A), &no_blz), None);
    // two accounts stored under one key: which one the document reaches is open
    let mut twins = [accounts[1].clone(), accounts[1].clone()];
    twins[1].0.blz = "10000000".into();
    assert_eq!(mailbox::owner(&read(DEPOT_A), &twins), None);
    // depot and cash account under one number, the entry without an IBAN
    let same = [account(GIRO, DEPOT_A, &[]), account("", DEPOT_A, &[])];
    assert_eq!(mailbox::owner(&read(DEPOT_A), &same), None);
    // with an IBAN it is the cash account's
    let same = [
        account(GIRO, "0000202051", &[]),
        account("", "0000202051", &[]),
    ];
    let giro = Some(account_label(&same[0].0));
    assert_eq!(mailbox::owner(&read(GIRO), &same), giro);
}

/// Fetches the account `label` of a login with these user parameters and one entry per account
/// reference (KTI). Returns the references loaded and the log.
fn fetch_listed(
    parameters: String,
    label: &str,
    references: &[&str],
) -> (Vec<String>, Vec<String>) {
    let mut loaded = Vec::new();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let log = crate::depot_debug::captured(|| {
        runtime.block_on(async {
            let list = references.iter().enumerate().map(|(i, kti)| {
                format!("HIPOF:5:2:3+{i}++Depotauszug+20250701+N++0+++{kti}+20340105+++4:PDF:1'")
            });
            let (url, asked) = bank_with(parameters, vec![list.collect()], all_documents());
            let l = login(&url);
            let sql = "UPDATE accounts SET external_ref = ?1 WHERE external_ref = ?2";
            let db = l.vault.db().unwrap();
            db.execute(sql, [label, DEPOT_A]).unwrap();
            drop(db);
            l.fetch(label).await.unwrap();
            for id in asked.lock().unwrap().documents() {
                loaded.push(references[id.parse::<usize>().unwrap()].to_string());
            }
        });
    });
    (loaded, log)
}

/// The user parameters with `reference` (number:sub-account:280:bank code) for depot A.
fn depot_listed_as(reference: &str) -> String {
    parameters().replace(&format!("{DEPOT_A}::280:12030000"), reference)
}

/// Another account in the user parameters, a cash account.
fn listed(reference: &str, iban: &str, orders: &str) -> String {
    format!("HIUPD:22:6:4+{reference}+{iban}+kunde+1+EUR+Muster++Konto++{orders}'")
}

/// [`fetch_listed`] for depot A with sub-account 55, `more` accounts listed after it.
fn fetch_with_sub(more: &str, references: &[&str]) -> (Vec<String>, Vec<String>) {
    let own = depot_listed_as(&format!("{DEPOT_A}:55:280:12030000"));
    fetch_listed(own + more, &format!("{DEPOT_A}-55"), references)
}

#[test]
fn an_entry_without_the_sub_account_reaches_its_depot() {
    let fits = format!("::{DEPOT_A}::280:12030000");
    let references = [
        fits.as_str(),
        &format!("::{DEPOT_A}:01:280:12030000"),
        &format!("::{DEPOT_A}::280:10000000"),
        &format!("::{DEPOT_A}"),
        &format!("::{DEPOT_B}:01:280:12030000"),
        "::599999999::280:12030000",
        "DE89370400440532013000:COBADEFFXXX",
        "",
    ];
    let (loaded, log) = fetch_with_sub("", &references);
    assert_eq!(loaded, [fits.as_str()]);

    // the log counts why the others have no account, and names none of them
    let line = "mailbox: unassigned: iban_unknown=1 number_missing=1 number_unknown=1 blz_missing=1 blz_other=1 sub_only_entry=1 sub_only_account=0 sub_other=1 several=0 shared_key=0 account: has_iban=false has_sub=true";
    assert!(log.iter().any(|l| l == line), "{log:?}");
    for l in log.iter().filter(|l| l.starts_with("mailbox: ")) {
        for private in [DEPOT_A, DEPOT_B, "599999999", "DE89", "Depotauszug"] {
            assert!(!l.contains(private), "{l}");
        }
    }
}

#[test]
fn a_number_two_accounts_carry_needs_the_sub_account() {
    let open = format!("::{DEPOT_A}::280:12030000");
    let exact = format!("::{DEPOT_A}:55:280:12030000");
    assert_eq!(fetch_with_sub("", &[&open, &exact]).0.len(), 2);
    // the second account allows no order GiroCrab fetches with: only the user parameters list
    // it. Without a bank code it is one of the login's bank.
    for blz in ["12030000", ""] {
        let unused = listed(&format!("{DEPOT_A}:66:280:{blz}"), "", "HKPOF:1");
        let (loaded, log) = fetch_with_sub(&unused, &[&open, &exact]);
        assert_eq!(loaded, [exact.as_str()]);
        assert!(log.iter().any(|l| l.contains(" several=1 ")), "{log:?}");
    }
    // an account without a sub-account is named exactly, whatever else is listed
    let unused = listed(&format!("{DEPOT_A}:66:280:12030000"), "", "HKPOF:1");
    let (loaded, _) = fetch_listed(parameters() + &unused, DEPOT_A, &[&open]);
    assert_eq!(loaded, [open.as_str()]);
}

#[test]
fn only_a_dkb_depot_may_lack_its_sub_account_in_the_entry() {
    let label = format!("{DEPOT_A}-55");
    let other_bank = depot_listed_as(&format!("{DEPOT_A}:55:280:10000000"));
    let cash = depot_listed_as("599999999::280:12030000")
        + &listed(
            &format!("{DEPOT_A}:55:280:12030000"),
            "",
            "HKSAL:1+HKPOF:1+HKKAA:1",
        );
    for (parameters, blz) in [(other_bank, "10000000"), (cash, "12030000")] {
        let open = format!("::{DEPOT_A}::280:{blz}");
        let (loaded, log) = fetch_listed(parameters, &label, &[&open]);
        assert!(loaded.is_empty(), "{blz}");
        assert!(log.iter().any(|l| l.contains(" sub_only_account=1 ")));
    }
}

#[test]
fn an_account_replaced_in_the_user_parameters_still_counts() {
    const IBAN: &str = "DE89370400440532013000";
    let cash = |sub: &str| {
        let reference = format!("{DEPOT_A}:{sub}:280:12030000");
        listed(&reference, IBAN, "HKSAL:1+HKPOF:1+HKKAA:1")
    };
    let open = format!("::{DEPOT_A}::280:12030000");
    let by_iban = format!("{IBAN}:COBADEFFXXX:{DEPOT_A}::280:12030000");
    // a cash account listed after the depot, with the same number and sub-account
    let (loaded, log) = fetch_listed(parameters() + &cash(""), IBAN, &[&open, &by_iban]);
    assert_eq!(loaded, [by_iban.as_str()]);
    assert!(log.iter().any(|l| l.contains(" several=1 ")), "{log:?}");
    // the same if only HKWPD tells the depot from the cash account
    let same = format!("{DEPOT_A}::280:12030000");
    let two = depot_listed_as("599999999::280:12030000")
        + &listed(&same, "", "HKWPD:1+HKPOF:1+HKKAA:1")
        + &listed(&same, "", "HKSAL:1+HKPOF:1+HKKAA:1");
    assert!(fetch_listed(two, DEPOT_A, &[&open]).0.is_empty());
    // and before it
    let depot = depot_listed_as(&format!("{DEPOT_A}:55:280:12030000"));
    let (loaded, _) = fetch_listed(cash("55") + &depot, &format!("{DEPOT_A}-55"), &[&open]);
    assert!(loaded.is_empty());
}

#[test]
fn a_repeated_account_list_does_not_make_an_account_its_own_rival() {
    // the bank sends the list with every dialog: the account of the other bank replaces and is
    // replaced each time, depot A stays the one listed last
    let depot = |blz: &str| {
        let reference = format!("{DEPOT_A}::280:{blz}");
        listed(&reference, "", "HKWPD:1+HKPOF:1+HKKAA:1")
    };
    let list = depot_listed_as("599999999::280:12030000") + &depot("10000000") + &depot("12030000");
    let own = format!("::{DEPOT_A}::280:12030000");
    let other = format!("::{DEPOT_A}::280:10000000");
    let (loaded, _) = fetch_listed(list, DEPOT_A, &[&own, &other]);
    assert_eq!(loaded, [own.as_str()]);
}

#[test]
fn titles_leave_the_account_out() {
    let (acc, _) = account(GIRO, "0000202051", &[]);
    for (subject, title) in [
        (
            "Kontoauszug    8/2025 vom 07.08.2025 zu Konto 0000202051",
            "Kontoauszug 8/2025 vom 07.08.2025",
        ),
        (
            "Kreditkartenabrechnung vom 22.07.2025 zu Kreditkarte 4999 XXXX XXXX 1234",
            "Kreditkartenabrechnung vom 22.07.2025",
        ),
        (
            "Entgeltaufstellung DE02120300000000202051 2025",
            "Entgeltaufstellung 2025",
        ),
        ("Hauptversammlung Muster AG", "Hauptversammlung Muster AG"),
        ("zu 0000202051", "zu"),
        ("", "Dokument aus dem Postfach"),
    ] {
        assert_eq!(mailbox::title(subject, &acc), title);
    }
}

/// The login in a weekly sync, everything due: its accounts allow HKSAL and the mailbox.
fn weekly(url: &str, state: Option<FinTsState>) -> (FinTsConnector, ConnectContext) {
    let mut c = connector(
        "12030000",
        serde_json::json!({"HKPOF": [2], "HKKAA": [2], "HKEKP": [2], "HKSAL": [7], "HKTAN": [7]}),
    );
    c.st.sec_func = "946".into();
    c.st.tan_required.insert("HKKAA".into(), true);
    if let Some(st) = state {
        c.st = st;
    }
    c.stored = c.st.clone();
    c.url = url.into();
    c.product_id = "TESTPRODUCT".into();
    let allowed = ["HKPOF", "HKKAA", "HKEKP", "HKSAL"];
    c.upd = vec![
        account(GIRO, "0000202051", &allowed).1.unwrap(),
        account("", DEPOT_A, &allowed).1.unwrap(),
        account("", DEPOT_B, &allowed).1.unwrap(),
    ];
    let ctx = ConnectContext {
        documents: Documents::On {
            statements: vec![GIRO.into(), DEPOT_A.into(), DEPOT_B.into()],
            catchup_since: None,
        },
        ..test_ctx()
    };
    (c, ctx)
}

/// `n` documents of today.
fn recent(prefix: &str, account: &str, n: u32) -> String {
    let today = crate::dates::iso(crate::dates::today()).replace('-', "");
    (0..n)
        .map(|i| entry(&format!("{prefix}-{i}"), "Mitteilung", &today, account))
        .collect()
}

#[tokio::test]
async fn the_weekly_fetch_takes_few_and_recent_documents_after_all_accounts() {
    let list = [
        settlements("old", DEPOT_A, 5),
        recent("a", DEPOT_A, 15),
        recent("b", DEPOT_B, 1),
    ];
    let (url, asked) = bank(vec![list.concat()], all_documents());
    let mut state = None;
    for loaded in [11, 5, 0] {
        let (mut c, ctx) = weekly(&url, state);
        let r = c.fetch(&ctx).await.unwrap();
        assert_eq!(r.documents.len(), loaded);
        assert_eq!(r.statements_fetched, [GIRO, DEPOT_A, DEPOT_B]);
        state = Some(c.st);
    }
    let asked = asked.lock().unwrap();
    assert!(asked.documents().iter().all(|d| !d.starts_with("old")));
    let orders: Vec<&str> = asked.orders.iter().map(String::as_str).collect();
    assert_eq!(orders[..4], ["HKSAL", "HKSAL", "HKSAL", "HKPOF"]);
}

#[tokio::test]
async fn a_mailbox_error_in_the_weekly_fetch_costs_no_account() {
    for reply in [None, Some(refused("9800"))] {
        let list = recent("a", DEPOT_A, 3) + &recent("b", DEPOT_B, 1);
        let (url, asked) = bank(vec![list], Box::new(move |_, _| reply.clone()));
        let (mut c, ctx) = weekly(&url, None);
        let r = c.fetch(&ctx).await.unwrap();
        assert_eq!(r.accounts.len(), 3);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert_eq!(r.statements_fetched, [GIRO], "the depots stay due");
        assert_eq!(asked.lock().unwrap().documents(), ["a-0"], "stops there");
    }
}

#[tokio::test]
async fn a_refused_document_does_not_stop_the_other_accounts_of_the_week() {
    let list = recent("a", DEPOT_A, 1) + &recent("b", DEPOT_B, 1);
    let (url, asked) = bank(
        vec![list],
        Box::new(|_, id| {
            Some(if id == "a-0" {
                refused("9160")
            } else {
                document(id)
            })
        }),
    );
    let (mut c, ctx) = weekly(&url, None);
    let r = c.fetch(&ctx).await.unwrap();
    assert_eq!(
        r.statements_fetched,
        [GIRO, DEPOT_B],
        "the refused one stays due"
    );
    assert_eq!(asked.lock().unwrap().documents(), ["a-0", "b-0"]);
    assert_eq!(r.documents.len(), 1);
    assert_eq!(
        r.documents[0].source_url,
        "fints:hkkaa:12030000:500000002:b-0"
    );
}

#[tokio::test]
async fn the_weekly_fetch_never_turns_to_hkekp() {
    // nothing for the cash account, or the list refused
    for (pages, fetched) in [(vec![recent("j", JOINT, 1)], 3), (vec![], 0)] {
        let (url, asked) = bank(pages, all_documents());
        let (mut c, ctx) = weekly(&url, None);
        c.st.pending_receipts = vec!["code".into()];
        let r = c.fetch(&ctx).await.unwrap();
        assert!(r.documents.is_empty() && r.accounts.len() == 3);
        assert_eq!(r.statements_fetched.len(), fetched);
        let asked = asked.lock().unwrap();
        assert_eq!((asked.count("HKEKP"), asked.count("HKQTG")), (0, 0));
    }
}

#[tokio::test]
async fn the_weekly_fetch_stops_at_an_approval_and_does_not_ask_again() {
    const PUSH: &str =
        "HIRMS:3:2:4+3955::Bitte in der App freigeben.'HITAN:4:7:4+4++TASK2+Bitte freigeben.'";
    let list = recent("a", DEPOT_A, 3) + &recent("b", DEPOT_B, 1);
    let (url, asked) = bank(vec![list], Box::new(|_, _| Some(head(PUSH).into_bytes())));
    let (mut c, mut ctx) = weekly(&url, None);
    // also in a sync the user started: these documents are not what was asked for
    let (prompt, mut questions) = crate::connectors::FetchPrompt::channel();
    ctx.prompt = Some(prompt);
    let r = c.fetch(&ctx).await.unwrap();
    assert!(questions.try_recv().is_err(), "no question");
    assert!(r.documents.is_empty() && !r.approval_skipped);
    // not due again before next week
    for label in [GIRO, DEPOT_A, DEPOT_B] {
        assert!(r.statements_fetched.iter().any(|l| l == label), "{label}");
    }
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.documents(), ["a-0"]);
        assert_eq!(asked.count("HKTAN"), 1, "no status query");
    }
    let (mut c, ctx) = weekly(&url, Some(c.st));
    c.fetch(&ctx).await.unwrap();
    let asked = asked.lock().unwrap();
    assert_eq!(
        (asked.count("HKPOF"), asked.documents().len()),
        (1, 1),
        "next week neither"
    );
}

#[tokio::test]
async fn refused_documents_do_not_block_older_ones() {
    // the three newest never come; once each, once ending the dialog
    for code in ["9160", "9800"] {
        let (url, asked) = bank(
            vec![settlements("a", DEPOT_A, 5)],
            Box::new(move |_, id| {
                let never = ["a-5", "a-4", "a-3"].contains(&id);
                Some(if never { refused(code) } else { document(id) })
            }),
        );
        let l = login(&url);
        let mut errors = 0;
        while l.titles(DEPOT_A).len() < 2 {
            errors += usize::from(l.fetch(DEPOT_A).await.is_err());
            assert!(errors <= 3, "{:?}", asked.lock().unwrap().documents());
        }
        assert_eq!(errors, if code == "9160" { 1 } else { 3 });
    }
}

#[tokio::test]
async fn without_a_usable_mailbox_the_cash_account_uses_hkekp() {
    // no entry for the account, or the list refused
    for (pages, warnings) in [(vec![recent("j", JOINT, 1)], 0), (vec![], 1)] {
        let (url, asked) = bank(pages, all_documents());
        let l = login(&url);
        let s = l.fetch(GIRO).await.unwrap();
        assert_eq!((s.documents_imported, s.warnings.len()), (1, warnings));
        assert_eq!(asked.lock().unwrap().count("HKEKP"), 1);
        assert!(asked.lock().unwrap().documents().is_empty());
        // the depot has no such way: the refusal is reported
        assert_eq!(l.fetch(DEPOT_A).await.is_err(), warnings == 1);
        assert_eq!(asked.lock().unwrap().count("HKEKP"), 1);
    }
}

#[tokio::test]
async fn a_fetch_holds_a_limited_amount_of_data() {
    let (url, _) = bank(vec![settlements("a", DEPOT_A, 3)], all_documents());
    let (mut c, mut ctx) = weekly(&url, None);
    ctx.documents = Documents::StatementsOnly(DEPOT_A.into());
    c.mailbox_bytes = mailbox::MAX_HELD_BYTES - 1;
    let r = c.fetch(&ctx).await.unwrap();
    assert_eq!(r.documents.len(), 1);
    assert!(r.warnings[0].contains(": 2."), "{:?}", r.warnings);
}

#[tokio::test]
async fn a_pdf_is_found_among_several_formats() {
    let two = |id: &str, formats: &str| {
        let e = entry(id, "Mitteilung", "20250701", DEPOT_A);
        e.replace("4:PDF:1", formats)
    };
    let list = two("both", "2:TEXT:1+4:PDF:1") + &two("text", "2:TEXT:1");
    let (url, asked) = bank(vec![list], all_documents());
    let s = login(&url).fetch(DEPOT_A).await.unwrap();
    assert_eq!(s.documents_imported, 1);
    assert_eq!(asked.lock().unwrap().documents(), ["both"]);
}

#[test]
fn the_log_takes_only_real_return_codes() {
    let bank = |code: &str| CoreError::Bank {
        code: code.into(),
        message: String::new(),
    };
    assert_eq!(mailbox::error_code(&bank("9160")), "9160");
    assert_eq!(mailbox::error_code(&bank("Konto 500000001")), "other");
}
