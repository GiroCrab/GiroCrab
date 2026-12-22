//! One server per Windows user, so exercise its full lifecycle in one test.
#![cfg(windows)]

mod common;

use common::{adapter_at, rpc, text};
use girocrab_core::Vault;
use girocrab_core::local_api::ShareScope;
use girocrab_core::local_api::server::LocalApiServer;
use girocrab_mcp::Problem;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Keep the same stdio session open across changes to the vault.
struct Client {
    child: Child,
    replies: mpsc::Receiver<String>,
    id: u32,
}

impl Client {
    fn start(token: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_girocrab-mcp"))
            .env_remove("GIROCRAB_API_SOCKET")
            .env("GIROCRAB_API_TOKEN", token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // A missing newline or flush must fail this test, not hang the runner.
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            replies,
            id: 0,
        };
        let init = client.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {},
                    "clientInfo": { "name": "test", "version": "1" } }),
        );
        assert_eq!(init["protocolVersion"], "2025-06-18");
        client.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(rpc(json!(self.id), method, params));
        let line = self.replies.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(!line.contains("gcapi_"), "key echoed by adapter");
        let mut reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], self.id);
        reply["result"].take()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn assert_refused(result: Value, reason: &str) {
    assert_eq!(result["isError"], true);
    assert!(text(&result).contains(reason), "{}", text(&result));
    assert!(result.get("structuredContent").is_none());
}

#[test]
fn named_pipe_enforces_key_scope_and_vault_lifetime() {
    let vault = Vault::open(":memory:".into(), vec![7; 32]).unwrap();
    vault.seed_demo_data().unwrap();
    let accounts = vault.list_accounts().unwrap();
    assert!(!vault.local_api_scope().unwrap().enabled);
    vault
        .set_local_api_scope(ShareScope {
            enabled: true,
            account_ids: vec![accounts[0].id],
            share_counterparty: false,
            share_purpose: false,
            ..Default::default()
        })
        .unwrap();
    let pipe = PathBuf::from(girocrab_pipe::name().unwrap());
    let token = vault.create_local_api_token().unwrap();
    let server = LocalApiServer::start(vault.clone(), None).unwrap();
    assert!(LocalApiServer::start(vault.clone(), None).is_err());
    let mut missing = adapter_at(&pipe, Err(girocrab_mcp::no_token()));
    assert_eq!(missing.check().unwrap_err().problem, Problem::NoKey);
    assert_refused(
        Client::start("gcapi_wrong").call("list_accounts", json!({})),
        "did not accept",
    );

    let mut mcp = Client::start(&token);
    let result = mcp.call("list_accounts", json!({}));
    assert_eq!(result["isError"], false, "{}", text(&result));
    let shared = result["structuredContent"]["items"].as_array().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&text(&result)).unwrap(),
        json!(shared)
    );
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0]["id"], accounts[0].id);
    assert!(shared[0].get("iban").is_none());
    assert!(shared[0].get("account_number").is_none());

    let page = mcp.call("list_transactions", json!({ "limit": 3 }));
    assert_eq!(page["isError"], false, "{}", text(&page));
    assert_eq!(
        serde_json::from_str::<Value>(&text(&page)).unwrap(),
        page["structuredContent"]
    );
    let rows = page["structuredContent"]["transactions"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert_eq!(row["account_id"], accounts[0].id);
        assert!(row["amount_cents"].is_i64());
        assert_eq!(row["merchant"], "");
        assert_eq!(row["payment_method"], "");
        for field in [
            "counterparty",
            "counterparty_iban",
            "purpose",
            "booking_text",
            "note",
        ] {
            assert!(row.get(field).is_none(), "{field} not shared");
        }
    }
    assert_refused(
        mcp.call(
            "list_transactions",
            json!({ "account_ids": [accounts[1].id] }),
        ),
        "not_shared",
    );

    vault.revoke_local_api_token().unwrap();
    assert_refused(mcp.call("list_accounts", json!({})), "did not accept");
    let mut revoked = adapter_at(&pipe, Ok(token));
    assert_eq!(revoked.check().unwrap_err().problem, Problem::KeyRejected);
    let new_token = vault.create_local_api_token().unwrap();
    let mut fresh = adapter_at(&pipe, Ok(new_token.clone()));
    assert_eq!(fresh.check().unwrap()["account_count"], 1);
    // Leave far more replies than the pipe buffer can hold unread. A stalled
    // client must not keep the pipe name after a lock and subsequent unlock.
    let mut stalled = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&pipe)
        .unwrap();
    stalled.write_all(&[b'\n'; 4096]).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    server.stop();
    let deadline = Instant::now() + Duration::from_secs(3);
    let server = loop {
        match LocalApiServer::start(vault.clone(), None) {
            Ok(server) => break server,
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => panic!("stalled reader prevented restart: {e}"),
        }
    };
    drop(stalled);
    assert_eq!(fresh.check().unwrap()["account_count"], 1);
    let mut unlocked = Client::start(&new_token);
    let info = unlocked.call("get_info", json!({}));
    assert_eq!(info["structuredContent"]["account_count"], 1);
    drop(vault);
    assert_refused(unlocked.call("list_accounts", json!({})), "is locked");
    assert_eq!(fresh.check().unwrap_err().problem, Problem::Locked);
    server.stop();
    // Shutdown is non-blocking. A still-running server returning "locked"
    // must not count as a successful stop.
    let deadline = Instant::now() + Duration::from_secs(3);
    while fresh.check().unwrap_err().problem != Problem::Unreachable {
        assert!(Instant::now() < deadline, "pipe still reachable");
        std::thread::sleep(Duration::from_millis(10));
    }
}
