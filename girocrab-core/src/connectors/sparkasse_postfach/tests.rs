use std::collections::VecDeque;
use std::sync::Mutex;

use async_trait::async_trait;
use url::Url;

use super::*;
use crate::connectors::{CancelFlag, FetchPrompt};
use crate::secret::SecretJson;
use crate::secret::SecretString;

const TEST_BLZ: &str = "29050101";
const TEST_ACCT: &str = "12345678";
const OTHER_ACCT: &str = "87654321";

fn test_iban() -> String {
    german_iban(TEST_BLZ, TEST_ACCT).expect("valid synthetic IBAN")
}

fn other_iban() -> String {
    german_iban(TEST_BLZ, OTHER_ACCT).expect("valid synthetic IBAN")
}

fn test_ctx(prompt: Option<FetchPrompt>) -> ConnectContext {
    ConnectContext {
        connection_id: 1,
        login_name: "max.muster".into(),
        secret: SecretString::new("12345".into()),
        prompt,
        ..Default::default()
    }
}

fn build_zip(entries: &[(&[u8], &[u8], bool, bool)]) -> Vec<u8> {
    // (name_bytes, data, deflate, utf8_flag)
    let mut zip = Vec::new();
    let mut central = Vec::new();
    for (name, data, deflate, utf8) in entries {
        let lfh_off = zip.len() as u32;
        let flags: u16 = if *utf8 { 0x0800 } else { 0 };
        let (method, body): (u16, Vec<u8>) = if *deflate {
            (8, miniz_oxide::deflate::compress_to_vec(data, 6))
        } else {
            (0, data.to_vec())
        };
        zip.extend_from_slice(b"PK\x03\x04");
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&flags.to_le_bytes());
        zip.extend_from_slice(&method.to_le_bytes());
        zip.extend_from_slice(&[0; 8]); // time, date, crc
        zip.extend_from_slice(&(body.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(name);
        zip.extend_from_slice(&body);

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&flags.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0; 8]);
        central.extend_from_slice(&(body.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&lfh_off.to_le_bytes());
        central.extend_from_slice(name);
    }
    let cd_off = zip.len() as u32;
    let cd_len = central.len() as u32;
    zip.extend_from_slice(&central);
    zip.extend_from_slice(b"PK\x05\x06");
    zip.extend_from_slice(&[0; 4]);
    zip.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    zip.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    zip.extend_from_slice(&cd_len.to_le_bytes());
    zip.extend_from_slice(&cd_off.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip
}

#[derive(Default)]
struct MockPortal {
    gets: Mutex<VecDeque<CoreResult<Page>>>,
    posts: Mutex<VecDeque<CoreResult<Page>>>,
    post_bins: Mutex<VecDeque<CoreResult<Binary>>>,
    multiparts: Mutex<VecDeque<CoreResult<Binary>>>,
    get_bins: Mutex<VecDeque<CoreResult<Binary>>>,
    sca: Mutex<VecDeque<CoreResult<ScaStatus>>>,
    cookies: Mutex<Vec<(String, String)>>,
    posted: Mutex<Vec<(String, Vec<(String, String)>)>>,
    events: Mutex<Vec<String>>,
}

#[async_trait]
impl Portal for MockPortal {
    fn seed_cookies(&self, cookies: &[(String, String)]) {
        self.cookies.lock().unwrap().extend(cookies.iter().cloned());
    }
    fn cookies(&self) -> Vec<(String, String)> {
        self.cookies.lock().unwrap().clone()
    }
    async fn get(&self, path: &str) -> CoreResult<Page> {
        self.gets
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(CoreError::protocol(format!("unexpected GET {path}"))))
    }
    async fn post(&self, path: &str, fields: &[(String, String)]) -> CoreResult<Page> {
        self.events.lock().unwrap().push(format!("post:{path}"));
        self.posted
            .lock()
            .unwrap()
            .push((path.to_string(), fields.to_vec()));
        if path.contains("logout") {
            return Ok(Page::default());
        }
        self.posts
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(CoreError::protocol(format!("unexpected POST {path}"))))
    }
    async fn post_binary(&self, path: &str, fields: &[(String, String)]) -> CoreResult<Binary> {
        self.posted
            .lock()
            .unwrap()
            .push((path.to_string(), fields.to_vec()));
        self.post_bins
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(CoreError::protocol(format!("unexpected POST_BIN {path}"))))
    }
    async fn post_multipart(&self, path: &str, fields: &[(String, String)]) -> CoreResult<Binary> {
        self.posted
            .lock()
            .unwrap()
            .push((path.to_string(), fields.to_vec()));
        self.multiparts
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(CoreError::protocol(format!("unexpected MULTIPART {path}"))))
    }
    async fn get_binary(&self, path: &str) -> CoreResult<Binary> {
        self.get_bins
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(CoreError::protocol(format!("unexpected GET_BIN {path}"))))
    }
    async fn sca_status(&self, _action: &str) -> CoreResult<ScaStatus> {
        let res = self
            .sca
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(ScaStatus::Approved));
        if let Ok(ref s) = res {
            self.events.lock().unwrap().push(format!("sca:{s:?}"));
        }
        res
    }
}

const NAME_STEP: &str = r#"<html><body data-wfid="POSTBOX_PROXY_SHOW_MESSAGES">
<form action="/de/home/onlinebanking/e_postfach.html?sp:ac=s1" method="post">
  <input type="submit" name="def" value="Submit">
  <label for="u1">Anmeldename</label>
  <input type="text" id="u1" name="user" value="-">
  <input type="password" name="hidden_pw" value="">
  <input type="submit" name="go" value="Weiter">
</form></body></html>"#;

const PIN_STEP: &str = r#"<html><body data-wfid="POSTBOX_PROXY_SHOW_MESSAGES">
<form action="/de/home/onlinebanking/e_postfach.html?sp:ac=s2" method="post">
  <input type="submit" name="def" value="Submit">
  <input type="text" name="user" value="max.muster">
  <label for="p1">Online-Banking-PIN</label>
  <input type="password" id="p1" name="pin" value="">
  <input type="checkbox" name="trust" value="on">
  <input type="submit" name="login" value="Anmelden">
</form></body></html>"#;

const SAMMEL_SEND: &str = r#"<html><body data-wfid="NBF_POSTBOX_MULTIDOWNLOAD">
<form action="/de/home/onlinebanking/e_postfach/sammeldownload.html?sp:ac=m1" method="post">
  <input type="hidden" name="mh" value="v1">
  <input type="submit" name="send" value="Senden">
</form></body></html>"#;

const SAMMEL_SAVE: &str = r#"<html><body data-wfid="NBF_POSTBOX_MULTIDOWNLOAD">
<form action="/de/home/onlinebanking/e_postfach/sammeldownload.html?sp:ac=m2"
      method="post" enctype="multipart/form-data">
  <input type="hidden" name="sh" value="v2">
  <input type="submit" name="save" value="Speichern">
  <input type="submit" name="cancel" value="Abbrechen">
</form></body></html>"#;

fn inbox_page(page_ac: &str, rows_html: &str, pager_html: &str) -> String {
    format!(
        r#"<html><body data-wfid="NBF_POSTBOX_INBOX">
<form action="/de/home/logout.html" method="post">
  <input type="hidden" name="logout" value="logout">
  <button type="submit" name="lo">Abmelden</button>
</form>
<form action="/de/home/onlinebanking/e_postfach/Posteingang.html?sp:ac={page_ac}" method="post">
  <input type="hidden" name="tok" value="{page_ac}">
  <button type="submit" name="b_dl" disabled="disabled">Herunterladen</button>
  <button type="submit" name="b_del" disabled="disabled">Löschen</button>
  <table>{rows_html}</table>
  {pager_html}
  <input type="submit" name="trailing" value="Submit">
</form></body></html>"#
    )
}

