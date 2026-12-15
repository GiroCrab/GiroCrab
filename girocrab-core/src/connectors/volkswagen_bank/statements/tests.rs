use std::collections::HashSet;

use serde_json::json;

use super::*;
use crate::secret::SecretJson;

/// ZIP with the given members, built the way the reader walks it.
fn zip(members: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in members {
        let packed = if deflate {
            miniz_oxide::deflate::compress_to_vec(data, 6)
        } else {
            data.to_vec()
        };
        let method: u16 = if deflate { 8 } else { 0 };
        let offset = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[0; 22]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&[0; 2]);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        let mut head = vec![0u8; 46];
        head[..4].copy_from_slice(b"PK\x01\x02");
        head[10..12].copy_from_slice(&method.to_le_bytes());
        head[16..20].copy_from_slice(&crc32(data).to_le_bytes());
        head[20..24].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        head[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
        head[42..46].copy_from_slice(&offset.to_le_bytes());
        dir.extend(head);
        dir.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend(&dir);
    let mut end = vec![0u8; 22];
    end[..4].copy_from_slice(b"PK\x05\x06");
    end[10..12].copy_from_slice(&(members.len() as u16).to_le_bytes());
    end[16..20].copy_from_slice(&start.to_le_bytes());
    out.extend(end);
    out
}

#[test]
fn zip_with_one_pdf_is_unpacked() {
    let pdf: &[u8] = b"%PDF-1.7 demo demo demo demo";
    for deflate in [false, true] {
        let z = zip(&[("Kontoauszug-1-2026-10.pdf", pdf)], deflate);
        assert_eq!(single_pdf(&z).as_deref(), Some(pdf), "deflate {deflate}");
        // every truncation is refused without a panic
        for n in 0..z.len() {
            assert_eq!(single_pdf(&z[..n]), None);
        }
    }
    assert_eq!(
        single_pdf(&zip(&[("a.pdf", pdf), ("b.pdf", pdf)], false)),
        None
    );
    assert_eq!(single_pdf(&zip(&[("a.pdf", b"<html>")], false)), None);
    assert_eq!(single_pdf(&zip(&[("a.txt", pdf)], false)), None);
    assert_eq!(single_pdf(b"{\"Status\":\"GeneralError\"}"), None);
}

#[derive(Default)]
struct Fake {
    /// One answer per list call; further calls list nothing.
    years: Vec<Vec<Value>>,
    broken: HashSet<String>,
    ranges: Vec<(String, String)>,
    downloaded: Vec<String>,
}

#[async_trait]
impl Archive for Fake {
    async fn list(&mut self, from: Date, to: Date) -> CoreResult<Value> {
        let items = self
            .years
            .get(self.ranges.len())
            .cloned()
            .unwrap_or_default();
        self.ranges.push((from.to_string(), to.to_string()));
        Ok(json!({ "ArchiveDocumentInfos": items }))
    }
    async fn download(&mut self, id: &str) -> CoreResult<Vec<u8>> {
        self.downloaded.push(id.to_string());
        if self.broken.contains(id) {
            return Err(CoreError::protocol("broken"));
        }
        Ok(zip(&[("x.pdf", b"%PDF-1.7")], true))
    }
}

fn item(account: &str, id: &str) -> Value {
    json!({"Id": id, "RelatedAccountNumber": account,
           "CreationDate": "2026-10-31T23:00:00.0000000Z"})
}

fn wanted() -> HashMap<String, String> {
    HashMap::from([("111".to_string(), "DE00111".to_string())])
}

fn today() -> Date {
    jiff::civil::date(2026, 12, 4)
}

#[tokio::test]
async fn only_new_statements_of_the_chosen_account_are_loaded() {
    let mut archive = Fake {
        years: vec![
            vec![item("111", "111-2026-10"), item("222", "222-2026-10")],
            vec![item("111", "111-2025-10")],
        ],
        ..Default::default()
    };
    let mut known = KnownDocuments::default();
    known.insert("111:111-2025-10".into());
    let out = fetch(
        &mut archive,
        &wanted(),
        &mut known,
        today(),
        ALL_YEARS,
        &CancelFlag::default(),
    )
    .await
    .unwrap();
    assert_eq!(archive.downloaded, ["111-2026-10"]);
    // stops at the first empty older year; the years do not overlap
    assert_eq!(
        archive.ranges,
        [
            ("2025-12-04".into(), "2026-12-04".into()),
            ("2024-12-03".into(), "2025-12-03".into()),
            ("2023-12-02".into(), "2024-12-02".into()),
        ]
    );
    assert!(!out.incomplete && out.warnings.is_empty());
    let d = &out.documents[0];
    assert_eq!(d.account_ref, "DE00111");
    assert_eq!(d.title, "Kontoauszug 2026-10");
    assert_eq!(d.date, "2026-11-01");
    assert_eq!(d.file_name, "Kontoauszug-111-2026-10.pdf");
    // the type every other connector stores statements under
    assert_eq!(d.doc_type, "kontoauszug");
    assert!(known.contains("111:111-2026-10"));
}

#[tokio::test]
async fn a_failed_download_is_reported_and_tried_again() {
    let mut archive = Fake {
        years: vec![vec![item("111", "111-2026-10"), item("111", "111-2026-11")]],
        broken: HashSet::from(["111-2026-11".to_string()]),
        ..Default::default()
    };
    let mut known = KnownDocuments::default();
    let out = fetch(
        &mut archive,
        &wanted(),
        &mut known,
        today(),
        1,
        &CancelFlag::default(),
    )
    .await
    .unwrap();
    assert_eq!(out.documents.len(), 1);
    assert!(out.incomplete && out.warnings.len() == 1);
    assert!(!out.warnings[0].contains("111"), "{}", out.warnings[0]);
    assert!(!known.contains("111:111-2026-11"));

    // nothing at all came through: an error
    let mut archive = Fake {
        years: vec![vec![item("111", "111-2026-11")]],
        broken: HashSet::from(["111-2026-11".to_string()]),
        ..Default::default()
    };
    assert!(
        fetch(
            &mut archive,
            &wanted(),
            &mut known,
            today(),
            1,
            &CancelFlag::default()
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn the_last_ten_digits_name_the_account_too() {
    let long = HashMap::from([("990000012345".to_string(), "DE00LONG".to_string())]);
    let mut archive = Fake {
        years: vec![vec![item("0000012345", "0000012345-2026-10")]],
        ..Default::default()
    };
    let mut known = KnownDocuments::default();
    let out = fetch(
        &mut archive,
        &long,
        &mut known,
        today(),
        1,
        &CancelFlag::default(),
    )
    .await
    .unwrap();
    assert_eq!(out.documents[0].account_ref, "DE00LONG");
    assert_eq!(out.documents[0].title, "Kontoauszug 2026-10");
}

#[tokio::test]
async fn documents_that_fit_no_account_are_not_dropped_silently() {
    let mut archive = Fake {
        years: vec![vec![item("999", "999-2026-10")]],
        ..Default::default()
    };
    let mut known = KnownDocuments::default();
    let out = fetch(
        &mut archive,
        &wanted(),
        &mut known,
        today(),
        1,
        &CancelFlag::default(),
    )
    .await
    .unwrap();
    assert!(out.documents.is_empty());
    assert_eq!(out.warnings.len(), 1);
}

/// The hints of a fetch that brings nothing.
async fn hint(archive: &mut Fake, known: &mut KnownDocuments) -> String {
    let out = fetch(
        archive,
        &wanted(),
        known,
        today(),
        1,
        &CancelFlag::default(),
    )
    .await
    .unwrap();
    assert!(out.documents.is_empty() && out.warnings.is_empty());
    out.hints.join(" ")
}

#[tokio::test]
async fn an_empty_result_says_why() {
    let mut known = KnownDocuments::default();
    let empty = hint(&mut Fake::default(), &mut known).await;
    assert!(empty.contains("Online-Archiv"), "{empty}");
    known.insert("111:111-2026-10".into());
    let mut archive = Fake {
        years: vec![vec![item("111", "111-2026-10")]],
        ..Default::default()
    };
    let old = hint(&mut archive, &mut known).await;
    assert!(old.contains(": 1."), "{old}");
}

#[test]
fn list_answers_are_read_strictly() {
    let w = wanted();
    assert!(parse_list(&json!({}), &w).is_err());
    // an entry without id or date is left out and counted
    let no_id = json!({"ArchiveDocumentInfos": [{"RelatedAccountNumber": "111", "CreationDate": "2026-10-01"}]});
    assert_eq!(parse_list(&no_id, &w).unwrap(), (vec![], true, 1));
    let bad_day = json!({"ArchiveDocumentInfos": [{"Id": 7, "RelatedAccountNumber": "111", "CreationDate": "soon"}]});
    assert_eq!(parse_list(&bad_day, &w).unwrap(), (vec![], true, 1));
    let day = json!({"ArchiveDocumentInfos": [{"Id": 7, "RelatedAccountNumber": "111", "CreationDate": "2026-10-01"}]});
    let (entries, any, unreadable) = parse_list(&day, &w).unwrap();
    assert!(any && unreadable == 0);
    assert_eq!(entries[0].date, jiff::civil::date(2026, 10, 1));
    assert_eq!(title(&entries[0]), "Kontoauszug 2026-10-01");
}

#[tokio::test]
async fn an_unreadable_entry_does_not_hold_back_the_other_accounts() {
    let wanted = HashMap::from([
        ("111".to_string(), "DE00111".to_string()),
        ("333".to_string(), "DE00333".to_string()),
    ]);
    let broken = json!({"RelatedAccountNumber": "111", "CreationDate": "2026-10-31"});
    let mut archive = Fake {
        years: vec![vec![broken, item("333", "333-2026-10")]],
        ..Default::default()
    };
    let mut known = KnownDocuments::default();
    let out = fetch(
        &mut archive,
        &wanted,
        &mut known,
        today(),
        1,
        &CancelFlag::default(),
    )
    .await
    .unwrap();
    assert_eq!(archive.downloaded, ["333-2026-10"]);
    assert_eq!(out.documents[0].account_ref, "DE00333");
    // reported, and tried again next time
    assert!(out.incomplete);
    assert!(out.warnings[0].contains('1'), "{:?}", out.warnings);
}

#[test]
fn a_sync_reaches_back_to_the_day_retrieval_was_switched_off() {
    let today = today();
    assert_eq!(sync_years(None, today), 1);
    assert_eq!(sync_years(Some("2026-06-01"), today), 1);
    // the first year ends at 2025-12-04, the second at 2024-12-03
    assert_eq!(sync_years(Some("2025-12-04"), today), 1);
    assert_eq!(sync_years(Some("2025-12-03"), today), 2);
    assert_eq!(sync_years(Some("2024-12-04"), today), 2);
    assert_eq!(sync_years(Some("2024-12-02"), today), 3);
    assert_eq!(sync_years(Some("1990-01-01"), today), ALL_YEARS);
    assert_eq!(sync_years(Some("kaputt"), today), 1);
}

#[tokio::test]
async fn the_catch_up_years_are_all_listed() {
    let mut archive = Fake {
        years: vec![
            vec![item("111", "111-2026-10")],
            vec![item("111", "111-2025-10")],
            vec![item("111", "111-2024-10")],
        ],
        ..Default::default()
    };
    let mut known = KnownDocuments::default();
    let years = sync_years(Some("2024-01-15"), today());
    let out = fetch(
        &mut archive,
        &wanted(),
        &mut known,
        today(),
        years,
        &CancelFlag::default(),
    )
    .await
    .unwrap();
    assert_eq!(out.documents.len(), 3);
    assert_eq!(archive.ranges.last().unwrap().0, "2023-12-02");
}

#[test]
fn a_member_with_a_wrong_checksum_is_refused() {
    let pdf: &[u8] = b"%PDF-1.7 demo";
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    for deflate in [false, true] {
        let mut z = zip(&[("a.pdf", pdf)], deflate);
        let dir = z.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        z[dir + 16] ^= 1;
        assert_eq!(single_pdf(&z), None, "deflate {deflate}");
    }
}

#[tokio::test]
async fn a_cancelled_sync_sends_no_further_request() {
    let mut archive = Fake {
        years: vec![vec![item("111", "111-2026-10")]],
        ..Default::default()
    };
    let cancelled = CancelFlag::default();
    cancelled.set();
    let mut known = KnownDocuments::default();
    let r = fetch(&mut archive, &wanted(), &mut known, today(), 1, &cancelled).await;
    assert!(matches!(r, Err(CoreError::SessionClosed)));
    assert!(archive.ranges.is_empty() && archive.downloaded.is_empty());
}

/// A vault with one Volkswagen Bank login that remembers the statements `A` and `B`, both
/// stored as documents; the login's state also holds a key the list does not own.
fn vault_with_two_statements() -> (
    crate::test_support::TempDir,
    std::sync::Arc<crate::vault::Vault>,
    i64,
    [i64; 2],
) {
    let dir = crate::test_support::TempDir::new("girocrab-vw-statements");
    let path = dir.join("v.db");
    let v = crate::vault::Vault::open(path.to_string_lossy().to_string(), vec![6u8; 32]).unwrap();
    let login = v
        .add_bank_connection(
            crate::models::ConnectorKind::VolkswagenBank,
            String::new(),
            "login".into(),
        )
        .unwrap();
    let db = v.db().unwrap();
    crate::vault::connections::store_state(
        &db,
        login,
        &SecretJson::from(json!({"documents": ["123:A", "123:B"], "other": 1})),
    )
    .unwrap();
    let ids = ["A", "B"].map(|id| {
        crate::documents::insert_doc(
            &db,
            None,
            None,
            "Kontoauszug",
            "kontoauszug",
            "application/pdf",
            "k.pdf",
            id.as_bytes(),
            &format!("volkswagenbank:archive:{id}"),
            "2026-10-31",
        )
        .unwrap()
        .unwrap()
    });
    drop(db);
    (dir, v, login, ids)
}

fn remembered(v: &crate::vault::Vault, login: i64) -> Value {
    let state: SecretJson = v
        .db()
        .unwrap()
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1",
            [login],
            |r| r.get(0),
        )
        .unwrap();
    state.with_value(|s| s.clone())
}

#[test]
fn deleting_a_statement_makes_the_login_fetch_it_again() {
    let (_dir, v, login, [a, _]) = vault_with_two_statements();
    v.delete_document(a).unwrap();
    let state = remembered(&v, login);
    assert_eq!(state["documents"], json!(["123:B"]));
    assert_eq!(state["other"], 1);
}

#[test]
fn deleting_another_document_keeps_the_remembered_statements() {
    let (_dir, v, login, _) = vault_with_two_statements();
    let other = crate::documents::insert_doc(
        &v.db().unwrap(),
        None,
        None,
        "Beleg",
        "beleg",
        "application/pdf",
        "b.pdf",
        b"x",
        "shop:1",
        "2026-10-31",
    )
    .unwrap()
    .unwrap();
    v.delete_document(other).unwrap();
    assert_eq!(
        remembered(&v, login)["documents"],
        json!(["123:A", "123:B"])
    );
}
