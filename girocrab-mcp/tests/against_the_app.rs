//! End to end: the adapter against the real socket server of the core, the way
//! the app runs it. Also pins the adapter to the core's wire format (API
//! version, error codes, parameter names), since it does not link the core.

mod common;

use common::{ShortDir, adapter_at, call, text};
use girocrab_core::Vault;
use girocrab_core::local_api::server::LocalApiServer;
use girocrab_core::local_api::{API_VERSION, ShareScope};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A demo vault sharing its first account, served on a socket in `dir`.
struct App {
    vault: Arc<Vault>,
    server: Arc<LocalApiServer>,
    token: String,
    socket: PathBuf,
    shared_account: i64,
}

fn serve(dir: &ShortDir) -> App {
    let vault = Vault::open(dir.0.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    vault.seed_demo_data().unwrap();
    let shared_account = vault.list_accounts().unwrap()[0].id;
    vault
        .set_local_api_scope(ShareScope {
            enabled: true,
            account_ids: vec![shared_account],
            // creating rules needs account numbers shared
            share_account_numbers: true,
            allow_edits: true,
            allow_rule_edits: true,
            ..Default::default()
        })
        .unwrap();
    let token = vault.create_local_api_token().unwrap();
    // One level deeper: the server creates its folder itself, with mode 0700.
    let socket = dir.0.join("api").join("s.sock");
    let server =
        LocalApiServer::start(vault.clone(), socket.to_string_lossy().into(), None).unwrap();
    App {
        vault,
        server,
        token,
        socket,
        shared_account,
    }
}

#[test]
fn tools_read_what_the_user_shares_and_stop_with_the_app() {
    let dir = ShortDir::new();
    let app = serve(&dir);
    let mut mcp = adapter_at(&app.socket, Ok(app.token.clone()));

    let info = call(&mut mcp, "get_info", json!({}));
    assert_eq!(info["isError"], false);
    assert_eq!(info["structuredContent"]["account_count"], 1);
    let accounts = call(&mut mcp, "list_accounts", json!({}));
    assert_eq!(
        accounts["structuredContent"]["items"][0]["id"],
        app.shared_account
    );
    let page = call(&mut mcp, "list_transactions", json!({ "limit": 3 }));
    let bookings = page["structuredContent"]["transactions"]
        .as_array()
        .unwrap();
    assert_eq!(bookings.len(), 3);
    assert!(
        bookings
            .iter()
            .all(|b| b["account_id"] == app.shared_account),
        "only the shared account"
    );
    let summary = call(
        &mut mcp,
        "get_summary",
        json!({ "date_from": "2025-01-01", "date_to": "2026-12-31" }),
    );
    assert_eq!(summary["isError"], false);
    let wrong = call(&mut mcp, "list_transactions", json!({ "nonsense": 1 }));
    assert_eq!(wrong["isError"], true, "the app checks the arguments");

    app.server.stop();
    let gone = call(&mut mcp, "get_info", json!({}));
    assert_eq!(gone["isError"], true);
    assert!(text(&gone).contains("not reachable"));
}

#[test]
fn categories_and_tags_are_set_only_while_edits_are_allowed() {
    let dir = ShortDir::new();
    let app = serve(&dir);
    let mut mcp = adapter_at(&app.socket, Ok(app.token.clone()));
    let page = call(
        &mut mcp,
        "list_transactions",
        json!({ "uncategorized_only": true }),
    );
    // without tags: the demo tags some uncategorized bookings (e.g. an insurer)
    let booking = page["structuredContent"]["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["tags"].as_array().is_some_and(|t| t.is_empty()))
        .expect("the demo has an uncategorized booking without tags");
    assert_eq!(booking["category_source"], "none");
    let id = booking["id"].clone();
    let categories = call(&mut mcp, "list_categories", json!({}));
    let category = categories["structuredContent"]["items"][0]["id"].clone();

    let set = call(
        &mut mcp,
        "set_category",
        json!({ "transaction_ids": [id], "category_id": category }),
    );
    assert_eq!(set["isError"], false, "{}", text(&set));
    assert_eq!(set["structuredContent"]["results"][0]["status"], "changed");
    let tagged = call(
        &mut mcp,
        "set_tags",
        json!({ "transaction_ids": [id], "add": ["Dienstreise"] }),
    );
    assert_eq!(
        tagged["structuredContent"]["created_tags"][0],
        "Dienstreise"
    );
    let tags = call(&mut mcp, "list_tags", json!({}));
    let tag = tags["structuredContent"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Dienstreise")
        .expect("the new tag is listed")
        .clone();
    assert_eq!(tag["booking_count"], 1);
    let page = call(&mut mcp, "list_transactions", json!({ "limit": 500 }));
    let booking = page["structuredContent"]["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(booking["category_id"], category);
    assert_eq!(booking["category_source"], "manual");
    assert_eq!(booking["tags"], json!(["Dienstreise"]));

    let rule = call(
        &mut mcp,
        "create_rule",
        json!({ "name": "Reisen", "pattern": "Hotel", "tags": ["Dienstreise"],
                "account_ids": [app.shared_account] }),
    );
    assert_eq!(rule["isError"], false, "{}", text(&rule));
    let rule_id = rule["structuredContent"]["id"].clone();
    let rules = call(&mut mcp, "list_rules", json!({}));
    let listed = rules["structuredContent"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == rule_id)
        .expect("the new rule is listed")
        .clone();
    assert_eq!(listed["tags"], json!(["Dienstreise"]));
    assert_eq!(listed["account_ids"], json!([app.shared_account]));

    let scope = app.vault.local_api_scope().unwrap();
    app.vault
        .set_local_api_scope(ShareScope {
            allow_edits: false,
            allow_rule_edits: false,
            ..scope
        })
        .unwrap();
    let refused = call(
        &mut mcp,
        "create_rule",
        json!({ "name": "Reisen", "pattern": "Hotel", "tags": ["Dienstreise"],
                "account_ids": [app.shared_account] }),
    );
    assert_eq!(refused["isError"], true);
    assert!(text(&refused).contains("turned off"), "{}", text(&refused));
    let refused = call(
        &mut mcp,
        "set_tags",
        json!({ "transaction_ids": [id], "remove": ["Dienstreise"] }),
    );
    assert_eq!(refused["isError"], true);
    assert!(text(&refused).contains("turned off"), "{}", text(&refused));
    app.server.stop();
}

#[test]
fn the_adapter_speaks_the_cores_protocol() {
    assert_eq!(girocrab_mcp::API_VERSION, API_VERSION);
    let dir = ShortDir::new();
    let app = serve(&dir);
    let mut mcp = adapter_at(&app.socket, Ok(app.token.clone()));

    // Every argument the tools advertise is one the app accepts (it rejects
    // unknown ones), so the schemas cannot drift from the core unnoticed.
    let tools = mcp
        .handle(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .unwrap()["result"]["tools"]
        .clone();
    let categories: Value = serde_json::from_str(
        &app.vault
            .local_api_request(r#"{"v":1,"method":"categories"}"#),
    )
    .unwrap();
    let category = categories["result"][0]["id"].clone();
    let sample = |name: &str, schema: &Value| -> Value {
        match name {
            "category_id" => category.clone(),
            "add" => json!(["Probe"]),
            "remove" => json!(["Andere"]),
            "date_from" => json!("2026-01-01"),
            "date_to" => json!("2026-06-30"),
            "direction" => json!("all"),
            "search" => Value::Null, // needs every field shared; checked below
            "cursor" => Value::Null,
            "name" => json!("Probe"),
            "pattern" => json!("Probe"),
            "field" => json!("any"),
            "match_kind" => json!("keyword"),
            "apply" => json!("none"),
            "tags" => Value::Null, // existing tags only
            "min_amount_cents" | "max_amount_cents" => json!(-100),
            _ => match schema["type"].as_str() {
                Some("integer") => json!(1),
                Some("boolean") => json!(false),
                Some("array") => json!([app.shared_account]),
                other => panic!("no sample for {name}: {other:?}"),
            },
        }
    };
    for tool in tools.as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let mut args = serde_json::Map::new();
        for (field, schema) in tool["inputSchema"]["properties"].as_object().unwrap() {
            let value = sample(field, schema);
            if !value.is_null() {
                args.insert(field.clone(), value);
            }
        }
        let r = call(&mut mcp, name, Value::Object(args));
        assert_eq!(r["isError"], false, "{name}: {}", text(&r));
    }
    let r = call(&mut mcp, "list_transactions", json!({ "search": "x" }));
    assert!(
        text(&r).starts_with("not_shared"),
        "search is known: {}",
        text(&r)
    );

    // The refusals the adapter words for the user carry the core's codes.
    let mut wrong_key = adapter_at(&app.socket, Ok("gcapi_wrong".into()));
    assert!(text(&call(&mut wrong_key, "get_info", json!({}))).contains("did not accept"));
    let scope = app.vault.local_api_scope().unwrap();
    let off = ShareScope {
        enabled: false,
        ..scope.clone()
    };
    app.vault.set_local_api_scope(off).unwrap();
    // switching off revokes the key, so the old key is simply not accepted any more
    assert!(text(&call(&mut mcp, "get_info", json!({}))).contains("did not accept"));
    app.vault.set_local_api_scope(scope).unwrap();
    let server = app.server.clone();
    drop(app); // the app lets go of the vault: the server answers `locked`
    assert!(text(&call(&mut mcp, "get_info", json!({}))).contains("is locked"));
    server.stop();
}

#[test]
fn the_apps_connection_limit_is_waited_out() {
    let dir = ShortDir::new();
    let app = serve(&dir);
    // Other programs hold every connection the app allows (MAX_CLIENTS = 4 in
    // the core's server.rs). A connection counts as held only once the server
    // answered on it: a connect alone may still be in the backlog, or get
    // `busy` while the server has not yet let go of an earlier connection
    // (the server then closes it, and a slot frees up later). No fixed sleeps,
    // so a slow runner only makes this take longer (#1032).
    let hold = || -> Vec<UnixStream> {
        let request = format!(
            "{}\n",
            json!({ "v": API_VERSION, "token": app.token, "method": "info", "params": {} })
        );
        let give_up = Instant::now() + Duration::from_secs(20);
        (0..4)
            .map(|_| {
                loop {
                    let mut stream = UnixStream::connect(&app.socket).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(10)))
                        .unwrap();
                    // Fails if the server already answered `busy` and closed (it
                    // does not read first); that answer is still there to read.
                    let _ = stream.write_all(request.as_bytes());
                    let mut line = String::new();
                    BufReader::new(&stream).read_line(&mut line).unwrap();
                    let answer: Value = serde_json::from_str(&line).unwrap();
                    if answer.get("result").is_some() {
                        break stream; // served: this connection holds a slot
                    }
                    assert_eq!(answer["error"]["code"], "busy", "{answer}");
                    assert!(Instant::now() < give_up, "connections never freed up");
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
            .collect()
    };
    let held = hold();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        drop(held);
    });
    let mut mcp = adapter_at(&app.socket, Ok(app.token.clone()));
    let info = mcp.request("info", json!({})).unwrap();
    assert_eq!(
        info["account_count"], 1,
        "answered once a connection was free"
    );
    release.join().unwrap();

    // Held for good: the user is told GiroCrab is busy.
    let _held = hold();
    let err = mcp.request("info", json!({})).unwrap_err();
    assert!(err.message.contains("busy"), "{}", err.message);
    app.server.stop();
}

/// `girocrab-mcp --check`, as the app's settings pane runs it.
fn check(socket: &std::path::Path, token: Option<&str>) -> (i32, String) {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_girocrab-mcp"));
    cmd.arg("--check")
        .env("GIROCRAB_API_SOCKET", socket)
        .env_remove("GIROCRAB_API_TOKEN");
    if let Some(t) = token {
        cmd.env("GIROCRAB_API_TOKEN", t);
    }
    let out = cmd.output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn check_json_names_the_problem() {
    let dir = ShortDir::new();
    let app = serve(&dir);
    let json_check = |token: &str| -> Value {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_girocrab-mcp"))
            .args(["--check", "--json"])
            .env("GIROCRAB_API_SOCKET", &app.socket)
            .env("GIROCRAB_API_TOKEN", token)
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    };
    // The names the app's settings pane reads (LocalApiCheck in the app).
    assert_eq!(json_check(&app.token)["problem"], "ok");
    assert_eq!(json_check("gcapi_wrong")["problem"], "key_rejected");
    app.server.stop();
    let gone = json_check(&app.token);
    assert_eq!(gone["problem"], "unreachable");
    assert!(gone["message"].as_str().unwrap().contains("not reachable"));
}

#[test]
fn check_tells_each_case_apart() {
    let dir = ShortDir::new();
    let app = serve(&dir);
    let (code, out) = check(&app.socket, Some(&app.token));
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("shared accounts: 1"), "{out}");
    assert_eq!(check(&app.socket, Some("gcapi_wrong")).0, 5);
    let (code, out) = check(&app.socket, None);
    assert_eq!(code, 4);
    assert!(out.starts_with("GiroCrab is reachable."), "{out}");
    let scope = app.vault.local_api_scope().unwrap();
    app.vault
        .set_local_api_scope(ShareScope {
            enabled: false,
            ..scope
        })
        .unwrap();
    // switching off revoked the key (code 5: not accepted)
    assert_eq!(check(&app.socket, Some(&app.token)).0, 5);
    app.server.stop();
    assert_eq!(check(&app.socket, Some(&app.token)).0, 3);
}

/// #2886 Decision 2 guardrail: every non-read-only MCP tool must have its own opt-in
/// `ShareScope::allow_*` toggle (off by default) and must fail with `read_only` when every
/// *other* write toggle is turned on. Prevents silently widening an existing permission.
#[test]
fn every_write_tool_has_its_own_isolated_permission() {
    // Default scope must keep every `allow_*` toggle off.
    let default_json = serde_json::to_value(ShareScope::default()).unwrap();
    let allow_keys: Vec<String> = default_json
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| k.starts_with("allow_"))
        .map(|(k, v)| {
            assert_eq!(v, false, "ShareScope::default().{k} must be false (#2886)");
            k.clone()
        })
        .collect();
    assert!(!allow_keys.is_empty());

    let dir = ShortDir::new();
    let app = serve(&dir);
    let mut mcp = adapter_at(&app.socket, Ok(app.token.clone()));

    let tools = mcp
        .handle(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .unwrap()["result"]["tools"]
        .clone();
    let write_tools: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] != true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();

    // Map each write tool to its `ShareScope::allow_*` field. Only the legacy category/tag
    // pair may share `allow_edits` (until #2886 splits them); every new write tool must have
    // its own dedicated toggle.
    let mut owners: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    for &tool in &write_tools {
        let toggle = match tool {
            "set_category" | "set_tags" => "allow_edits",
            "create_rule" => "allow_rule_edits",
            other => panic!(
                "write tool {other:?} has no dedicated ShareScope::allow_* toggle mapped \
                 in this guardrail test (see #2886 Decision 2)"
            ),
        };
        assert!(
            allow_keys.iter().any(|k| k == toggle),
            "toggle {toggle:?} for {tool:?} not found on ShareScope"
        );
        owners.entry(toggle).or_default().push(tool);
    }
    for (toggle, mapped) in &owners {
        let legacy_pair = *toggle == "allow_edits"
            && mapped.len() == 2
            && mapped.contains(&"set_category")
            && mapped.contains(&"set_tags");
        assert!(
            mapped.len() == 1 || legacy_pair,
            "toggle {toggle:?} is shared by {mapped:?}; each write area needs its own toggle (#2886)"
        );
    }

    // For every write tool: enable EVERY other `allow_*` toggle, disable this tool's toggle,
    // and assert the core refuses the call with `read_only` before touching any data.
    let base_scope = app.vault.local_api_scope().unwrap();
    for (toggle, mapped) in &owners {
        let mut val = serde_json::to_value(&base_scope).unwrap();
        let obj = val.as_object_mut().unwrap();
        for key in &allow_keys {
            obj.insert(key.clone(), json!(key != toggle));
        }
        let isolated: ShareScope = serde_json::from_value(val).unwrap();
        app.vault.set_local_api_scope(isolated).unwrap();

        for &tool in mapped {
            let r = call(&mut mcp, tool, json!({}));
            assert_eq!(r["isError"], true, "{tool} must fail when {toggle} is off");
            assert!(
                text(&r).contains("turned off"),
                "{tool} must return read_only when {toggle} is off (got: {})",
                text(&r)
            );
        }
    }

    // Every tool claiming `readOnlyHint: true` must NOT be gated by any write toggle
    // (catches a write tool accidentally labelled `Access::Read`).
    let read_tools: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    let mut read_only_val = serde_json::to_value(&base_scope).unwrap();
    for key in &allow_keys {
        read_only_val
            .as_object_mut()
            .unwrap()
            .insert(key.clone(), json!(false));
    }
    let read_only_scope: ShareScope = serde_json::from_value(read_only_val).unwrap();
    app.vault.set_local_api_scope(read_only_scope).unwrap();
    for &tool in &read_tools {
        let r = call(&mut mcp, tool, json!({}));
        assert!(
            !text(&r).contains("turned off"),
            "read-only tool {tool} returned read_only (is it actually a write method?): {}",
            text(&r)
        );
    }
    app.server.stop();
}