// ------------------------------------------------------------------ portals & host validation

#[test]
fn every_curated_portal_is_sorted_unique_and_accepted() {
    let portals = portals::PORTALS;
    assert!(portals.len() >= 340);
    for pair in portals.windows(2) {
        assert!(
            pair[0].0 < pair[1].0,
            "PORTALS not strictly sorted at {} >= {}",
            pair[0].0,
            pair[1].0
        );
    }
    for &(blz, host) in portals {
        assert_eq!(blz.len(), 8);
        assert!(blz.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(portal_for_blz(blz), Some(host));
        assert!(portals::is_known_host(host), "host rejected: {host}");
        let base = Url::parse(&format!("https://{host}/")).unwrap();
        assert!(resolve_same_host(&base, host, ENTRY).is_ok());
    }
    // Spot-check non-"sparkasse" domain forms that an earlier regex rejected.
    for blz in ["20050550", "37050299", "70150000", "51050015", "28050100"] {
        assert!(portal_for_blz(blz).is_some(), "missing BLZ {blz}");
    }
    assert!(HttpPortal::new("s-attacker.de").is_err());
    assert!(HttpPortal::new("phish-sparkasse.de").is_err());
}

#[test]
fn resolve_same_host_blocks_prefix_spoofing_ports_userinfo_and_leaks() {
    let host = "www.sparkasse-bremen.de";
    let base = Url::parse(&format!("https://{host}/")).unwrap();
    assert!(resolve_same_host(&base, host, "/de/home/onlinebanking/e_postfach.html").is_ok());
    assert!(
        resolve_same_host(
            &base,
            host,
            "https://www.sparkasse-bremen.de/de/home/onlinebanking/e_postfach.html"
        )
        .is_ok()
    );

    for bad in [
        "https://www.sparkasse-bremen.de.evil.com/steal?sp:ac=SECRET_TOKEN",
        "https://www.sparkasse-bremen.de@evil.com/steal?sp:ac=SECRET_TOKEN",
        "https://www.sparkasse-bremen.de:8443/steal?sp:ac=SECRET_TOKEN",
        "http://www.sparkasse-bremen.de/downgrade?sp:ac=SECRET_TOKEN",
        "//evil.com/proto-relative?sp:ac=SECRET_TOKEN",
    ] {
        let err = resolve_same_host(&base, host, bad)
            .expect_err(&format!("must reject {bad}"))
            .to_string();
        assert!(!err.contains("SECRET_TOKEN"), "error leaked token: {err}");
    }
}

// ------------------------------------------------------------------ safety: never click Löschen or unknown submits

#[test]
fn next_page_button_fails_closed_without_boundary_and_never_clicks_delete() {
    // Missing closing </div> for pagerbuttons: a trailing "Löschen" submit MUST NOT be picked.
    let broken = r#"<div class="pagerbuttons">
        <div class="active"><input type="submit" name="p1" disabled value="1"></div>
        <input type="submit" name="del" value="Löschen">
        <input type="submit" name="sub" value="Submit">"#;
    assert_eq!(next_page_button(broken), None);

    // Valid nested-div pager (real Sparkasse markup): picks page 2, never trailing Submit/Löschen.
    let real_pager = r#"<div class="pagerbuttons">
        <div class="active"><span>Seite</span><input type="submit" name="p1" disabled="disabled" value="1" /></div>
        <div><input type="submit" name="p2" value="2" /></div>
        <div class="right"><input type="submit" name="pnext" value="&gt;&gt;" /></div>
    </div><input type="submit" name="del" value="Löschen">"#;
    assert_eq!(
        next_page_button(real_pager),
        Some(("p2".into(), "2".into()))
    );

    // On last page before ">>": picks ">>".
    let last_in_block = r#"<div class="pagerbuttons">
        <div><input type="submit" name="p1" value="1" /></div>
        <div class="active"><input type="submit" name="p2" disabled value="2" /></div>
        <div class="right"><input type="submit" name="pnext" value="&gt;&gt;" /></div>
    </div>"#;
    assert_eq!(
        next_page_button(last_in_block),
        Some(("pnext".into(), ">>".into()))
    );

    // On absolute last page (no button after active): returns None even with buttons outside.
    let very_last = r#"<div class="pagerbuttons">
        <div><input type="submit" name="p1" value="1" /></div>
        <div class="active"><input type="submit" name="p2" disabled value="2" /></div>
    </div><input type="submit" name="del" value="Löschen">"#;
    assert_eq!(next_page_button(very_last), None);
}

#[test]
fn download_button_rejects_delete_and_combo_labels() {
    let bad_html = r#"<form action="/Posteingang.html?sp:ac=1" method="post">
        <button type="submit" name="b1">Herunterladen und löschen</button>
        <button type="submit" name="b2">Löschen</button>
    </form>"#;
    let f = inbox_form(bad_html).unwrap();
    assert_eq!(download_button(&f), None);

    let good_html = r#"<form action="/Posteingang.html?sp:ac=1" method="post">
        <button type="submit" name="b_dl" disabled="disabled">Herunterladen</button>
        <button type="submit" name="b_del" disabled="disabled">Löschen</button>
    </form>"#;
    let f = inbox_form(good_html).unwrap();
    assert_eq!(
        download_button(&f),
        Some(("b_dl".into(), "Herunterladen".into()))
    );
}

#[test]
fn click_named_submit_fails_closed_when_button_missing() {
    let html = r#"<form action="/sammeldownload.html?sp:ac=m2" method="post" enctype="multipart/form-data">
        <input type="submit" name="cancel" value="Abbrechen">
        <input type="submit" name="del" value="Löschen">
    </form>"#;
    let mut f = multipart_form(html).unwrap();
    assert!(f.click_named_submit(&["Speichern"]).is_err());
}

#[test]
fn parse_sca_status_handles_real_fi_process_result_data() {
    let pending = r#"{"process":{"processResult":{"processResultData":{"rmCode":"0000","orderApproved":false}}}}"#;
    let approved = r#"{"process":{"processResult":{"processResultData":{"rmCode":"0000","orderApproved":true}}}}"#;
    let refused = r#"{"process":{"processResult":{"processResultData":{"rmCode":"3016","orderApproved":false}}}}"#;
    let err = r#"{"process":{"processResult":{"processResultData":{"rmCode":"9900","orderApproved":false}}}}"#;
    assert_eq!(parse_sca_status(pending), ScaStatus::Pending);
    assert_eq!(parse_sca_status(approved), ScaStatus::Approved);
    assert_eq!(
        parse_sca_status(refused),
        ScaStatus::Rejected("3016".into())
    );
    assert_eq!(parse_sca_status(err), ScaStatus::Rejected("9900".into()));
    let pending_no_bool = r#"{"process":{"processResult":{"processResultData":{"rmCode":0}}}}"#;
    assert_eq!(parse_sca_status(pending_no_bool), ScaStatus::Pending);
    assert_eq!(parse_sca_status("{}"), ScaStatus::ProtocolError);
    assert_eq!(
        parse_sca_status("<html>expired</html>"),
        ScaStatus::ProtocolError
    );
    assert_eq!(
        sp_ac_of("/de/home/login-online-banking/sca-legitimation.html?sp:ac=Ok1BSU5AcG9ydGFs%3D"),
        Some("Ok1BSU5AcG9ydGFs=".into())
    );
}

#[test]
fn two_step_login_with_hidden_password_is_classified_as_name_step() {
    let f = login_form(NAME_STEP).unwrap();
    assert_eq!(f.kind, FormKind::Name);
    let f2 = login_form(PIN_STEP).unwrap();
    assert_eq!(f2.kind, FormKind::Pin);
}

#[test]
fn row_checkbox_handles_attribute_order_quotes_entities_and_disabled() {
    let html = inbox_page(
        "p1",
        r##"<tr class="postbox-message-row"><td>
            <input value='tok&amp;1' name='cb' type='checkbox'>
            <a class="postbox-message" href="/doc">Kontoauszug 11/2026 vom 01.12.2026 zu Konto 0012345678</a>
        </td></tr>
        <tr class="postbox-message-row"><td>
            <input type="checkbox" name="cb" value="disabled_tok" disabled="disabled">
            <a class="postbox-message" href="/doc2">Gesperrtes Dokument</a>
        </td></tr>"##,
        "",
    );
    let (rows, _) = inbox_rows(&html);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].checkbox_value, "tok&1");
    assert_eq!(rows[0].account_number.as_deref(), Some(TEST_ACCT));
    assert_eq!(rows[0].date, "2026-12-01");
}

