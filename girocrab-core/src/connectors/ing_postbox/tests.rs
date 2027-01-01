//! Pages written for these tests after the shapes of the online banking
//! (no real pages, all names and numbers are made up).

use super::*;

fn account(kind: AccountKind, number: &str, iban: &str) -> RemoteAccount {
    RemoteAccount {
        external_ref: format!("ref-{number}"),
        name: String::new(),
        owner: String::new(),
        iban: iban.into(),
        account_number: number.into(),
        currency: "EUR".into(),
        kind,
        balance_cents: 0,
        balance_date: String::new(),
    }
}

const LOGIN_PAGE: &str = r#"<html><body>
<form id="id1" method="post" action="./login?x=AbC-12&amp;y=1">
  <input type="hidden" name="id1_hf_0" value="">
  <input type="text" name="view:alias:alias" value="" autocomplete="username">
  <input type="password" name="view:secret:secret" value="">
  <button type="submit" name="view:next-inline" value="">Weiter</button>
</form></body></html>"#;

const APPROVAL_PAGE: &str = r#"<html><body><h1>Log-in bestätigen</h1>
<script>Wicket.Event.add(window, "load", function(event) {
Wicket.Timer.set('id5', function(){Wicket.Ajax.ajax({"u":".\/login?x=AbC-12-1.0-auth-userInteraction-status","c":"id5"});}, 1200);
});</script></body></html>"#;

const POSTBOX_PAGE: &str = r##"<html><body>
<div class="chips">
 <a class="ibbr-chip ibbr-chip--selected" href="./postbox?x=box-a">Max Muster</a>
 <a class="ibbr-chip" href="./postbox?x=box-b">Max Muster &amp; Erika Muster</a>
 <a class="ibbr-chip" href="#">Hilfe</a>
</div>
<select id="idf" name="erweiterterFilter:zeitraum:zeitraum">
 <option value="MONATE3" selected="selected">3 Monate</option>
 <option value="MONATE6">6 Monate</option>
 <option value="MONATE12">1 Jahr</option>
 <option value="MONATE120">10 Jahre</option>
 <option value="DATUM">Zeitraum</option>
</select>
<script>Wicket.Ajax.ajax({"u":".\/postbox?x=box-a-1.0-erweiterterFilter-zeitraum-zeitraum","m":"POST","c":"idf","e":"change"});</script>
<table>
 <tr class="ibbr-table-row postbox-unread">
  <td>Kontoauszug</td><td>Girokonto 1234567890 / DE00 5001 0517 1234 5678 90</td><td>02.12.2026</td>
  <td><a href="./postbox?x=dl-1" data-no-busy-indicator="">Download</a></td>
 </tr>
 <tr class="ibbr-table-row postbox-message">
  <td>Ertragsabrechnung</td><td>Depot 9876543210 · Fonds XY</td><td>15.11.2026</td>
  <td><a href="./postbox?x=dl-2" data-no-busy-indicator="">Download</a></td>
 </tr>
 <tr class="ibbr-table-row postbox-message">
  <td>Mitteilung</td><td>Ohne Datei</td><td>01.11.2026</td>
 </tr>
</table></body></html>"##;

fn page(path: &str) -> Url {
    Url::parse(&format!("https://banking.ing.de{path}")).unwrap()
}

#[test]
fn login_form_fills_access_number_pin_and_button() {
    let (action, fields) = login_form(LOGIN_PAGE, "1234567890", "12345").unwrap();
    assert_eq!(action, "./login?x=AbC-12&y=1");
    let get = |n: &str| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
    assert_eq!(get("view:alias:alias"), Some("1234567890"));
    assert_eq!(get("view:secret:secret"), Some("12345"));
    assert_eq!(get("id1_hf_0"), Some(""));
    assert_eq!(get("view:next-inline"), Some(""));
    assert!(login_form("<form action='x'><input name='q'></form>", "a", "b").is_none());
}

