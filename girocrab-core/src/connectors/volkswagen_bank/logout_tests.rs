//! Signing out after a sync, against a mock portal on localhost.

use std::{
    io::Write,
    sync::{Arc, Mutex},
};

use super::{start_date_tests::read_request, *};

/// A portal without accounts that answers the sign-out with `status`. Every
/// answer carries a new token (`t1`, `t2`, …). Requests go to the log as
/// "request line | token | body".
fn serve(status: &'static str) -> (HttpPortal, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let requests = log.clone();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let Ok(mut s) = stream else { break };
            let req = read_request(&mut s);
            let (head, body) = req.split_once("\r\n\r\n").unwrap_or((&req, ""));
            let line = head.lines().next().unwrap_or("");
            let token = head
                .lines()
                .find_map(|l| l.strip_prefix("authorization: "))
                .unwrap_or("-");
            requests
                .lock()
                .unwrap()
                .push(format!("{line} | {token} | {body}"));
            let (status, answer) = if line.contains("/logout") {
                (status, r#"{"Status":"Success"}"#)
            } else {
                ("200 OK", r#"{"Accounts":[]}"#)
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nAuthorization: bearer t{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                i + 1,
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

#[tokio::test]
async fn a_finished_sync_signs_out_once_with_the_newest_token() {
    // the sync is over: a failed sign-out changes nothing
    for status in ["200 OK", "500 Internal Server Error"] {
        let ctx = ConnectContext::default();
        let (mut portal, log) = serve(status);
        portal.load(&ctx).await.unwrap();
        let mut connector = VolkswagenBankConnector::with_portal(Box::new(portal));
        connector.finish(&ctx).await;
        connector.finish(&ctx).await;
        assert_eq!(
            *log.lock().unwrap(),
            [
                "GET /AccountListService/accountlist HTTP/1.1 | - | ",
                "POST /AuthenticationService/logout HTTP/1.1 | bearer t1 | {}",
            ],
            "{status}"
        );
    }
}

#[tokio::test]
async fn without_a_session_nothing_is_sent() {
    let (portal, log) = serve("200 OK");
    let mut connector = VolkswagenBankConnector::with_portal(Box::new(portal));
    connector.finish(&ConnectContext::default()).await;
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_portal_that_never_answers_does_not_hold_up_the_sync() {
    // connections are taken, but nobody reads or answers
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut portal = HttpPortal {
        api: Some(format!("http://{}", listener.local_addr().unwrap())),
        token: Some("bearer t1".to_string()),
        ..Default::default()
    };
    let started = tokio::time::Instant::now();
    portal.logout().await;
    let waited = started.elapsed();
    assert!(waited < std::time::Duration::from_secs(6), "{waited:?}");
    assert!(portal.token.is_none());
}