// ------------------------------------------------------------------ ZIP & matching

#[test]
fn unzip_handles_stored_deflated_cp437_directories_and_rejects_malformed() {
    // CP437: 0x84 = 'ä', 0x94 = 'ö', 0x81 = 'ü', 0xE1 = 'ß'
    let cp437_name = b"Kontoauszug_M\x84rz_2026.pdf";
    let zip = build_zip(&[
        (b"subdir/", b"", false, true),
        (b"stored.pdf", b"%PDF-1.4 stored", false, true),
        (cp437_name, b"%PDF-1.4 deflated", true, false),
    ]);
    let files = unzip(&zip).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].0, "stored.pdf");
    assert_eq!(files[1].0, "Kontoauszug_März_2026.pdf");

    // Truncated / malformed ZIP must return Err, never panic.
    for bad in [
        &b"PK\x05\x06"[..],
        &b"PK\x05\x06\x00\x00\x00\x00\x01\x00\x01\x00\xff\xff\xff\xff\xff\xff\xff\xff\x00\x00"[..],
        &zip[..zip.len() / 2],
    ] {
        assert!(unzip(bad).is_err());
    }
}

#[test]
fn matching_disambiguates_same_month_rows_handles_high_numbers_nfd_and_doc_types() {
    let acct = LoginAccount::new(test_iban(), &test_iban(), TEST_ACCT);
    let rows = [
        InboxRow {
            id: "a".into(),
            title: format!("Kontoauszug 105/2026 vom 15.11.2026 zu Konto {TEST_ACCT}"),
            date: "2026-11-15".into(),
            account_number: Some(TEST_ACCT.into()),
            checkbox_name: "cb".into(),
            checkbox_value: "t1".into(),
        },
        InboxRow {
            id: "b".into(),
            title: format!("Zinsabrechnung November 2026 vom 30.11.2026 zu Konto {TEST_ACCT}"),
            date: "2026-11-30".into(),
            account_number: Some(TEST_ACCT.into()),
            checkbox_name: "cb".into(),
            checkbox_value: "t2".into(),
        },
        InboxRow {
            id: "c".into(),
            title: format!("Steuerbescheinigung November 2026 vom 30.11.2026 zu Konto {TEST_ACCT}"),
            date: "2026-11-30".into(),
            account_number: Some(TEST_ACCT.into()),
            checkbox_name: "cb".into(),
            checkbox_value: "t3".into(),
        },
        InboxRow {
            id: "d".into(),
            // NFD umlaut: u + U+0308
            title: "Ihre Unterlagen zur Kontoero\u{0308}ffnung vom 01.12.2025".into(),
            date: "2025-12-01".into(),
            account_number: None,
            checkbox_name: "cb".into(),
            checkbox_value: "t4".into(),
        },
    ];
    let refs: Vec<&InboxRow> = rows.iter().collect();

    let zip = build_zip(&[
        (
            format!("dir/Steuerbescheinigung_November_2026_Konto_{TEST_ACCT}.PDF").as_bytes(),
            b"%PDF-1.4 steuer",
            false,
            true,
        ),
        (
            format!("Konto_00{TEST_ACCT}-Auszug_2026_0105.pdf").as_bytes(),
            b"%PDF-1.4 auszug105",
            false,
            true,
        ),
        (
            format!("Zinsabrechnung_November_2026_Konto_{TEST_ACCT}.pdf").as_bytes(),
            b"%PDF-1.4 zins",
            false,
            true,
        ),
        (
            b"Ihre_Unterlagen_zur_Kontoeroeffnung_vom_01_12_2025_AGB.pdf",
            b"%PDF-1.4 agb",
            false,
            true,
        ),
    ]);

    let (docs, covered) =
        extract_documents(TEST_BLZ, &[acct], None, &zip, "application/zip", &refs).unwrap();
    assert_eq!(docs.len(), 4);
    assert_eq!(covered.len(), 4);
    // Steuerbescheinigung -> steuer, Zinsabrechnung -> abrechnung, Auszug 105 -> kontoauszug
    assert_eq!(docs[0].doc_type, "steuer");
    assert_eq!(docs[1].doc_type, "kontoauszug");
    assert_eq!(docs[1].account_ref, test_iban());
    assert_eq!(docs[2].doc_type, "abrechnung");
    // Bundle file inherited date from NFD row d and classified as postbox
    assert_eq!(docs[3].date, "2025-12-01");
    assert_eq!(docs[3].doc_type, "postbox");
    assert_eq!(docs[3].account_ref, "");

    // Option B: when `default_account` is Some (sole Girokonto), general mailbox
    // documents without "zu Konto ..." are assigned to it, and DD_MM_YYYY in
    // filenames still produces an ISO date. Non-PDF entries in the ZIP are skipped.
    let notice_zip = build_zip(&[
        (b"README.txt", b"not a pdf", false, true),
        (
            b"Ihre_Online-Banking-Unterlagen_vom_01_12_2025_09_58_Hinweise.pdf",
            b"%PDF-1.4 notice",
            false,
            true,
        ),
    ]);
    let sole_iban = test_iban();
    let (notice_docs, _) = extract_documents(
        TEST_BLZ,
        &[LoginAccount::new(sole_iban.clone(), &sole_iban, TEST_ACCT)],
        Some(sole_iban.as_str()),
        &notice_zip,
        "application/zip",
        &[],
    )
    .unwrap();
    assert_eq!(notice_docs.len(), 1);
    assert_eq!(notice_docs[0].account_ref, sole_iban);
    assert_eq!(notice_docs[0].date, "2025-12-01");

    // Multi-byte UTF-8 file name without ".pdf" must never panic in strip_pdf_ext.
    assert_eq!(strip_pdf_ext("Beleg_ä€"), "Beleg_ä€");
    assert_eq!(strip_pdf_ext("ä"), "ä");
    assert_eq!(strip_pdf_ext("Beleg_ä.PDF"), "Beleg_ä");

    // Uncovered rows: a 2-file bundle for row A must NOT mark an absent row B as covered.
    let bundle_row = InboxRow {
        id: "bundle".into(),
        title: "Ihre Unterlagen zur Kontoeröffnung vom 01.12.2025".into(),
        date: "2025-12-01".into(),
        account_number: None,
        checkbox_name: "cb".into(),
        checkbox_value: "tb".into(),
    };
    let missing_row = InboxRow {
        id: "missing".into(),
        title: format!("Kontoauszug 12/2026 vom 31.12.2026 zu Konto {TEST_ACCT}"),
        date: "2026-12-31".into(),
        account_number: Some(TEST_ACCT.into()),
        checkbox_name: "cb".into(),
        checkbox_value: "tm".into(),
    };
    let partial_zip = build_zip(&[
        (
            b"Ihre_Unterlagen_zur_Kontoeroeffnung_vom_01_12_2025_Teil1.pdf",
            b"%PDF-1.4 t1",
            false,
            true,
        ),
        (
            b"Ihre_Unterlagen_zur_Kontoeroeffnung_vom_01_12_2025_Teil2.pdf",
            b"%PDF-1.4 t2",
            false,
            true,
        ),
    ]);
    let (partial_docs, partial_covered) = extract_documents(
        TEST_BLZ,
        &[LoginAccount::new(sole_iban.clone(), &sole_iban, TEST_ACCT)],
        None,
        &partial_zip,
        "application/zip",
        &[&bundle_row, &missing_row],
    )
    .unwrap();
    assert_eq!(partial_docs.len(), 2);
    assert!(partial_covered.contains("bundle"));
    assert!(!partial_covered.contains("missing"));

    // Weekly statement #15 must NOT produce fake month 15.
    assert_eq!(file_month_year("konto0012345678auszug20260015"), None);
    assert_eq!(
        file_month_year("konto0012345678auszug20260011"),
        Some((2026, 11))
    );

    // Single PDF with "/" in row title must sanitize file_name and pair directly.
    let (single, single_covered) = extract_documents(
        TEST_BLZ,
        &[LoginAccount::new(test_iban(), &test_iban(), TEST_ACCT)],
        None,
        b"%PDF-1.4 single",
        "application/pdf",
        &[&rows[0]],
    )
    .unwrap();
    assert_eq!(single.len(), 1);
    assert!(!single[0].file_name.contains('/'));
    assert!(single_covered.contains("a"));
}