#[test]
fn approval_timer_and_redirect_are_found() {
    assert_eq!(
        approval_poll_url(APPROVAL_PAGE).as_deref(),
        Some("./login?x=AbC-12-1.0-auth-userInteraction-status")
    );
    assert_eq!(approval_poll_url(LOGIN_PAGE), None);
    // the bank encrypts its URLs: the timer's call is the one to poll, not the other Ajax calls
    let encrypted = r#"<script>Wicket.Ajax.ajax({"u":".\/login?x=other&t=1","c":"id1b","e":"click"});
Wicket.Timer.set('id9', function(){Wicket.Ajax.ajax({"u":".\/login?x=EnCrYpTeD&t=2","c":"id9"});}, 1200);</script>"#;
    assert_eq!(
        approval_poll_url(encrypted).as_deref(),
        Some("./login?x=EnCrYpTeD&t=2")
    );
    let waiting = r#"<?xml version="1.0" encoding="UTF-8"?><ajax-response></ajax-response>"#;
    assert_eq!(ajax_redirect(waiting), None);
    let done = r#"<ajax-response><redirect><![CDATA[https://access.ing.de/delogin/oauth/authorize?a=1&amp;b=2]]></redirect></ajax-response>"#;
    assert_eq!(
        ajax_redirect(done).as_deref(),
        Some("https://access.ing.de/delogin/oauth/authorize?a=1&b=2")
    );
}

#[test]
fn only_ing_hosts_over_https_are_allowed() {
    assert!(allowed(&page("/app/obligo")));
    assert!(allowed(
        &Url::parse("https://access.ing.de/delogin/w/login").unwrap()
    ));
    assert!(!allowed(&Url::parse("http://banking.ing.de/app").unwrap()));
    assert!(!allowed(
        &Url::parse("https://banking.ing.de.example.com/app").unwrap()
    ));
    assert!(!allowed(&Url::parse("https://example.com/app").unwrap()));
}

#[test]
fn wicket_base_is_the_path_below_the_application() {
    assert_eq!(
        wicket_base(&page("/app/postbox/postbox?irtref=1")),
        "postbox/postbox?irtref=1"
    );
    let login = Url::parse("https://access.ing.de/delogin/w/login?x=1").unwrap();
    assert_eq!(wicket_base(&login), "w/login?x=1");
}

#[test]
fn postbox_chips_range_and_rows_are_read() {
    assert_eq!(
        postbox_chips(POSTBOX_PAGE),
        vec![
            ("./postbox?x=box-a".to_string(), "max muster".to_string()),
            (
                "./postbox?x=box-b".to_string(),
                "max muster erika muster".to_string()
            )
        ]
    );
    let (name, id, options) = range_select(POSTBOX_PAGE).unwrap();
    assert_eq!(name, "erweiterterFilter:zeitraum:zeitraum");
    assert_eq!(id, "idf");
    assert_eq!(options.len(), 5);
    assert_eq!(
        ajax_url_for(POSTBOX_PAGE, "idf").as_deref(),
        Some("./postbox?x=box-a-1.0-erweiterterFilter-zeitraum-zeitraum")
    );
    assert_eq!(ajax_url_for(POSTBOX_PAGE, "other"), None);

    let rows = parse_rows(POSTBOX_PAGE);
    assert_eq!(rows.len(), 2, "the row without a download is skipped");
    assert_eq!(rows[0].href, "./postbox?x=dl-1");
    assert_eq!(rows[0].date, "2026-12-02");
    assert!(rows[0].unread);
    assert!(!rows[1].unread);
    assert!(!rows[0].text.to_lowercase().contains("download"));
    assert_ne!(rows[0].key, rows[1].key);
}

#[test]
fn the_key_does_not_change_when_a_document_is_read() {
    let unread = parse_rows(POSTBOX_PAGE);
    let read_page = POSTBOX_PAGE
        .replace("postbox-unread", "postbox-message")
        .replace("dl-1", "other-session-link");
    let read = parse_rows(&read_page);
    assert_eq!(unread[0].key, read[0].key);
    assert!(!read[0].unread);
}

#[test]
fn ajax_fragments_carry_the_new_rows() {
    let xml = format!(
        "<ajax-response><component id=\"idt\"><![CDATA[{}]]></component></ajax-response>",
        r#"<tr class="ibbr-table-row"><td>Kontoauszug</td><td>05.01.2026</td><td><a href="./postbox?x=dl-9">Download</a></td></tr>"#
    );
    let rows = parse_rows(&ajax_components(&xml));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].date, "2026-01-05");
}

