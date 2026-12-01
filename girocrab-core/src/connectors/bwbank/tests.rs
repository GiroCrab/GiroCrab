use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use super::*;
use crate::secret::SecretString;

// Invented entries in the shape of the portal's API; no real data.
fn booking(card: &str, bought: Value, booked: Value, text: &str, betrag: Value) -> Value {
    json!({ "kaufdatum": bought, "buchungsTag": booked, "kreditkartennummer": card,
            "verwendungszweck": text, "betrag": betrag, "betragWaehrung": "EUR" })
}

const REF: &str = "bwbank-kso:4999 XXXX XXXX 0001";

#[test]
fn login_takes_only_a_16_digit_card_number() {
    assert_eq!(
        card_number("4999 1234 5678 0001"),
        Some(4_999_123_456_780_001)
    );
    assert_eq!(card_number("4999123456780001"), Some(4_999_123_456_780_001));
    assert_eq!(card_number("499912345678000"), None);
    assert_eq!(card_number("4999-1234-5678-0001"), None);
    assert_eq!(card_number(""), None);
}

#[test]
fn days_come_as_iso_german_or_epoch_milliseconds() {
    assert_eq!(day(&json!("2026-11-19")).as_deref(), Some("2026-11-19"));
    assert_eq!(
        day(&json!("2026-11-19T00:00:00")).as_deref(),
        Some("2026-11-19")
    );
    assert_eq!(day(&json!("19.11.2026")).as_deref(), Some("2026-11-19"));
    // epoch milliseconds count in the system time zone, like the web app shows them
    let ms = 1_795_089_600_000_i64;
    let local = crate::dates::local_date(jiff::Timestamp::from_millisecond(ms).unwrap());
    assert_eq!(day(&json!(ms)), Some(crate::dates::iso(local)));
    assert_eq!(day(&json!("")), None);
    assert_eq!(day(&Value::Null), None);
}

#[test]
fn booking_keeps_sign_dates_and_text() {
    let b = parse_booking(
        REF,
        &booking(
            "4999 XXXX XXXX 0001",
            json!("2026-11-11"),
            json!("2026-11-12"),
            "BEISPIEL  SHOP   BERLIN",
            json!(-23.4),
        ),
    )
    .unwrap();
    assert_eq!(b.account_ref, REF);
    assert_eq!(b.booking_date, "2026-11-12");
    assert_eq!(b.value_date, "2026-11-11");
    assert_eq!(b.amount_cents, -2340);
    assert_eq!(b.currency, "EUR");
    assert_eq!(b.purpose, "BEISPIEL SHOP BERLIN");
    assert_eq!(b.counterparty, "BEISPIEL SHOP BERLIN");
    // no bank id: the vault derives one from the content
    assert!(b.external_id.is_empty());

    // a credit (payment of the bill, refund) stays positive
    let credit = parse_booking(
        REF,
        &booking(
            "",
            json!("2026-11-02"),
            json!("2026-11-02"),
            "GUTSCHRIFT",
            json!(67),
        ),
    )
    .unwrap();
    assert_eq!(credit.amount_cents, 6700);
}

#[test]
fn booking_without_day_or_amount_is_refused() {
    let no_day = booking("", Value::Null, Value::Null, "X", json!(-1));
    assert!(parse_booking(REF, &no_day).is_none());
    let no_amount = booking(
        "",
        json!("2026-11-02"),
        json!("2026-11-02"),
        "X",
        Value::Null,
    );
    assert!(parse_booking(REF, &no_amount).is_none());
    // a missing purchase day falls back to the booking day
    let b = parse_booking(
        REF,
        &booking("", Value::Null, json!("2026-11-02"), "X", json!("-5,00")),
    )
    .unwrap();
    assert_eq!(
        (b.value_date.as_str(), b.amount_cents),
        ("2026-11-02", -500)
    );
}