#[test]
fn clean_title_strips_soft_hyphens_and_control_characters() {
    assert_eq!(
        clean_title("Ihre Online-Banking-&shy; Unterlagen vom 01.12.2025 09:58"),
        "Ihre Online-Banking-Unterlagen vom 01.12.2025 09:58"
    );
    assert_eq!(
        clean_title("Ihre Informationen für Verbraucher \x1a Multibanking \x1a vom 24.04.2026"),
        "Ihre Informationen für Verbraucher Multibanking vom 24.04.2026"
    );
    assert_eq!(
        clean_title("Steuerbescheinig\u{00AD} ung für 2025"),
        "Steuerbescheinigung für 2025"
    );
}

#[test]
fn german_iban_validates_digits_and_length_without_panicking() {
    assert_eq!(german_iban("non-digit", TEST_ACCT), None);
    assert_eq!(german_iban(TEST_BLZ, "12345678901"), None); // >10 digits
    assert_eq!(german_iban(TEST_BLZ, ""), None);
    let iban = german_iban(TEST_BLZ, TEST_ACCT).unwrap();
    assert_eq!(iban.len(), 22);
    assert!(crate::iban::validate_iban(&iban));
}

// ------------------------------------------------------------------ end-to-end mock portal flows

#[tokio::test]
async fn multi_page_trusted_fetch_posts_each_pages_checkboxes_to_its_own_form_and_dedups() {
    let iban = test_iban();
    let other = other_iban();
    let accounts = vec![
        LoginAccount::new(iban.clone(), &iban, TEST_ACCT),
        LoginAccount::new(other.clone(), &other, OTHER_ACCT),
    ];

    let page1 = inbox_page(
        "p1",
        &format!(
            r##"<tr class="postbox-message-row"><td>
                <input type="checkbox" name="cb" value="tok_p1">
                <a class="postbox-message" href="/doc1">Kontoauszug 11/2026 vom 01.12.2026 zu Konto {TEST_ACCT}</a>
            </td></tr>
            <tr class="postbox-message-row"><td>
                <input type="checkbox" name="cb" value="tok_other">
                <a class="postbox-message" href="/doc2">Kontoauszug 11/2026 vom 01.12.2026 zu Konto {OTHER_ACCT}</a>
            </td></tr>"##
        ),
        r#"<div class="pagerbuttons">
            <div class="active"><input type="submit" name="pg" disabled value="1"></div>
            <div><input type="submit" name="pg" value="2"></div>
        </div>"#,
    );
    let page2 = inbox_page(
        "p2",
        &format!(
            r##"<tr class="postbox-message-row"><td>
                <input type="checkbox" name="cb" value="tok_p2">
                <a class="postbox-message" href="/doc3">Kontoauszug 10/2026 vom 01.11.2026 zu Konto {TEST_ACCT}</a>
            </td></tr>"##
        ),
        r#"<div class="pagerbuttons">
            <div><input type="submit" name="pg" value="1"></div>
            <div class="active"><input type="submit" name="pg" disabled value="2"></div>
        </div>"#,
    );

    let zip1 = build_zip(&[(
        format!("Konto_00{TEST_ACCT}-Auszug_2026_0011.pdf").as_bytes(),
        b"%PDF-1.4 p1",
        false,
        true,
    )]);
    let zip2 = build_zip(&[(
        format!("Konto_00{TEST_ACCT}-Auszug_2026_0010.pdf").as_bytes(),
        b"%PDF-1.4 p2",
        false,
        true,
    )]);

    let portal = MockPortal::default();
    portal.cookies.lock().unwrap().extend([
        ("DeviceID".into(), "dev1".into()),
        ("JSESSIONID".into(), "sess_must_not_persist".into()),
    ]);
    portal.gets.lock().unwrap().extend([
        Ok(Page {
            body: NAME_STEP.into(),
            location: None,
        }),
        // Reopen inbox after page 1 download
        Ok(Page {
            body: page1.clone(),
            location: None,
        }),
    ]);
    portal.posts.lock().unwrap().extend([
        Ok(Page {
            body: PIN_STEP.into(),
            location: None,
        }),
        Ok(Page {
            body: page1.clone(),
            location: None,
        }),
        // Page 1 Herunterladen -> Sammeldownload
        Ok(Page {
            body: SAMMEL_SEND.into(),
            location: None,
        }),
        // Step from reopened page 1 -> page 2
        Ok(Page {
            body: page2.clone(),
            location: None,
        }),
        // Page 2 Herunterladen -> Sammeldownload
        Ok(Page {
            body: SAMMEL_SEND.into(),
            location: None,
        }),
    ]);
    portal.post_bins.lock().unwrap().extend([
        Ok(Binary {
            bytes: SAMMEL_SAVE.as_bytes().to_vec(),
            content_type: "text/html".into(),
            location: None,
        }),
        Ok(Binary {
            bytes: SAMMEL_SAVE.as_bytes().to_vec(),
            content_type: "text/html".into(),
            location: None,
        }),
    ]);
    portal.multiparts.lock().unwrap().extend([
        Ok(Binary {
            bytes: Vec::new(),
            content_type: String::new(),
            location: Some("/services/download.service/a.ZIP".into()),
        }),
        Ok(Binary {
            bytes: Vec::new(),
            content_type: String::new(),
            location: Some("/services/download.service/b.ZIP".into()),
        }),
    ]);
    portal.get_bins.lock().unwrap().extend([
        Ok(Binary {
            bytes: zip1,
            content_type: "application/zip".into(),
            location: None,
        }),
        Ok(Binary {
            bytes: zip2,
            content_type: "application/zip".into(),
            location: None,
        }),
    ]);

    let mut state = Some(PostfachState {
        cookies: vec![("DeviceID".into(), "dev1".into())],
        documents: Vec::new(),
    });
    let res = fetch_with_portal(
        &test_ctx(None),
        TEST_BLZ,
        &portal,
        &accounts,
        &[iban.as_str()],
        None,
        &mut state,
    )
    .await
    .unwrap();

    assert_eq!(res.documents.len(), 2);
    assert_eq!(res.documents[0].account_ref, iban);
    assert_eq!(res.documents[1].account_ref, iban);
    assert_eq!(res.documents[0].doc_type, "kontoauszug");

    // Verify safety invariants on every POST:
    // - Never posted "Löschen" or "Abbrechen"
    // - Page 1's checkbox ("tok_p1") was posted ONLY to sp:ac=p1 (never to sp:ac=p2)
    // - Page 2's checkbox ("tok_p2") was posted ONLY to sp:ac=p2
    // - Other account's checkbox ("tok_other") was never downloaded or marked known
    let posted = portal.posted.lock().unwrap();
    for (url, fields) in posted.iter() {
        assert!(
            !fields
                .iter()
                .any(|(_, v)| v.contains("Löschen") || v == "Abbrechen"),
            "destructive/cancel button posted to {url}: {fields:?}"
        );
    }
    let dl_posts: Vec<(&str, Vec<&str>)> = posted
        .iter()
        .filter(|(_, fields)| fields.iter().any(|(_, v)| v == "Herunterladen"))
        .map(|(url, fields)| {
            let cbs = fields
                .iter()
                .filter(|(k, _)| k == "cb")
                .map(|(_, v)| v.as_str())
                .collect();
            (url.as_str(), cbs)
        })
        .collect();
    assert_eq!(dl_posts.len(), 2, "expected exactly 2 download POSTs");
    assert!(dl_posts[0].0.contains("sp:ac=p1"));
    assert_eq!(dl_posts[0].1, vec!["tok_p1"]);
    assert!(dl_posts[1].0.contains("sp:ac=p2"));
    assert_eq!(dl_posts[1].1, vec!["tok_p2"]);

    // Session cookie must not be persisted; only trust cookies + the 2 downloaded docs.
    let st = state.as_ref().unwrap();
    assert!(st.cookies.iter().all(|(n, _)| n != "JSESSIONID"));
    assert_eq!(st.documents.len(), 2);
    assert!(!st.documents.iter().any(|d| d.contains(OTHER_ACCT)));
}

