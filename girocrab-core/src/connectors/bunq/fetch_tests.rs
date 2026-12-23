//! The whole fetch against a mock bunq on localhost (#1060).

use std::sync::{Arc, Mutex};

use super::*;
use crate::connectors::{Documents, store_fetch};
use crate::models::ConnectorKind;
use crate::vault::Vault;

/// Part of a request line → HTTP status and body; the first match answers.
pub(super) type Route = (&'static str, u16, String);

pub(super) struct Mock {
    pub(super) routes: Arc<Mutex<Vec<Route>>>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Mock {
    /// Requests whose line contains `part`.
    pub(super) fn count(&self, part: &str) -> usize {
        let seen = self.seen.lock().unwrap();
        seen.iter().filter(|line| line.contains(part)).count()
    }

    fn answer(&self, part: &str, body: String) {
        let mut routes = self.routes.lock().unwrap();
        routes.iter_mut().find(|r| r.0 == part).unwrap().2 = body;
    }
}

pub(super) async fn serve(routes: Vec<Route>) -> (BunqConnector, Mock) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut connector = BunqConnector::new();
    connector.client = Some(crate::connectors::http_client().unwrap());
    connector.base = format!("http://{}", listener.local_addr().unwrap());
    connector.state.user_id = 1;
    let mock = Mock {
        routes: Arc::new(Mutex::new(routes)),
        seen: Arc::default(),
    };
    let (routes, seen) = (mock.routes.clone(), mock.seen.clone());
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 16384];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).to_string();
            let line = head.lines().next().unwrap_or_default().to_string();
            let (code, body) = {
                let routes = routes.lock().unwrap();
                let hit = routes.iter().find(|r| line.contains(r.0));
                hit.map_or((404, "{}".to_string()), |r| (r.1, r.2.clone()))
            };
            seen.lock().unwrap().push(line);
            let resp = format!(
                "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    (connector, mock)
}

fn days_ago(days: i64) -> String {
    let day = crate::dates::today() - crate::dates::days(days);
    format!("{} 12:00:00.000000", crate::dates::iso(day))
}

fn eur(value: &str) -> Value {
    json!({"value": value, "currency": "EUR"})
}

fn list(items: Vec<Value>) -> String {
    json!({ "Response": items }).to_string()
}

fn account(balance: &str) -> String {
    list(vec![json!({"MonetaryAccountBank": {
        "id": 7, "status": "ACTIVE", "created": days_ago(40), "description": "Giro",
        "currency": "EUR", "balance": eur(balance), "alias": [],
    }})])
}

fn payment(id: i64, days: i64, value: &str) -> Value {
    json!({"Payment": {
        "id": id, "created": days_ago(days), "updated": days_ago(days), "amount": eur(value),
        "type": "MASTERCARD", "sub_type": "PAYMENT", "description": "Laden",
        "counterparty_alias": {"display_name": "Laden"},
    }})
}

fn ctx(documents: Documents) -> ConnectContext {
    ConnectContext {
        since: days_ago(30)[..10].to_string(),
        documents,
        ..Default::default()
    }
}

fn vault() -> (crate::test_support::TempDir, Arc<Vault>, i64) {
    let dir = crate::test_support::TempDir::new("girocrab-bunq-fetch");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let v = Vault::open(path, vec![7u8; 32]).unwrap();
    let conn = v
        .add_bank_connection(ConnectorKind::Bunq, String::new(), "me@example.com".into())
        .unwrap();
    (dir, v, conn)
}

fn rows(v: &Vault) -> Vec<(String, i64)> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare("SELECT external_id, amount_cents FROM transactions WHERE deleted_ms IS NULL ORDER BY 1")
        .unwrap();
    let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.map(|r| r.unwrap()).collect()
}

#[tokio::test]
async fn a_second_sync_adds_nothing_and_a_booked_card_payment_replaces_its_hold() {
    let hold = json!({"MasterCardAction": {
        "id": 50, "created": days_ago(1), "decision": "ALLOWED", "clearing_status": "PENDING",
        "amount_billing": eur("9.90"), "amount_local": eur("9.90"), "description": "Laden",
    }});
    let booked = vec![payment(2, 2, "-5.55"), payment(1, 3, "100.00")];
    let (mut c, mock) = serve(vec![
        ("/mastercard-action?", 200, list(vec![hold])),
        ("/payment?", 200, list(booked.clone())),
        ("/monetary-account?", 200, account("94.45")),
    ])
    .await;
    let (_dir, v, conn) = vault();
    let ctx = ctx(Documents::Off);
    for new in [3, 0] {
        let fetched = c.fetch(&ctx).await.unwrap();
        let stored = store_fetch(&v, ConnectorKind::Bunq, conn, fetched).unwrap();
        assert_eq!(stored.transactions_imported, new);
        let expected = [
            ("bunq-1", 10_000),
            ("bunq-2", -555),
            ("pending-hold-bunq-50", -990),
        ];
        assert_eq!(rows(&v), expected.map(|(id, c)| (id.to_string(), c)));
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, 9_445);
    }

    mock.answer("/mastercard-action?", list(vec![]));
    let booked = [vec![payment(3, 1, "-9.90")], booked].concat();
    mock.answer("/payment?", list(booked));
    let fetched = c.fetch(&ctx).await.unwrap();
    store_fetch(&v, ConnectorKind::Bunq, conn, fetched).unwrap();
    let expected = [("bunq-1", 10_000), ("bunq-2", -555), ("bunq-3", -990)];
    assert_eq!(rows(&v), expected.map(|(id, c)| (id.to_string(), c)));
}