#[test]
fn card_list_keeps_partner_cards_under_their_main_card() {
    let list = json!([
        { "id": 7, "kreditkartennummer": "4999 XXXX XXXX 0001",
          "unterkarten": [{ "id": 8, "kreditkartennummer": "4999 XXXX XXXX 0002" }] },
        { "id": 9, "kreditkartennummer": "" }
    ]);
    let cards = cards(&list).unwrap();
    assert_eq!(cards.len(), 1, "a card without a number is skipped");
    assert_eq!(cards[0].number, "4999 XXXX XXXX 0001");
    assert_eq!(cards[0].id, json!(7));
    assert_eq!(
        cards[0].partners,
        vec![(json!(8), "4999 XXXX XXXX 0002".to_string())]
    );
    assert!(super::cards(&json!({})).is_none());
}

#[test]
fn partner_bookings_listed_under_the_main_card_are_taken_once() {
    let main = "4999 XXXX XXXX 0001";
    let partner = "4999 XXXX XXXX 0002";
    let known = vec![main.to_string(), partner.to_string()];
    let d = json!("2026-11-12");
    let a = booking(main, d.clone(), d.clone(), "A", json!(-76));
    let p = booking(partner, d.clone(), d.clone(), "P", json!(-15));
    let c = booking("", d.clone(), d.clone(), "C", json!(-1));
    let texts = |answers: &[(String, Vec<Value>)]| -> Vec<String> {
        account_rows(answers, &known)
            .into_iter()
            .map(|t| t["verwendungszweck"].as_str().unwrap().to_string())
            .collect()
    };
    // two identical purchases on one day are two bookings; the partner card's own
    // query wins over its rows under the main card
    let answers = vec![
        (main.to_string(), vec![a.clone(), a.clone(), p.clone(), c]),
        (partner.to_string(), vec![p.clone()]),
    ];
    assert_eq!(texts(&answers), ["A", "A", "C", "P"]);
    // the partner query brought nothing: its rows under the main card stand in
    let answers = vec![
        (main.to_string(), vec![a.clone(), p.clone()]),
        (partner.to_string(), vec![]),
    ];
    assert_eq!(texts(&answers), ["A", "P"]);
    // a card of another account is left to that account
    let other = "4999 XXXX XXXX 0009".to_string();
    let known = vec![main.to_string(), other.clone()];
    let o = booking(&other, d.clone(), d, "O", json!(-2));
    let answers = [(main.to_string(), vec![a, o])];
    assert_eq!(account_rows(&answers, &known).len(), 1);
}

#[test]
fn error_text_reads_the_portal_message() {
    let v = json!({ "messages": { "errors": [{ "key": "x", "text": "PIN falsch." }] } });
    assert_eq!(error_text(&v).as_deref(), Some("PIN falsch."));
    assert_eq!(
        error_text(&json!({ "status": 400, "detail": "Ungültig" })).as_deref(),
        Some("Ungültig")
    );
    assert_eq!(error_text(&json!({})), None);
    assert_eq!(error_text(&Value::Null), None);
}

// ------------------------------------------------------------------ mock portal

const MAIN: &str = "4999 XXXX XXXX 0001";
const PARTNER: &str = "4999 XXXX XXXX 0002";