#[tokio::test]
async fn quiet_sync_without_trust_cookie_skips_without_sending_requests() {
    let portal = MockPortal::default();
    let mut state = None;
    let res = fetch_with_portal(
        &test_ctx(None),
        TEST_BLZ,
        &portal,
        &[],
        &[test_iban().as_str()],
        None,
        &mut state,
    )
    .await
    .unwrap();
    assert!(!res.fetched);
    assert!(res.documents.is_empty());
    assert!(portal.posted.lock().unwrap().is_empty());
}

#[tokio::test]
async fn push_tan_device_registration_preserves_trust_cookie_even_if_inbox_fails() {
    let dev_reg = r#"<html><body data-wfid="DEVICE_REGISTRATION">
        <form action="/de/home/login-online-banking/geraet-speichern.html?sp:ac=dr1" method="post">
            <input type="submit" name="d" value="Submit">
            <input type="submit" name="s" value="Senden">
        </form></body></html>"#;
    let sca = r#"<html><body data-wfid="SCA_LEGITIMATION">
        <form action="/de/home/login-online-banking/sca-legitimation.html?sp:ac=sca1" method="post">
            <input type="submit" name="s" value="Senden">
        </form></body></html>"#;

    let portal = MockPortal::default();
    portal
        .cookies
        .lock()
        .unwrap()
        .push(("DeviceID".into(), "fresh_dev_id".into()));
    portal.gets.lock().unwrap().extend([
        Ok(Page {
            body: NAME_STEP.into(),
            location: None,
        }),
        // Inbox fetch fails after SCA succeeded
        Err(CoreError::Network {
            message: "transient".into(),
        }),
    ]);
    portal.posts.lock().unwrap().extend([
        Ok(Page {
            body: PIN_STEP.into(),
            location: None,
        }),
        Ok(Page {
            body: dev_reg.into(),
            location: None,
        }),
        Ok(Page {
            body: sca.into(),
            location: None,
        }),
        Ok(Page {
            body: r#"<body data-wfid="OTHER"></body>"#.into(),
            location: None,
        }),
    ]);
    portal
        .sca
        .lock()
        .unwrap()
        .extend([Ok(ScaStatus::Pending), Ok(ScaStatus::Approved)]);

    let (prompt, mut rx) = FetchPrompt::channel();
    let responder = tokio::spawn(async move {
        let mut polls = 0;
        while let Some((phase, reply)) = rx.recv().await {
            assert!(matches!(phase, Phase::Pending(_)));
            polls += 1;
            let _ = reply.send(PromptAnswer::Poll);
        }
        polls
    });

    let mut state = None;
    let err = fetch_with_portal(
        &test_ctx(Some(prompt)),
        TEST_BLZ,
        &portal,
        &[],
        &[test_iban().as_str()],
        None,
        &mut state,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CoreError::Network { .. }));
    assert_eq!(responder.await.unwrap(), 2);

    // Trust cookie MUST already be stored in `state` so the failed fetch keeps it!
    let st = state.expect("state populated");
    assert!(st.has_trust_cookie());
    assert_eq!(st.cookies, vec![("DeviceID".into(), "fresh_dev_id".into())]);
}

#[tokio::test]
async fn device_registration_with_active_pushtan_polls_before_posting_senden() {
    // Real Sparkasse DEVICE_REGISTRATION already triggers pushTAN when the page
    // carries `pushTanDecoupledStatus`: poll first, then submit "Senden" ONCE
    // (submitting "Senden" beforehand would spam a second pushTAN).
    let dev_reg_active = r#"<html><body data-wfid="DEVICE_REGISTRATION">
        <script>/* pushTanDecoupledStatus */</script>
        <form action="/de/home/login-online-banking/geraet-speichern.html?sp:ac=dr_act" method="post">
            <input type="submit" name="d" value="Submit">
            <input type="submit" name="s" value="Senden">
        </form></body></html>"#;

    let portal = MockPortal::default();
    portal
        .cookies
        .lock()
        .unwrap()
        .push(("DeviceID".into(), "dev_once".into()));
    portal.gets.lock().unwrap().extend([
        Ok(Page {
            body: NAME_STEP.into(),
            location: None,
        }),
        Ok(Page {
            body: inbox_page("p1", "", ""),
            location: None,
        }),
    ]);
    portal.posts.lock().unwrap().extend([
        Ok(Page {
            body: PIN_STEP.into(),
            location: None,
        }),
        Ok(Page {
            body: dev_reg_active.into(),
            location: None,
        }),
        // Real Sparkasse confirmation page after approval still carries
        // wfid="DEVICE_REGISTRATION" (without pushTanDecoupledStatus and without "Senden").
        Ok(Page {
            body: r#"<body data-wfid="DEVICE_REGISTRATION"><form action="/geraet-speichern.html?sp:ac=done"><input type="submit" name="ok" value="Weiter"></form></body>"#.into(),
            location: None,
        }),
    ]);
    portal
        .sca
        .lock()
        .unwrap()
        .extend([Ok(ScaStatus::Pending), Ok(ScaStatus::Approved)]);

    let (prompt, mut rx) = FetchPrompt::channel();
    let responder = tokio::spawn(async move {
        let mut polls = 0;
        while let Some((_, reply)) = rx.recv().await {
            polls += 1;
            let _ = reply.send(PromptAnswer::Poll);
        }
        polls
    });

    let mut state = None;
    let res = fetch_with_portal(
        &test_ctx(Some(prompt)),
        TEST_BLZ,
        &portal,
        &[],
        &[test_iban().as_str()],
        None,
        &mut state,
    )
    .await
    .unwrap();
    assert!(res.fetched);
    assert_eq!(responder.await.unwrap(), 2);
    // Ordered trace must prove SCA polls (Pending -> Approved) strictly precede
    // the single "Senden" POST to geraet-speichern.html.
    let events = portal.events.lock().unwrap();
    let reg_indices: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.starts_with("post:") && e.contains("geraet-speichern"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(reg_indices.len(), 1);
    let pending_idx = events.iter().position(|e| e == "sca:Pending").unwrap();
    let approved_idx = events.iter().position(|e| e == "sca:Approved").unwrap();
    assert!(pending_idx < approved_idx && approved_idx < reg_indices[0]);
    assert!(state.unwrap().has_trust_cookie());
}

#[tokio::test]
async fn cancelled_context_stops_before_any_request() {
    let portal = MockPortal::default();
    let cancelled = CancelFlag::default();
    cancelled.set();
    let mut ctx = test_ctx(None);
    ctx.cancelled = cancelled;
    let mut state = Some(PostfachState {
        cookies: vec![("DeviceID".into(), "dev".into())],
        documents: Vec::new(),
    });
    let err = fetch_with_portal(
        &ctx,
        TEST_BLZ,
        &portal,
        &[],
        &[test_iban().as_str()],
        None,
        &mut state,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CoreError::SessionClosed));
}

