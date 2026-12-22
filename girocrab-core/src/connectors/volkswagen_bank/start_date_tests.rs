//! The bank refuses booking lists that start too far back (#1081).
//! Every sync here talks to a mock portal on localhost.

use std::{
    io::{Read, Write},
    sync::{Arc, Mutex},
};

use super::*;

/// The bank's day, also when the computer is in another time zone.
fn back(days: i64) -> String {
    crate::dates::iso(berlin_today() - crate::dates::days(days))
}

/// Reads one HTTP request (headers and `Content-Length` body).
fn read_request(s: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = s.read(&mut chunk).unwrap_or(0);
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf).to_string();
        let done = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
            let length = head.lines().find_map(|l| {
                let l = l.to_ascii_lowercase();
                l.strip_prefix("content-length:")?.trim().parse().ok()
            });
            body.len() >= length.unwrap_or(0)
        });
        if n == 0 || done {
            return text;
        }
    }
}

/// A portal with one account. A booking list from before `oldest` is refused
/// with `status` and `refusal`. The start dates asked for go to the log.
fn serve(
    oldest: String,
    status: &'static str,
    refusal: &'static str,
) -> (HttpPortal, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let asked = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let req = read_request(&mut s);
            let body = req.split_once("\r\n\r\n").map_or("", |(_, b)| b);
            let (status, answer) = if req.starts_with("GET /AccountListService/accountlist") {
                let accounts = json!({"Accounts": [{
                    "AccountNumber": "123", "Iban": "DE00123", "Balance": "71.01",
                    "Features": {"CashFlow": true},
                }]});
                ("200 OK", accounts.to_string())
            } else {
                let body: Value = serde_json::from_str(body).unwrap();
                let from = text(&body, "dateFrom").trim_end_matches('Z').to_string();
                asked.lock().unwrap().push(from.clone());
                if from < oldest {
                    (status, refusal.to_string())
                } else {
                    let flow = json!({"Status": "Success", "CashflowList": [{
                        "PostingDate": format!("{}T12:00:00Z", back(5)), "CreditAmount": "1.00",
                    }]});
                    ("200 OK", flow.to_string())
                }
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    let portal = HttpPortal {
        api: Some(api),
        ..Default::default()
    };
    (portal, log)
}

/// The portal's answer to a start date it does not accept, from the issue.
const TOO_FAR: &str = r#"{"Message":"The request is invalid.","ModelState":{"request.DateFrom":["The DateFrom is too far in the past."]}}"#;

fn ctx(since: String, full_fetch: bool, last_fetch: Option<String>) -> ConnectContext {
    ConnectContext {
        since,
        full_fetch,
        last_fetch_by_account: last_fetch
            .map(|day| ("DE00123".to_string(), day))
            .into_iter()
            .collect(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_new_login_gets_90_days_when_the_bank_refuses_the_longest_period() {
    let (mut portal, asked) = serve(back(91), "400 Bad Request", TOO_FAR);
    let out = portal.load(&ctx(back(3650), true, None)).await.unwrap();
    assert_eq!(out.transactions.len(), 1);
    assert_eq!(*asked.lock().unwrap(), [back(3650), back(90)]);
    assert_eq!(
        out.warnings.len(),
        1,
        "says that older bookings are missing"
    );
}

#[tokio::test]
async fn an_account_without_recent_bookings_keeps_syncing() {
    // fetched last week: nothing older can be missing, so no warning every time
    let (mut portal, asked) = serve(back(91), "400 Bad Request", TOO_FAR);
    let out = portal
        .load(&ctx(back(200), false, Some(back(7))))
        .await
        .unwrap();
    assert_eq!(out.transactions.len(), 1);
    assert_eq!(*asked.lock().unwrap(), [back(200), back(90)]);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);

    // not fetched for longer than the bank reaches back (or unknown): a gap is possible
    for last_fetch in [Some(back(120)), None] {
        let (mut portal, _) = serve(back(91), "400 Bad Request", TOO_FAR);
        let out = portal
            .load(&ctx(back(200), false, last_fetch))
            .await
            .unwrap();
        assert_eq!(out.transactions.len(), 1);
        assert_eq!(out.warnings.len(), 1);
    }
}

#[tokio::test]
async fn a_sync_shortens_its_period_only_for_a_refused_start_date() {
    let other = r#"{"Message":"The request is invalid."}"#;
    for (status, answer) in [
        ("400 Bad Request", other),
        ("404 Not Found", other),
        ("503 Unavailable", TOO_FAR),
    ] {
        for full_fetch in [false, true] {
            let (mut portal, asked) = serve(back(91), status, answer);
            let sync = ctx(back(200), full_fetch, Some(back(7)));
            assert!(portal.load(&sync).await.is_err(), "{status} {full_fetch}");
            assert_eq!(asked.lock().unwrap().len(), 1, "{status} {full_fetch}");
        }
    }
}

/// The bank's day decides, not the computer's: run with another `TZ` to see a difference.
#[tokio::test]
async fn only_a_start_before_the_banks_90_days_is_tried_again() {
    // one day too far for the bank: once more, a day shorter
    let (mut portal, asked) = serve(back(90), "400 Bad Request", TOO_FAR);
    let out = portal.load(&ctx(back(91), true, None)).await.unwrap();
    assert_eq!(out.transactions.len(), 1);
    assert_eq!(*asked.lock().unwrap(), [back(91), back(90)]);

    // the 90 days themselves refused: asking for them again would not help
    let (mut portal, asked) = serve(back(89), "400 Bad Request", TOO_FAR);
    assert!(portal.load(&ctx(back(90), true, None)).await.is_err());
    assert_eq!(*asked.lock().unwrap(), [back(90)]);
}