/// Reads one HTTP request (headers and `Content-Length` body).
fn read_request(s: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = s.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf);
        if let Some(end) = text.find("\r\n\r\n") {
            let len = text[..end]
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            if buf.len() >= end + 4 + len {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

#[derive(Clone, Copy, Default)]
struct Portal {
    /// The main card's list also names the partner card's purchase.
    partner_under_main: bool,
    /// The partner card's own query brings nothing.
    partner_query_empty: bool,
    /// `datumVon` before this day is refused with 400.
    refuse_before: Option<&'static str>,
    /// The second part of the main card's list breaks off in the middle.
    truncate_second_part: bool,
    /// A second main card whose bookings fail with 500.
    second_main_fails: bool,
    /// The card list holds an entry without a card number.
    card_without_number: bool,
    /// The announced second part of the main card's list comes without a list.
    second_part_without_list: bool,
}

const OTHER_MAIN: &str = "4999 XXXX XXXX 0003";

/// A mock of the card portal: card 4999123456780001 / PIN 12345, a main card
/// with one partner card, the main card's list in two parts. Every request
/// line goes to the log, with `!` when the portal's headers were missing.
fn serve(portal: Portal) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    std::thread::spawn(move || {
        let mut logged_in = false;
        let today = crate::dates::today_iso();
        let row = |card: &str, text: &str, betrag: f64| {
            booking(card, json!(today), json!(today), text, json!(betrag))
        };
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let req = read_request(&mut s);
            let first = req.lines().next().unwrap_or("").to_string();
            let head = req.to_ascii_lowercase();
            let mandant = head.contains("kso-mandant: ksobwb");
            let token = head.contains("kso-token: t1");
            log2.lock().unwrap().push(if mandant {
                first.clone()
            } else {
                format!("!{first}")
            });
            let body: Value = serde_json::from_str(req.split("\r\n\r\n").nth(1).unwrap_or(""))
                .unwrap_or(Value::Null);
            let refused =
                json!({ "messages": { "errors": [{ "text": "Kartennummer oder PIN falsch." }] } });
            let (status, answer) = if first.starts_with("POST /ksoweb-server/auth/token") {
                ("200 OK", json!({ "token": "t1" }))
            } else if !token {
                ("403 Forbidden", json!({}))
            } else if first.starts_with("GET /ksoweb-server/auth/pinName") {
                ("200 OK", json!({ "pinNames": ["pin"] }))
            } else if first.starts_with("POST /ksoweb-server/auth/login") {
                if body
                    == json!({ "userId": 4_999_123_456_780_001_u64, "params": ["pin", "12345"] })
                {
                    logged_in = true;
                    ("200 OK", json!({ "kundenData": { "pinStatus": null } }))
                } else {
                    ("400 Bad Request", refused)
                }
            } else if !logged_in {
                ("403 Forbidden", json!({}))
            } else if first.starts_with("GET /ksoweb-server/kreditkarten/umsaetze/kartenliste") {
                ("200 OK", {
                    let mut cards = vec![json!({ "id": 1, "kreditkartennummer": MAIN,
                            "unterkarten": [{ "id": 2, "kreditkartennummer": PARTNER }] })];
                    if portal.second_main_fails {
                        cards.push(json!({ "id": 3, "kreditkartennummer": OTHER_MAIN }));
                    }
                    if portal.card_without_number {
                        cards.push(json!({ "id": 4, "kreditkartennummer": "" }));
                    }
                    json!({ "kreditkartenliste": cards })
                })
            } else if first.starts_with("GET /ksoweb-server/kreditkarten/salden/anzeigen") {
                (
                    "200 OK",
                    json!({ "kreditkartenSaldenliste": [{ "id": 1, "kreditkartennummer": MAIN,
                    "bezeichnung": "Visa Gold", "karteninhaber": "Erika Mustermann", "saldo": -123.45 }] }),
                )
            } else if first.starts_with("POST /ksoweb-server/kreditkarten/umsaetze/") {
                let from = body["datumVon"].as_str().unwrap_or("");
                let more = first.contains("/blaettern");
                if portal.refuse_before.is_some_and(|d| from < d) {
                    (
                        "400 Bad Request",
                        json!({ "messages": { "errors": [{ "text": "Zeitraum zu groß." }] } }),
                    )
                } else if body["id"] == json!(3) {
                    ("500 Internal Server Error", json!({}))
                } else if body["id"] == json!(2) {
                    let rows = if portal.partner_query_empty {
                        vec![]
                    } else {
                        vec![row(PARTNER, "P", -34.0)]
                    };
                    (
                        "200 OK",
                        json!({ "kreditkartenUmsatzliste": rows, "weitereUmsaetzeVorhanden": false }),
                    )
                } else if more {
                    // the second part: two identical purchases
                    (
                        "200 OK",
                        json!({ "kreditkartenUmsatzliste": [row(MAIN, "B", -76.0), row(MAIN, "B", -76.0)],
                        "weitereUmsaetzeVorhanden": false }),
                    )
                } else {
                    let mut rows = vec![row(MAIN, "A", -15.0)];
                    if portal.partner_under_main {
                        rows.push(row(PARTNER, "P", -34.0));
                    }
                    (
                        "200 OK",
                        json!({ "kreditkartenUmsatzliste": rows, "weitereUmsaetzeVorhanden": true }),
                    )
                }
            } else if first.starts_with("POST /ksoweb-server/auth/logout") {
                ("200 OK", json!({}))
            } else {
                ("404 Not Found", json!({}))
            };
            let answer = if portal.truncate_second_part && first.contains("/blaettern") {
                r#"{"kreditkartenUmsatzliste": [{"kaufdatum"#.to_string()
            } else if portal.second_part_without_list && first.contains("/blaettern") {
                "{}".to_string()
            } else {
                answer.to_string()
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (format!("{base}/ksoweb-server"), log)
}

fn ctx(pin: &str, since: &str, full_fetch: bool) -> ConnectContext {
    ConnectContext {
        connection_id: 1,
        login_name: "4999 1234 5678 0001".into(),
        secret: SecretString::new(pin.into()),
        since: since.into(),
        full_fetch,
        ..Default::default()
    }
}

fn texts(out: &FetchResult) -> Vec<String> {
    let mut t: Vec<String> = out.transactions.iter().map(|b| b.purpose.clone()).collect();
    t.sort();
    t
}

#[tokio::test]
async fn login_then_fetch_all_parts_partner_card_and_balance() {
    let (base, log) = serve(Portal::default());
    let mut c = BwBankCardConnector::with_base(base);
    let ctx = ctx("12345", "2026-01-01", false);
    assert!(matches!(c.begin(&ctx).await.unwrap(), Phase::Ready));
    let out = c.fetch(&ctx).await.unwrap();
    c.finish(&ctx).await;

    assert_eq!(out.accounts.len(), 1);
    let account = &out.accounts[0];
    assert_eq!(account.external_ref, format!("bwbank-kso:{MAIN}"));
    assert_eq!(account.kind, AccountKind::CreditCard);
    assert_eq!(account.balance_cents, -12_345);
    assert_eq!(
        (account.name.as_str(), account.owner.as_str()),
        ("Visa Gold", "Erika Mustermann")
    );
    assert_eq!(out.balances_reported, vec![account.external_ref.clone()]);
    assert!(out.accounts_complete);
    // both parts of the main card's list and the partner card, all in one account
    assert_eq!(texts(&out), ["A", "B", "B", "P"]);
    assert!(
        out.transactions
            .iter()
            .all(|t| t.account_ref == account.external_ref)
    );
    assert!(out.warnings.is_empty());
    let log = log.lock().unwrap().clone();
    assert!(
        log.iter().all(|r| !r.starts_with('!')),
        "portal headers missing: {log:?}"
    );
    assert!(log.iter().any(|r| r.contains("/umsaetze/blaettern")));
    assert!(
        log.iter()
            .any(|r| r.starts_with("POST /ksoweb-server/auth/logout"))
    );
}

#[tokio::test]
async fn partner_bookings_under_the_main_card_come_once() {
    for partner_query_empty in [false, true] {
        let (base, _log) = serve(Portal {
            partner_under_main: true,
            partner_query_empty,
            ..Portal::default()
        });
        let mut c = BwBankCardConnector::with_base(base);
        let ctx = ctx("12345", "2026-01-01", false);
        c.begin(&ctx).await.unwrap();
        let out = c.fetch(&ctx).await.unwrap();
        assert_eq!(
            texts(&out),
            ["A", "B", "B", "P"],
            "partner query empty: {partner_query_empty}"
        );
    }
}

#[tokio::test]
async fn wrong_pin_is_an_authentication_error_with_the_portal_text() {
    let (base, log) = serve(Portal::default());
    let mut c = BwBankCardConnector::with_base(base);
    let err = c
        .begin(&ctx("54321", "2026-01-01", false))
        .await
        .unwrap_err();
    match err {
        CoreError::Authentication { message } => {
            assert!(message.contains("PIN falsch"), "{message}")
        }
        other => panic!("{other:?}"),
    }
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("/kreditkarten/"))
    );
}

#[tokio::test]
async fn a_refused_start_date_is_tried_again_with_90_days_in_the_full_fetch() {
    let shorter = crate::dates::iso(crate::dates::today() - crate::dates::days(100));
    let refuse_before: &'static str = Box::leak(shorter.into_boxed_str());
    let portal = Portal {
        refuse_before: Some(refuse_before),
        ..Portal::default()
    };

    let (base, _log) = serve(portal);
    let mut c = BwBankCardConnector::with_base(base);
    let ctx_full = ctx("12345", "2020-01-01", true);
    c.begin(&ctx_full).await.unwrap();
    let out = c.fetch(&ctx_full).await.unwrap();
    assert_eq!(texts(&out), ["A", "B", "B", "P"]);
    assert_eq!(out.warnings.len(), 1);

    // an ordinary sync does not shorten its period silently: the card's bookings
    // wait, with a warning naming it, and the account stays
    let (base, _log) = serve(portal);
    let mut c = BwBankCardConnector::with_base(base);
    let ctx_sync = ctx("12345", "2020-01-01", false);
    c.begin(&ctx_sync).await.unwrap();
    let out = c.fetch(&ctx_sync).await.unwrap();
    assert!(out.transactions.is_empty());
    assert_eq!(out.accounts.len(), 1);
    assert_eq!(out.warnings.len(), 1);
    assert!(out.warnings[0].contains(MAIN), "{}", out.warnings[0]);
}

#[tokio::test]
async fn a_truncated_part_is_no_empty_last_part() {
    for portal in [
        Portal {
            truncate_second_part: true,
            ..Portal::default()
        },
        Portal {
            second_part_without_list: true,
            ..Portal::default()
        },
    ] {
        a_broken_second_part_skips_the_account_bookings(portal).await;
    }
}

async fn a_broken_second_part_skips_the_account_bookings(portal: Portal) {
    let (base, _log) = serve(portal);
    let mut c = BwBankCardConnector::with_base(base);
    let ctx = ctx("12345", "2026-01-01", false);
    c.begin(&ctx).await.unwrap();
    let out = c.fetch(&ctx).await.unwrap();
    // the account keeps its balance, its bookings (all or none) wait for the next sync
    assert_eq!(out.accounts.len(), 1);
    assert_eq!(out.accounts[0].balance_cents, -12_345);
    assert!(out.transactions.is_empty(), "{:?}", texts(&out));
    assert_eq!(out.warnings.len(), 1);
    assert!(out.warnings[0].contains(MAIN), "{}", out.warnings[0]);
}

#[tokio::test]
async fn one_failing_main_card_does_not_cost_the_other_its_bookings() {
    let (base, _log) = serve(Portal {
        second_main_fails: true,
        ..Portal::default()
    });
    let mut c = BwBankCardConnector::with_base(base);
    let ctx = ctx("12345", "2026-01-01", false);
    c.begin(&ctx).await.unwrap();
    let out = c.fetch(&ctx).await.unwrap();
    // both accounts are listed (none counts as closed), only the first one with bookings
    let refs: Vec<&str> = out
        .accounts
        .iter()
        .map(|a| a.external_ref.as_str())
        .collect();
    assert_eq!(
        refs,
        [
            format!("bwbank-kso:{MAIN}"),
            format!("bwbank-kso:{OTHER_MAIN}")
        ]
    );
    assert_eq!(texts(&out), ["A", "B", "B", "P"]);
    assert_eq!(out.warnings.len(), 1);
    assert!(out.warnings[0].contains(OTHER_MAIN), "{}", out.warnings[0]);
}

#[tokio::test]
async fn a_card_without_number_leaves_the_account_list_incomplete() {
    let (base, _log) = serve(Portal {
        card_without_number: true,
        ..Portal::default()
    });
    let mut c = BwBankCardConnector::with_base(base);
    let ctx = ctx("12345", "2026-01-01", false);
    c.begin(&ctx).await.unwrap();
    let out = c.fetch(&ctx).await.unwrap();
    // the readable card comes as usual; no stored account counts as closed
    assert_eq!(out.accounts.len(), 1);
    assert_eq!(texts(&out), ["A", "B", "B", "P"]);
    assert!(!out.accounts_complete);
}