#[test]
fn logout_form_fields_fails_closed_without_abmelden_or_on_inbox_form() {
    let no_btn =
        r#"<form action="/logout.html"><input type="hidden" name="logout" value="1"></form>"#;
    assert!(logout_form_fields(no_btn).is_none());

    let combined_with_delete = r#"<form action="/logout.html">
        <input type="hidden" name="logout" value="1">
        <input type="checkbox" name="cb" value="t1">
        <button type="submit" name="lo">Abmelden</button>
        <button type="submit" name="del">Löschen</button>
    </form>"#;
    assert!(logout_form_fields(combined_with_delete).is_none());

    let clean_logout = r#"<form action="/logout.html">
        <input type="hidden" name="logout" value="1">
        <button type="submit" name="lo">Abmelden</button>
    </form>"#;
    let (act, fields) = logout_form_fields(clean_logout).unwrap();
    assert_eq!(act, "/logout.html");
    assert!(fields.iter().any(|(k, v)| k == "lo" && v == "Abmelden"));
}

#[test]
fn duplicate_same_day_rows_get_distinct_ids() {
    let html = inbox_page(
        "p1",
        r##"<tr class="postbox-message-row"><td>
            <input type="checkbox" name="cb" value="tok1">
            <a class="postbox-message" href="/a">Kundeninformation vom 01.12.2026</a>
        </td></tr>
        <tr class="postbox-message-row"><td>
            <input type="checkbox" name="cb" value="tok2">
            <a class="postbox-message" href="/b">Kundeninformation vom 01.12.2026</a>
        </td></tr>"##,
        "",
    );
    let (rows, _) = inbox_rows(&html);
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].id, rows[1].id);
    assert_eq!(rows[0].id, "Kundeninformation vom 01.12.2026|2026-12-01");
    assert_eq!(rows[1].id, "Kundeninformation vom 01.12.2026|2026-12-01#2");
}

#[tokio::test]
async fn quiet_sync_clears_expired_trust_cookie_and_does_not_create_empty_state() {
    // 1) Quiet sync with no state must leave state == None.
    let portal = MockPortal::default();
    let mut empty = None;
    let r = fetch_with_portal(
        &test_ctx(None),
        TEST_BLZ,
        &portal,
        &[],
        &[test_iban().as_str()],
        None,
        &mut empty,
    )
    .await
    .unwrap();
    assert!(!r.fetched);
    assert!(r.approval_skipped);
    assert!(!r.hints.is_empty());
    assert!(empty.is_none());

    // 2) Quiet sync with an expired trust cookie that hits SCA_LEGITIMATION must clear
    //    the stale cookie and mark `approval_skipped = true`.
    let sca = r#"<html><body data-wfid="SCA_LEGITIMATION">
        <form action="/sca.html?sp:ac=s1"><input type="submit" name="s" value="Senden"></form>
    </body></html>"#;
    let portal2 = MockPortal::default();
    portal2.gets.lock().unwrap().push_back(Ok(Page {
        body: NAME_STEP.into(),
        location: None,
    }));
    portal2.posts.lock().unwrap().extend([
        Ok(Page {
            body: PIN_STEP.into(),
            location: None,
        }),
        Ok(Page {
            body: sca.into(),
            location: None,
        }),
    ]);
    let mut expired = Some(PostfachState {
        cookies: vec![("DeviceID".into(), "expired_id".into())],
        documents: vec!["existing|2026-01-01".into()],
    });
    let r2 = fetch_with_portal(
        &test_ctx(None),
        TEST_BLZ,
        &portal2,
        &[],
        &[test_iban().as_str()],
        None,
        &mut expired,
    )
    .await
    .unwrap();
    assert!(r2.approval_skipped);
    assert!(!r2.hints.is_empty());
    let st = expired.unwrap();
    assert!(!st.has_trust_cookie(), "stale trust cookie must be cleared");
    assert_eq!(st.documents, vec!["existing|2026-01-01"]);
}

#[test]
fn unresolved_named_account_never_falls_back_to_default_and_conflicts_score_zero() {
    let sole_iban = test_iban();
    let accounts = [LoginAccount::new(sole_iban.clone(), &sole_iban, TEST_ACCT)];

    // Named account NOT in login -> must stay unassigned, NEVER fall back to default_account.
    assert_eq!(
        resolve_doc_account(&accounts, TEST_BLZ, Some(OTHER_ACCT), Some(&sole_iban)),
        ""
    );
    // General document without account number -> uses default_account.
    assert_eq!(
        resolve_doc_account(&accounts, TEST_BLZ, None, Some(&sole_iban)),
        sole_iban
    );

    // Conflicting file_account vs row.account_number must score 0.
    let row_other = InboxRow {
        id: "r1".into(),
        title: format!("Kontoauszug 11/2026 vom 01.12.2026 zu Konto {OTHER_ACCT}"),
        date: "2026-12-01".into(),
        account_number: Some(OTHER_ACCT.into()),
        checkbox_name: "cb".into(),
        checkbox_value: "t1".into(),
    };
    let stem_test = format!("Konto_00{TEST_ACCT}-Auszug_2026_0011");
    assert_eq!(match_score(&stem_test, &row_other), 0);

    // Bare PDF response for multiple requested rows must error instead of misassigning rows[0].
    let row_test = InboxRow {
        id: "r0".into(),
        title: format!("Kontoauszug 11/2026 vom 01.12.2026 zu Konto {TEST_ACCT}"),
        date: "2026-12-01".into(),
        account_number: Some(TEST_ACCT.into()),
        checkbox_name: "cb".into(),
        checkbox_value: "t0".into(),
    };
    assert!(
        extract_documents(
            TEST_BLZ,
            &accounts,
            Some(&sole_iban),
            b"%PDF-1.4 ambiguous",
            "application/pdf",
            &[&row_test, &row_other],
        )
        .is_err()
    );
}

#[test]
fn quiet_mode_unchecks_prechecked_save_device_checkbox() {
    let html = r#"<form action="/login.html?sp:ac=x">
        <input type="password" name="pin_f" value="">
        <input type="checkbox" id="sv" name="trust_cb" value="yes" checked="checked">
        <label for="sv">Dieses Gerät speichern</label>
        <input type="submit" name="go" value="Anmelden">
    </form>"#;
    let mut f = login_form(html).unwrap();
    assert!(f.fields.iter().any(|(k, _)| k == "trust_cb"));
    f.uncheck_save_device();
    assert!(!f.fields.iter().any(|(k, _)| k == "trust_cb"));
}

#[test]
fn oversized_zip_entry_is_skipped_without_discarding_valid_entries() {
    let mut zip = build_zip(&[
        (b"small.pdf", b"%PDF-1.4 ok", false, true),
        (b"huge.pdf", b"%PDF-1.4 placeholder", false, true),
    ]);
    // Patch the central-directory uncompressed size of `huge.pdf` above MAX_DOC_BYTES.
    let huge_cd = zip
        .windows(4)
        .enumerate()
        .filter(|(_, w)| *w == b"PK\x01\x02")
        .nth(1)
        .map(|(i, _)| i)
        .unwrap();
    let over = (MAX_DOC_BYTES as u32) + 1;
    zip[huge_cd + 24..huge_cd + 28].copy_from_slice(&over.to_le_bytes());

    let files = unzip(&zip).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0, "small.pdf");
}