#[tokio::test]
async fn an_unreadable_balance_keeps_the_stored_one() {
    let (mut c, mock) = serve(vec![
        ("/mastercard-action?", 200, list(vec![])),
        ("/payment?", 200, list(vec![])),
        ("/monetary-account?", 200, account("94.45")),
    ])
    .await;
    let (_dir, v, conn) = vault();
    for balance in ["94.45", ""] {
        mock.answer("/monetary-account?", account(balance));
        let fetched = c.fetch(&ctx(Documents::Off)).await.unwrap();
        assert_eq!(fetched.balances_unknown.is_empty(), !balance.is_empty());
        store_fetch(&v, ConnectorKind::Bunq, conn, fetched).unwrap();
        assert_eq!(v.list_accounts().unwrap()[0].balance_cents, 9_445);
    }
}

#[tokio::test]
async fn a_balance_without_currency_keeps_the_stored_amount_and_currency() {
    let bare = list(vec![
        json!({"MonetaryAccountBank": {"id": 7, "status": "ACTIVE"}}),
    ]);
    let (mut c, mock) = serve(vec![
        ("/mastercard-action?", 200, list(vec![])),
        ("/payment?", 200, list(vec![])),
        ("/monetary-account?", 200, bare.clone()),
    ])
    .await;
    let (_dir, v, conn) = vault();
    // A new account without any details, the full record, then without details again.
    let full = account("94.45").replace("EUR", "USD");
    for (answer, cents, currency) in [
        (&bare, 0, "EUR"),
        (&full, 9_445, "USD"),
        (&bare, 9_445, "USD"),
    ] {
        mock.answer("/monetary-account?", answer.clone());
        let fetched = c.fetch(&ctx(Documents::Off)).await.unwrap();
        store_fetch(&v, ConnectorKind::Bunq, conn, fetched).unwrap();
        let stored = &v.list_accounts().unwrap()[0];
        assert_eq!(
            (stored.balance_cents, stored.currency.as_str()),
            (cents, currency)
        );
    }
}

#[tokio::test]
async fn statements_of_a_switched_off_account_wait_until_it_is_on_again() {
    let (mut c, mock) = serve(vec![
        ("DELETE ", 200, "{}".into()),
        ("/content", 200, "%PDF-1.4".into()),
        (
            "/customer-statement",
            200,
            list(vec![json!({"Id": {"id": 5}})]),
        ),
        ("/mastercard-action?", 200, list(vec![])),
        ("/payment?", 200, list(vec![])),
        ("/monetary-account?", 200, account("1.00")),
    ])
    .await;
    let mut ctx = ctx(Documents::default());
    ctx.skipped_accounts.insert("bunq:7".into());
    assert!(c.fetch(&ctx).await.unwrap().documents.is_empty());
    assert_eq!(mock.count("/customer-statement"), 0);

    ctx.skipped_accounts.clear();
    assert!(!c.fetch(&ctx).await.unwrap().documents.is_empty());
}

#[tokio::test]
async fn a_new_installation_remembers_the_loaded_documents() {
    let keys = json!({"Response": [
        {"Token": {"token": "t"}},
        {"ServerPublicKey": {"server_public_key": "k"}},
    ]});
    let (mut c, _) = serve(vec![("/installation", 200, keys.to_string())]).await;
    c.state.session_token = "old".to_string().into();
    c.state.statements_done.insert("7:2026-11".into());
    c.state.attachments_done.insert(3);
    c.install().await.unwrap();
    assert!(c.state.session_token.is_empty() && !c.state.device_registered);
    assert!(c.state.statements_done.contains("7:2026-11"));
    assert!(c.state.attachments_done.contains(&3));
}

#[tokio::test]
async fn a_missing_connection_is_a_network_error_not_a_refusal() {
    let (mut c, _) = serve(vec![]).await;
    c.base = "http://127.0.0.1:1".into();
    let err = c.fetch(&ctx(Documents::Off)).await.err().unwrap();
    assert!(matches!(err, CoreError::Network { .. }), "{err}");
}