#[test]
fn range_covers_the_window() {
    let today = crate::dates::ymd(2026, 12, 21).unwrap();
    let all: Vec<String> = ["MONATE3", "MONATE6", "MONATE12", "MONATE120"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        range_for("2026-12-14", today, &all).as_deref(),
        Some("MONATE3")
    );
    assert_eq!(
        range_for("2026-08-01", today, &all).as_deref(),
        Some("MONATE6")
    );
    assert_eq!(
        range_for("2026-01-01", today, &all).as_deref(),
        Some("MONATE12")
    );
    assert_eq!(range_for("", today, &all).as_deref(), Some("MONATE120"));
    let short = vec!["MONATE3".to_string(), "MONATE12".to_string()];
    // a first fetch needs everything: a shorter period would be an incomplete listing
    assert_eq!(range_for("", today, &short), None);
    assert_eq!(range_for("2020-01-01", today, &short), None);
}

#[test]
fn kinds_titles_and_file_names() {
    assert_eq!(kind_of("Kontoauszug Girokonto").0, "kontoauszug");
    assert_eq!(kind_of("Ertragsabrechnung Depot").0, "abrechnung");
    assert_eq!(
        kind_of("Kreditkartenabrechnung 11/2026"),
        ("kontoauszug", "Kreditkartenabrechnung".to_string())
    );
    assert_eq!(kind_of("Jahressteuerbescheinigung 2025").0, "steuer");
    assert_eq!(kind_of("Mitteilung").0, "postbox");
    assert_eq!(
        disposition_file_name(r#"attachment; filename="Girokonto_1_Kontoauszug_20261202.pdf""#)
            .as_deref(),
        Some("Girokonto_1_Kontoauszug_20261202.pdf")
    );
    assert_eq!(
        disposition_file_name(r#"attachment; filename="../../x.pdf""#).as_deref(),
        Some("-..-x.pdf")
    );
    assert_eq!(disposition_file_name("attachment"), None);
    let rows = parse_rows(POSTBOX_PAGE);
    let doc = stub(&entry(&rows[0], 0)).unwrap();
    assert_eq!(doc.title, "Kontoauszug");
    assert_eq!(doc.doc_type, "kontoauszug");
    assert_eq!(doc.date, "2026-12-02");
    assert!(doc.source_url.starts_with(SOURCE_PREFIX));
    assert_eq!(doc.file_name, "ING_Kontoauszug_2026-12-02.pdf");
}

#[test]
fn documents_go_to_the_account_in_their_row() {
    let giro = account(
        AccountKind::Checking,
        "1234567890",
        "DE00500105171234567890",
    );
    let extra = account(AccountKind::Savings, "5555555555", "DE00500105175555555555");
    let depot = account(AccountKind::Brokerage, "9876543210", "");
    let accounts = [&giro, &extra, &depot];
    let mut source = IngPostbox::new(HashSet::new());
    let rows = parse_rows(POSTBOX_PAGE);
    let docs: Vec<RemoteDocument> = rows
        .iter()
        .map(|r| {
            let e = entry(r, 0);
            let d = stub(&e).unwrap();
            source.listed.insert(d.source_url.clone(), e);
            d
        })
        .collect();
    assert_eq!(
        source
            .assign(&docs[0], &accounts)
            .map(|a| a.external_ref.as_str()),
        Some("ref-1234567890")
    );
    assert_eq!(
        source
            .assign(&docs[1], &accounts)
            .map(|a| a.external_ref.as_str()),
        Some("ref-9876543210")
    );
}

/// Manual check against the real online banking (#1465), never run in CI.
/// Needs `ING_POSTBOX_USER` (access number) and `ING_POSTBOX_PIN`; the approval
/// is given in the ING app. Without `ING_POSTBOX_OUT` it only lists, so nothing
/// is marked read at the bank; with it, it downloads the documents since
/// `ING_POSTBOX_SINCE` (default: 90 days back) into that folder. Prints dates,
/// document kinds and counts only, no account data.
///
/// ```text
/// read -rs ING_POSTBOX_PIN && export ING_POSTBOX_PIN
/// ING_POSTBOX_USER=… GIROCRAB_DEPOT_DEBUG=1 cargo test -q -p girocrab-core --lib \
///     ing_postbox::tests::live -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "talks to the real bank; run by hand"]
async fn live() {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let (user, pin) = (env("ING_POSTBOX_USER"), env("ING_POSTBOX_PIN"));
    assert!(
        !user.is_empty() && !pin.is_empty(),
        "set ING_POSTBOX_USER and ING_POSTBOX_PIN"
    );
    let out = env("ING_POSTBOX_OUT");
    let since = match env("ING_POSTBOX_SINCE") {
        s if !s.is_empty() => s,
        _ => crate::dates::iso(crate::dates::today() - crate::dates::days(90)),
    };
    let ctx = ConnectContext {
        login_name: user,
        secret: crate::secret::SecretString::new(pin),
        ..Default::default()
    };
    let mut source = IngPostbox::new(HashSet::new());
    let mut phase = source.begin(&ctx).await.expect("login");
    while let Phase::Challenge(c) | Phase::Pending(c) = &phase {
        if matches!(phase, Phase::Challenge(_)) {
            println!("{} – {}", c.title, c.message);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        phase = source
            .respond(&ctx, ChallengeResponse::Poll)
            .await
            .expect("approval");
    }
    assert!(matches!(phase, Phase::Ready), "not signed in");
    println!("signed in");
    let list = source.list(&since).await.expect("listing failed");
    println!(
        "{} post-box(es), {} documents since {since}",
        source.box_count,
        list.len()
    );
    for e in &list {
        println!(
            "  {} {:<26} {}",
            e["date"].as_str().unwrap_or_default(),
            e["title"].as_str().unwrap_or_default(),
            if e["unread"] == json!(true) {
                "ungelesen"
            } else {
                ""
            }
        );
    }
    if !out.is_empty() {
        std::fs::create_dir_all(&out).expect("output folder");
        let mut saved = 0;
        for e in &list {
            match source.download(&ctx, e).await {
                Some(d) => {
                    std::fs::write(std::path::Path::new(&out).join(&d.file_name), &d.bytes)
                        .expect("write");
                    saved += 1;
                }
                None => println!(
                    "  download failed: {}",
                    e["date"].as_str().unwrap_or_default()
                ),
            }
        }
        println!("{saved} of {} saved in {out}", list.len());
    }
    source.finish(&ctx).await;
}

#[test]
fn page_shape_keeps_structure_but_no_values() {
    let shape = page_shape(APPROVAL_PAGE);
    assert!(shape.contains("log-in+bestätigen"), "{shape}");
    assert!(shape.contains("./login?x=…"), "{shape}");
    assert!(
        !shape.contains("userInteraction"),
        "no value material: {shape}"
    );
    let shape = page_shape(
        r#"<form id="f"><input name="view:alias:alias" value="1234567890"></form><script>x("./login?x=SECRETVALUE")</script>"#,
    );
    assert!(shape.contains("view:alias:alias"), "{shape}");
    assert!(!shape.contains("1234567890"), "{shape}");
    assert!(!shape.contains("SECRETVALUE"), "{shape}");
}

#[test]
fn a_settlement_naming_depot_and_clearing_account_goes_to_the_depot() {
    let giro = account(
        AccountKind::Checking,
        "1234567890",
        "DE00500105171234567890",
    );
    let depot = account(AccountKind::Brokerage, "9876543210", "");
    let accounts = [&giro, &depot];
    let html = r#"<tr class="ibbr-table-row"><td>Abrechnung</td><td>Wertpapierabrechnung Depot 9876543210 Verrechnungskonto 1234567890</td><td>03.12.2026</td><td><a href="./postbox?x=dl">Download</a></td></tr>"#;
    let row = &parse_rows(html)[0];
    let mut source = IngPostbox::new(HashSet::new());
    let e = entry(row, 0);
    let d = stub(&e).unwrap();
    source.listed.insert(d.source_url.clone(), e);
    assert_eq!(
        source
            .assign(&d, &accounts)
            .map(|a| a.external_ref.as_str()),
        Some("ref-9876543210")
    );
}

#[test]
fn downloads_stop_once_the_sync_is_cancelled() {
    let mut source = IngPostbox::new(HashSet::new());
    source.cancelled.set();
    let rows = parse_rows(POSTBOX_PAGE);
    let e = entry(&rows[0], 0);
    let ctx = ConnectContext::default();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    assert!(rt.block_on(source.download(&ctx, &e)).is_none());
}

#[test]
fn a_settlement_naming_two_depots_gets_no_account() {
    let giro = account(
        AccountKind::Checking,
        "1234567890",
        "DE00500105171234567890",
    );
    let depot = account(AccountKind::Brokerage, "9876543210", "");
    let depot2 = account(AccountKind::Brokerage, "9876543211", "");
    let accounts = [&giro, &depot, &depot2];
    let html = r#"<tr class="ibbr-table-row"><td>Abrechnung</td><td>Wertpapierabrechnung Depot 9876543210 Depot 9876543211 Verrechnungskonto 1234567890</td><td>03.12.2026</td><td><a href="./postbox?x=dl">Download</a></td></tr>"#;
    let row = &parse_rows(html)[0];
    let mut source = IngPostbox::new(HashSet::new());
    let e = entry(row, 0);
    let mut d = stub(&e).unwrap();
    source.listed.insert(d.source_url.clone(), e);
    assert_eq!(
        source
            .assign(&d, &accounts)
            .map(|a| a.external_ref.as_str()),
        None,
        "not the clearing account"
    );
    // a readable PDF that names only the clearing account changes nothing
    d.bytes = crate::documents::simple_pdf(&["Verrechnungskonto 1234567890".to_string()]);
    assert!(
        crate::documents::extract_pdf_text(&d.bytes).contains("1234567890"),
        "the PDF text is readable"
    );
    assert_eq!(
        source
            .assign(&d, &accounts)
            .map(|a| a.external_ref.as_str()),
        None,
        "the ambiguous row is not overruled by the PDF"
    );
}

fn tr_row(text: &str, date: &str, link: &str) -> String {
    format!(
        r#"<tr class="ibbr-table-row"><td>{text}</td><td>{date}</td><td><a href="./postbox?x={link}">Download</a></td></tr>"#
    )
}

#[test]
fn text_after_the_last_row_is_not_part_of_it() {
    let table = format!(
        "<table>{}</table>",
        tr_row("Kontoauszug", "02.12.2026", "a")
    );
    let key = &parse_rows(&table)[0].key;
    // long text of two-byte characters: no fixed byte offset may be cut there
    for shift in ["", "x"] {
        let page = format!("{table}<p>{shift}{}</p>", "ä".repeat(60_000));
        let rows = parse_rows(&page);
        assert_eq!(&rows[0].key, key, "the footer does not change the key");
        assert_eq!(rows[0].text, "Kontoauszug 02.12.2026");
    }
    // never closed: up to the end, without a panic
    let open = format!(
        r#"<tr class="ibbr-table-row"><td>02.12.2026<a href="./x">Download</a>{}"#,
        "ä".repeat(30_000)
    );
    assert_eq!(parse_rows(&open).len(), 1);
}

#[test]
fn nested_elements_stay_in_their_row() {
    let html = r#"<div class="ibbr-table-row"><div>Kontoauszug</div><div class="x ibbr-table-row">02.12.2026</div>
        <div><a href="./postbox?x=a">Download</a></div></div><div>Impressum</div>"#;
    let rows = parse_rows(html);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].text, "Kontoauszug 02.12.2026");
}

fn keys(rows: &[String], scope: &str) -> Vec<String> {
    let mut rows = parse_rows(&rows.concat());
    unique_keys(&mut rows, scope);
    rows.into_iter().map(|r| r.key).collect()
}

#[test]
fn equal_rows_of_a_day_are_different_documents() {
    let text = "Ertragsabrechnung Depot 9876543210";
    let two = [
        tr_row(text, "15.11.2026", "b"),
        tr_row(text, "15.11.2026", "a"),
    ];
    let before = keys(&two, "login");
    assert_ne!(before[0], before[1]);
    // a third one of that day and a newer document arrive on top: the stored keys stay
    let mut more = vec![
        tr_row("Kontoauszug", "02.12.2026", "d"),
        tr_row(text, "15.11.2026", "c"),
    ];
    more.extend(two.clone());
    let after = keys(&more, "login");
    assert_eq!(after[2..], before[..]);
    assert_eq!(after.iter().collect::<HashSet<_>>().len(), 4);
    // the same document rendered twice is one
    assert_eq!(keys(&[two[0].clone(), two[0].clone()], "login").len(), 1);
}

#[test]
fn only_documents_naming_their_account_are_shared_between_post_boxes() {
    let joint = [tr_row(
        "Kontoauszug DE00 5001 0517 1234 5678 90",
        "02.12.2026",
        "a",
    )];
    assert_eq!(keys(&joint, "one"), keys(&joint, "two"));
    // two owners with the same security: an ISIN is no account
    let own = [tr_row(
        "Ertragsabrechnung ISIN DE0001234567",
        "15.11.2026",
        "a",
    )];
    assert_ne!(keys(&own, "one"), keys(&own, "two"));
    assert_eq!(keys(&own, "one"), keys(&own, "one"));
    // a counter in the chip does not change the Post-Box's identity
    assert_eq!(box_label("Max Muster (3 neu)"), box_label("Max Muster"));
}

#[test]
fn a_list_with_more_pages_or_without_its_rows_is_incomplete() {
    let list = |tail: &str| {
        format!(
            "{}{}{tail}",
            tr_row("Kontoauszug", "02.12.2026", "a"),
            tr_row("Kontoauszug", "02.11.2026", "b")
        )
    };
    let check = |html: &str, since: &str| {
        let rows = parse_rows(html);
        incomplete_listing(&rows, &rows, html, since).is_some()
    };
    assert!(!check(&list(""), ""));
    for more in [
        r#"<a href="./postbox?x=p2" title="Nächste Seite">›</a>"#,
        r#"<button type="button"><span>Mehr anzeigen</span></button>"#,
        r#"<a class="ibbr-pagination__link" href="./postbox?x=p2">2</a>"#,
    ] {
        assert!(check(&list(more), ""), "{more}");
        assert!(check(&list(more), "2026-10-01"), "{more}");
        assert!(
            !check(&list(more), "2026-11-20"),
            "the first page reaches back before the window: {more}"
        );
    }
    assert!(!check(
        &list(
            r#"<button disabled="disabled">Weiter</button><a href="/hilfe">Weitere Informationen</a>"#
        ),
        ""
    ));
    // the page had documents of the window, the answer has none
    let shown = parse_rows(&list(""));
    assert!(incomplete_listing(&shown, &[], "<div></div>", "").is_some());
    assert!(incomplete_listing(&shown, &[], "<div></div>", "2026-11-20").is_some());
    let empty = "<div><p>Es liegen keine neuen Dokumente vor.</p></div>";
    assert!(incomplete_listing(&shown, &[], empty, "2026-11-20").is_some());
    assert!(incomplete_listing(&shown, &[], empty, "2026-12-10").is_none());
}

#[test]
fn logged_shapes_hold_no_names() {
    let shape = page_shape("<title>Banking</title><h1>Guten Tag, Erika Muster</h1>");
    assert!(shape.contains("banking"), "{shape}");
    assert!(
        !shape.contains("Muster") && !shape.contains("muster"),
        "{shape}"
    );
    let shape = listing_shape(POSTBOX_PAGE, &parse_rows(POSTBOX_PAGE));
    assert!(shape.starts_with("2 rows (2 name an account)"), "{shape}");
    assert!(
        !shape.contains("1234567890") && !shape.contains("Muster"),
        "{shape}"
    );
}

#[test]
fn no_rows_are_a_result_only_when_the_page_says_so() {
    let result = |html: &str| incomplete_listing(&[], &parse_rows(html), html, "").is_none();
    for notice in [
        "Keine Dokumente vorhanden",
        "Im gewählten Zeitraum gibt es keine Nachrichten.",
        "Ihre Post-Box ist leer",
    ] {
        assert!(result(&format!("<div><p>{notice}</p></div>")), "{notice}");
    }
    // a changed layout: documents are there, but no row is recognized
    let unknown = r#"<ul><li class="new-row">Kontoauszug 02.12.2026 <a href="./postbox?x=a">Download</a></li></ul>"#;
    assert!(!result(unknown));
    assert!(!result("<div></div>"));
    // rows without a readable link next to a notice for another part of the page
    let broken = r#"<tr class="ibbr-table-row"><td>Kontoauszug</td><td>02.12.2026</td></tr><p>Keine Nachrichten</p>"#;
    assert!(!result(broken));
}

#[test]
fn post_boxes_with_the_same_label_get_distinct_scopes() {
    let chip = |h: &str, label: &str| (page(&h[1..]), label.into());
    let chips = vec![
        chip("./a", "max muster"),
        chip("./b", "max muster erika muster"),
        chip("./c", "max muster"),
    ];
    assert_eq!(
        box_scope("login", &chips, 0),
        box_scope("login", &chips, 2).map(|s| s.replace("\n2", "\n1"))
    );
    assert_ne!(box_scope("login", &chips, 0), box_scope("login", &chips, 2));
    assert_eq!(
        box_scope("login", &chips[..1], 0).as_deref(),
        Some("login\nmax muster")
    );
    // two chips with different labels keep their plain label scope
    let unique = vec![chip("./a", "max muster"), chip("./b", "erika muster")];
    assert_eq!(
        box_scope("login", &unique, 1).as_deref(),
        Some("login\nerika muster")
    );
    let rows = parse_rows(
        &[tr_row(
            "Ertragsabrechnung ISIN DE0001234567",
            "15.11.2026",
            "a",
        )]
        .concat(),
    );
    let mut first = rows.clone();
    let mut second = rows;
    unique_keys(&mut first, &box_scope("login", &chips, 0).unwrap());
    unique_keys(&mut second, &box_scope("login", &chips, 2).unwrap());
    assert_ne!(first[0].key, second[0].key);
}

#[test]
fn a_securities_row_naming_an_unknown_account_gets_no_account() {
    let giro = account(
        AccountKind::Checking,
        "1234567890",
        "DE00500105171234567890",
    );
    let depot = account(AccountKind::Brokerage, "9876543210", "");
    let accounts = [&giro, &depot];
    let mut source = IngPostbox::new(HashSet::new());
    // the row names a depot that is not among the candidates, plus the clearing account
    let html = r#"<tr class="ibbr-table-row"><td>Abrechnung</td><td>Wertpapierabrechnung Depot 9876543211 Verrechnungskonto 1234567890</td><td>03.12.2026</td><td><a href="./postbox?x=dl">Download</a></td></tr>"#;
    let e = entry(&parse_rows(html)[0], 0);
    let mut d = stub(&e).unwrap();
    source.listed.insert(d.source_url.clone(), e);
    assert!(source.assign(&d, &accounts).is_none(), "not the only depot");
    // even a readable PDF naming the candidate depot may not overrule the row
    d.bytes = crate::documents::simple_pdf(&["Depot 9876543210".to_string()]);
    assert!(source.assign(&d, &accounts).is_none());
    // when all named accounts are candidates, the named depot gets it
    let known = r#"<tr class="ibbr-table-row"><td>Abrechnung</td><td>Wertpapierabrechnung Depot 9876543211 Verrechnungskonto 1234567890</td><td>04.12.2026</td><td><a href="./postbox?x=dl2">Download</a></td></tr>"#;
    let depot2 = account(AccountKind::Brokerage, "9876543211", "");
    let with_both = [&giro, &depot, &depot2];
    let e = entry(&parse_rows(known)[0], 0);
    let d = stub(&e).unwrap();
    source.listed.insert(d.source_url.clone(), e);
    assert_eq!(
        source
            .assign(&d, &with_both)
            .map(|a| a.external_ref.as_str()),
        Some("ref-9876543211")
    );
}

#[test]
fn a_downloadable_row_without_a_date_is_counted_and_the_others_are_kept() {
    let good = tr_row("Kontoauszug", "02.12.2026", "a");
    let undated = r#"<tr class="ibbr-table-row"><td>Kontoauszug Heute</td><td><a href="./postbox?x=b">Download</a></td></tr>"#;
    let (rows, left_out) = read_rows(&format!("{undated}{good}"));
    assert_eq!((rows.len(), left_out), (1, 1));
    // a row without a download link is not a document: its date is irrelevant
    let notice = r#"<tr class="ibbr-table-row"><td>Hinweis ohne Datum</td></tr>"#;
    let (rows, left_out) = read_rows(&format!("{good}{notice}"));
    assert_eq!((rows.len(), left_out), (1, 0));
}

#[test]
fn a_post_box_left_out_is_noticed_and_the_others_are_kept() {
    let resolve = |h: &str| {
        h.strip_prefix("./")
            .map(|h| page(&format!("/app/{h}")))
            .ok_or_else(unknown_page)
    };
    let ok: Vec<(String, String)> = (0..MAX_BOXES)
        .map(|i| (format!("./postbox?x={i}"), format!("owner {i}")))
        .collect();
    let (chips, all) = IngPostbox::usable_chips(ok.clone(), resolve);
    assert_eq!((chips.len(), all), (MAX_BOXES, true));
    let mut many = ok.clone();
    many.push(("./postbox?x=more".into(), "one more".into()));
    let (chips, all) = IngPostbox::usable_chips(many, resolve);
    assert_eq!((chips.len(), all), (MAX_BOXES, false));
    let mut broken = ok;
    broken[1].0 = "nowhere".into();
    let (chips, all) = IngPostbox::usable_chips(broken, resolve);
    assert_eq!((chips.len(), all), (MAX_BOXES - 1, false));
}

#[test]
fn a_reference_number_beside_a_known_depot_does_not_hide_the_depot() {
    let depot = account(AccountKind::Brokerage, "9876543210", "");
    let html = tr_row(
        "Wertpapierabrechnung Depot 9876543210 Order 555566667777",
        "03.12.2026",
        "dl",
    );
    let e = entry(&parse_rows(&html)[0], 0);
    let d = stub(&e).unwrap();
    let mut source = IngPostbox::new(HashSet::new());
    source.listed.insert(d.source_url.clone(), e);
    assert!(source.assign(&d, &[&depot]).is_some());
}

#[test]
fn a_securities_document_goes_to_the_depot_only_with_its_number() {
    let giro = account(
        AccountKind::Checking,
        "1234567890",
        "DE00500105171234567890",
    );
    let depot = account(AccountKind::Brokerage, "9876543210", "");
    let accounts = [&giro, &depot];
    let html = tr_row("Ertragsabrechnung ISIN DE0001234567", "15.11.2026", "dl");
    let e = entry(&parse_rows(&html)[0], 0);
    let mut d = stub(&e).unwrap();
    let mut source = IngPostbox::new(HashSet::new());
    source.listed.insert(d.source_url.clone(), e);
    let mut assigned = |pdf: &str| {
        d.bytes = crate::documents::simple_pdf(&[pdf.to_string()]);
        source.assign(&d, &accounts).map(|a| a.external_ref.clone())
    };
    let own = Some("ref-9876543210".to_string());
    assert_eq!(assigned("Depotnummer: 9876543210"), own);
    assert_eq!(assigned("Depotnummer: 1111111111"), None);
    assert_eq!(assigned("Depot 1111111111 Konto 1234567890"), None);
    assert_eq!(assigned("Direkt-Depot Nr.: 1111111111"), None);
    assert_eq!(assigned("Depotkontonummer 1111111111"), None);
    // no depot number: no account, neither the only depot nor the clearing account (#4112)
    assert_eq!(assigned("Ordernummer 555566667777"), None);
    assert_eq!(assigned("Depot Ordernummer 555566667777"), None);
    assert_eq!(assigned("Verrechnungskonto 1234567890"), None);
}

#[test]
fn a_split_foreign_depot_number_counts_as_an_unknown_account() {
    assert!(names_unknown_account("Depot 11111 11111", &[]));
    assert!(!names_unknown_account("Auftrag 11111 11111", &[]));
}