#[tokio::test]
async fn interrupted_reopen_preserves_downloaded_docs_and_marks_incomplete() {
    let iban = test_iban();
    let accounts = vec![LoginAccount::new(iban.clone(), &iban, TEST_ACCT)];
    let page1 = inbox_page(
        "p1",
        &format!(
            r##"<tr class="postbox-message-row"><td>
                <input type="checkbox" name="cb" value="tok_p1">
                <a class="postbox-message" href="/doc1">Kontoauszug 11/2026 vom 01.12.2026 zu Konto {TEST_ACCT}</a>
            </td></tr>"##
        ),
        r#"<div class="pagerbuttons">
            <div class="active"><input type="submit" name="pg" disabled value="1"></div>
            <div><input type="submit" name="pg" value="2"></div>
        </div>"#,
    );
    let zip1 = build_zip(&[(
        format!("Konto_00{TEST_ACCT}-Auszug_2026_0011.pdf").as_bytes(),
        b"%PDF-1.4 p1",
        false,
        true,
    )]);

    let portal = MockPortal::default();
    portal
        .cookies
        .lock()
        .unwrap()
        .push(("DeviceID".into(), "dev1".into()));
    portal.gets.lock().unwrap().extend([
        Ok(Page {
            body: NAME_STEP.into(),
            location: None,
        }),
        // Session expired when reopening inbox for page 2 -> returns login screen!
        Ok(Page {
            body: NAME_STEP.into(),
            location: None,
        }),
    ]);
    portal.posts.lock().unwrap().extend([
        Ok(Page {
            body: PIN_STEP.into(),
            location: None,
        }),
        Ok(Page {
            body: page1,
            location: None,
        }),
        Ok(Page {
            body: SAMMEL_SEND.into(),
            location: None,
        }),
    ]);
    portal.post_bins.lock().unwrap().push_back(Ok(Binary {
        bytes: SAMMEL_SAVE.as_bytes().to_vec(),
        content_type: "text/html".into(),
        location: None,
    }));
    portal.multiparts.lock().unwrap().push_back(Ok(Binary {
        bytes: zip1,
        content_type: "application/zip".into(),
        location: None,
    }));

    let mut state = Some(PostfachState {
        cookies: vec![("DeviceID".into(), "dev1".into())],
        documents: Vec::new(),
    });
    let res = fetch_with_portal(
        &test_ctx(None),
        TEST_BLZ,
        &portal,
        &accounts,
        &[iban.as_str()],
        Some(iban.as_str()),
        &mut state,
    )
    .await
    .unwrap();
    assert_eq!(res.documents.len(), 1);
    assert!(
        res.incomplete,
        "login screen during reopen must mark scan incomplete"
    );
    assert!(!res.warnings.is_empty());
}

#[tokio::test]
async fn cross_page_duplicate_same_day_rows_get_distinct_scan_wide_ids() {
    let iban = test_iban();
    let accounts = vec![LoginAccount::new(iban.clone(), &iban, TEST_ACCT)];
    let notice = "Kundeninformation vom 01.12.2026";
    // Page 1 has [Auszug, Notice]; Page 2 has [Notice, Auszug 2] -> different page
    // signatures, and the second Notice on Page 2 must get `#2` instead of being skipped.
    let page1 = inbox_page(
        "p1",
        &format!(
            r##"<tr class="postbox-message-row"><td>
                <input type="checkbox" name="cb" value="tok_a1">
                <a class="postbox-message" href="/a1">Kontoauszug 11/2026 vom 01.12.2026 zu Konto {TEST_ACCT}</a>
            </td></tr>
            <tr class="postbox-message-row"><td>
                <input type="checkbox" name="cb" value="tok_n1">
                <a class="postbox-message" href="/n1">{notice}</a>
            </td></tr>"##
        ),
        r#"<div class="pagerbuttons">
            <div class="active"><input type="submit" name="pg" disabled value="1"></div>
            <div><input type="submit" name="pg" value="2"></div>
        </div>"#,
    );
    let page2 = inbox_page(
        "p2",
        &format!(
            r##"<tr class="postbox-message-row"><td>
                <input type="checkbox" name="cb" value="tok_n2">
                <a class="postbox-message" href="/n2">{notice}</a>
            </td></tr>
            <tr class="postbox-message-row"><td>
                <input type="checkbox" name="cb" value="tok_a2">
                <a class="postbox-message" href="/a2">Kontoauszug 10/2026 vom 01.11.2026 zu Konto {TEST_ACCT}</a>
            </td></tr>"##
        ),
        r#"<div class="pagerbuttons">
            <div><input type="submit" name="pg" value="1"></div>
            <div class="active"><input type="submit" name="pg" disabled value="2"></div>
        </div>"#,
    );
    let zip1 = build_zip(&[
        (
            format!("Konto_00{TEST_ACCT}-Auszug_2026_0011.pdf").as_bytes(),
            b"%PDF-1.4 a1",
            false,
            true,
        ),
        (
            b"Kundeninformation_vom_01_12_2026_A.pdf",
            b"%PDF-1.4 n1",
            false,
            true,
        ),
    ]);
    let zip2 = build_zip(&[
        (
            b"Kundeninformation_vom_01_12_2026_B.pdf",
            b"%PDF-1.4 n2",
            false,
            true,
        ),
        (
            format!("Konto_00{TEST_ACCT}-Auszug_2026_0010.pdf").as_bytes(),
            b"%PDF-1.4 a2",
            false,
            true,
        ),
    ]);

    let portal = MockPortal::default();
    portal
        .cookies
        .lock()
        .unwrap()
        .push(("DeviceID".into(), "dev1".into()));
    portal.gets.lock().unwrap().extend([
        Ok(Page {
            body: NAME_STEP.into(),
            location: None,
        }),
        Ok(Page {
            body: page1.clone(),
            location: None,
        }),
    ]);
    portal.posts.lock().unwrap().extend([
        Ok(Page {
            body: PIN_STEP.into(),
            location: None,
        }),
        Ok(Page {
            body: page1,
            location: None,
        }),
        Ok(Page {
            body: SAMMEL_SEND.into(),
            location: None,
        }),
        Ok(Page {
            body: page2,
            location: None,
        }),
        Ok(Page {
            body: SAMMEL_SEND.into(),
            location: None,
        }),
    ]);
    portal.post_bins.lock().unwrap().extend([
        Ok(Binary {
            bytes: SAMMEL_SAVE.as_bytes().to_vec(),
            content_type: "text/html".into(),
            location: None,
        }),
        Ok(Binary {
            bytes: SAMMEL_SAVE.as_bytes().to_vec(),
            content_type: "text/html".into(),
            location: None,
        }),
    ]);
    portal.multiparts.lock().unwrap().extend([
        Ok(Binary {
            bytes: zip1,
            content_type: "application/zip".into(),
            location: None,
        }),
        Ok(Binary {
            bytes: zip2,
            content_type: "application/zip".into(),
            location: None,
        }),
    ]);

    let mut state = Some(PostfachState {
        cookies: vec![("DeviceID".into(), "dev1".into())],
        documents: Vec::new(),
    });
    let res = fetch_with_portal(
        &test_ctx(None),
        TEST_BLZ,
        &portal,
        &accounts,
        &[iban.as_str()],
        Some(iban.as_str()),
        &mut state,
    )
    .await
    .unwrap();
    assert_eq!(res.documents.len(), 4);
    let st = state.unwrap();
    assert!(st.contains_doc(&format!("{notice}|2026-12-01")));
    assert!(st.contains_doc(&format!("{notice}|2026-12-01#2")));
}

