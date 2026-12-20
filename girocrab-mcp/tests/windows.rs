//! One server per Windows user, so exercise its full lifecycle in one test.
#![cfg(windows)]

mod common;

use common::{adapter_at, call, text};
use girocrab_core::Vault;
use girocrab_core::local_api::ShareScope;
use girocrab_core::local_api::server::LocalApiServer;
use girocrab_mcp::Problem;
use serde_json::json;
use std::path::PathBuf;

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
            ..Default::default()
        })
        .unwrap();
    let pipe = PathBuf::from(girocrab_pipe::name().unwrap());
    let mut mcp = adapter_at(&pipe, Ok(vault.create_local_api_token().unwrap()));
    let server = LocalApiServer::start(vault.clone(), None).unwrap();
    assert!(LocalApiServer::start(vault.clone(), None).is_err());
    let mut missing = adapter_at(&pipe, Err(girocrab_mcp::no_token()));
    assert_eq!(missing.check().unwrap_err().problem, Problem::NoKey);
    let mut wrong = adapter_at(&pipe, Ok("gcapi_wrong".into()));
    assert_eq!(wrong.check().unwrap_err().problem, Problem::KeyRejected);

    let result = call(&mut mcp, "list_accounts", json!({}));
    assert_eq!(result["isError"], false, "{}", text(&result));
    let shared = result["structuredContent"]["items"].as_array().unwrap();
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0]["id"], accounts[0].id);
    assert!(shared[0]["iban"].is_null());
    let refused = call(
        &mut mcp,
        "list_transactions",
        json!({ "account_ids": [accounts[1].id] }),
    );
    assert_eq!(refused["isError"], true);
    assert!(text(&refused).starts_with("not_shared"));
    assert!(refused.get("structuredContent").is_none());

    vault.revoke_local_api_token().unwrap();
    assert_eq!(mcp.check().unwrap_err().problem, Problem::KeyRejected);
    let mut fresh = adapter_at(&pipe, Ok(vault.create_local_api_token().unwrap()));
    assert_eq!(fresh.check().unwrap()["account_count"], 1);
    drop(vault);
    assert_eq!(fresh.check().unwrap_err().problem, Problem::Locked);
    server.stop();
    // Shutdown is non-blocking. A still-running server returning "locked"
    // must not count as a successful stop.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while fresh.check().unwrap_err().problem != Problem::Unreachable {
        assert!(std::time::Instant::now() < deadline, "pipe still reachable");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