#[test]
fn masked_card_number_resolves_to_matching_fints_card_account() {
    let giro_iban = german_iban(TEST_BLZ, "12345678").unwrap();
    let card_pan = "1234567890125678";
    let accounts = vec![
        LoginAccount::new(giro_iban.clone(), &giro_iban, "12345678"),
        LoginAccount::new(card_pan.into(), "", card_pan),
    ];

    assert_eq!(
        masked_card_number("1234********5678 ABRECHNUNG 2026-12-04").as_deref(),
        Some("1234********5678")
    );
    assert_eq!(
        masked_card_number("1234 **** **** 5678 Abrechnung").as_deref(),
        Some("1234********5678")
    );
    assert_eq!(
        file_account("1234________5678_ABRECHNUNG_2026-12-04").as_deref(),
        Some("1234********5678")
    );
    assert_eq!(
        masked_card_number("Kontoauszug 11/2026 zu Konto 12345678"),
        None
    );

    assert_eq!(
        LoginAccount::resolve(&accounts, TEST_BLZ, "1234********5678").as_deref(),
        Some(card_pan)
    );
    // Non-matching card stays unassigned (never falls back to Girokonto).
    assert_eq!(
        resolve_doc_account(
            &accounts,
            TEST_BLZ,
            Some("1234********9999"),
            Some(&giro_iban)
        ),
        ""
    );
    // Ambiguous two cards with identical prefix/suffix stay unassigned.
    let dup_cards = vec![
        LoginAccount::new("card-a".into(), "", "1234000011115678"),
        LoginAccount::new("card-b".into(), "", "1234999922225678"),
    ];
    assert_eq!(
        LoginAccount::resolve(&dup_cards, TEST_BLZ, "1234********5678"),
        None
    );

    // End-to-end inbox row + extraction maps the Visa statement directly to the card account.
    let html = inbox_page(
        "p1",
        r##"<tr class="postbox-message-row"><td>
            <input type="checkbox" name="cb" value="v1">
            <a class="postbox-message" href="/doc">1234********5678 ABRECHNUNG 2026-12-04</a>
            <span>04.12.2026</span>
        </td></tr>"##,
        "",
    );
    let (rows, _) = inbox_rows(&html);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].account_number.as_deref(), Some("1234********5678"));
    let row_refs: Vec<&InboxRow> = rows.iter().collect();
    let (docs, covered) = extract_documents(
        TEST_BLZ,
        &accounts,
        Some(&giro_iban),
        b"%PDF-1.4 visa",
        "application/pdf",
        &row_refs,
    )
    .unwrap();
    assert_eq!(covered.len(), 1);
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].account_ref, card_pan);
}

#[test]
fn resolve_redirect_url_resolves_relative_location_against_request_url() {
    let host = "www.sparkasse-bremen.de";
    let req = Url::parse(&format!(
        "https://{host}/de/home/onlinebanking/e_postfach/start.html?old=1"
    ))
    .unwrap();

    assert_eq!(
        resolve_redirect_url(
            reqwest::StatusCode::FOUND,
            &req,
            host,
            Some("Posteingang.html?sp:ac=tok1"),
        )
        .unwrap()
        .as_deref(),
        Some(
            "https://www.sparkasse-bremen.de/de/home/onlinebanking/e_postfach/Posteingang.html?sp:ac=tok1"
        )
    );
    assert_eq!(
        resolve_redirect_url(
            reqwest::StatusCode::SEE_OTHER,
            &req,
            host,
            Some("?sp:ac=tok2"),
        )
        .unwrap()
        .as_deref(),
        Some(
            "https://www.sparkasse-bremen.de/de/home/onlinebanking/e_postfach/start.html?sp:ac=tok2"
        )
    );
    assert_eq!(
        resolve_redirect_url(
            reqwest::StatusCode::FOUND,
            &req,
            host,
            Some("../finanzuebersicht.html"),
        )
        .unwrap()
        .as_deref(),
        Some("https://www.sparkasse-bremen.de/de/home/onlinebanking/finanzuebersicht.html")
    );
    assert_eq!(
        resolve_redirect_url(
            reqwest::StatusCode::OK,
            &req,
            host,
            Some("Posteingang.html?sp:ac=ignored"),
        )
        .unwrap(),
        None
    );
    assert!(
        resolve_redirect_url(
            reqwest::StatusCode::FOUND,
            &req,
            host,
            Some("https://evil.example/steal"),
        )
        .is_err()
    );
}

/// A Berliner Sparkasse login (BLZ with an e-Postfach) that remembers three mailbox rows; the
/// documents of the first two are stored. The login's state also holds a trust cookie.
fn vault_with_remembered_rows() -> (
    crate::test_support::TempDir,
    std::sync::Arc<crate::vault::Vault>,
    i64,
    [i64; 2],
) {
    let dir = crate::test_support::TempDir::new("girocrab-spk-merkliste");
    let path = dir.join("v.db");
    let v = crate::vault::Vault::open(path.to_string_lossy().to_string(), vec![6u8; 32]).unwrap();
    let login = v
        .add_fints_connection(
            "10050000".into(),
            "https://banking-be3.s-fints-pt-be.de/fints30".into(),
            "Berliner Sparkasse".into(),
            "login".into(),
            String::new(),
        )
        .unwrap();
    let db = v.db().unwrap();
    crate::vault::connections::store_state(
        &db,
        login,
        &SecretJson::from(serde_json::json!({
            "postfach": {
                "cookies": [["DeviceID", "trusted"]],
                "documents": [
                    "Kontoauszug 12/2026 zu Konto 1234 vom 31.12.2026|2026-12-31",
                    "Kontoeröffnungs-Unterlagen|2026-01-05",
                    "Rechnungsabschluss 12/2026 vom 31.12.2026|2026-12-31"
                ]
            }
        })),
    )
    .unwrap();
    let store = |title: &str, date: &str, bytes: &[u8]| {
        crate::documents::insert_doc(
            &db,
            None,
            None,
            title,
            "kontoauszug",
            "application/pdf",
            "k.pdf",
            bytes,
            &broker_documents::content_source_url("spk-postfach", "", bytes),
            date,
        )
        .unwrap()
        .unwrap()
    };
    let statement = store(
        "Kontoauszug 12/2026 zu Konto 1234 vom 31.12.2026",
        "2026-12-31",
        b"statement",
    );
    // a bundle row's file is titled after the file, which contains the row's title
    let bundle = store("Kontoeröffnungs-Unterlagen Giro", "2026-01-05", b"bundle");
    drop(db);
    (dir, v, login, [statement, bundle])
}

fn remembered_rows(v: &crate::vault::Vault, login: i64) -> Vec<String> {
    let state: SecretJson = v
        .db()
        .unwrap()
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1",
            [login],
            |r| r.get(0),
        )
        .unwrap();
    state.with_value(|s| {
        s["postfach"]["documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d.as_str().unwrap().to_string())
            .collect()
    })
}

#[test]
fn deleting_a_postfach_document_makes_the_login_fetch_it_again() {
    let (_dir, v, login, [statement, _]) = vault_with_remembered_rows();
    v.delete_document(statement).unwrap();
    assert_eq!(
        remembered_rows(&v, login),
        vec!["Kontoeröffnungs-Unterlagen|2026-01-05".to_string()]
    );
}

#[test]
fn deleting_another_document_leaves_the_remembered_rows() {
    let (_dir, v, login, _) = vault_with_remembered_rows();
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
        "2026-12-31",
    )
    .unwrap()
    .unwrap();
    v.delete_document(other).unwrap();
    assert_eq!(remembered_rows(&v, login).len(), 3);
}
