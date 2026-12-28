use super::super::*;
use crate::test_support::TempDir;
use rusqlite::params;
use std::sync::Arc;

/// An empty vault with one account per name, in this order.
fn vault(names: &[&str]) -> (TempDir, Arc<Vault>, Vec<i64>) {
    let dir = TempDir::new("local-api-groups");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    let ids = {
        let db = v.db().unwrap();
        db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
            .unwrap();
        let kind_group = db.last_insert_rowid();
        names
            .iter()
            .map(|name| {
                db.execute(
                    "INSERT INTO accounts(group_id, external_ref, name, kind) VALUES (?1, ?2, ?2, 'checking')",
                    params![kind_group, name],
                )
                .unwrap();
                db.last_insert_rowid()
            })
            .collect()
    };
    (dir, v, ids)
}

fn share(v: &Vault, accounts: &[i64], edit: impl FnOnce(&mut ShareScope)) {
    let mut scope = ShareScope {
        enabled: true,
        account_ids: accounts.to_vec(),
        ..Default::default()
    };
    edit(&mut scope);
    v.set_local_api_scope(scope).unwrap();
}

fn call(v: &Vault, method: &str, params: Value) -> Value {
    let req = json!({ "v": 1, "method": method, "params": params }).to_string();
    serde_json::from_str(&v.local_api_request(&req)).unwrap()
}

fn ok(v: &Vault, method: &str, params: Value) -> Value {
    let resp = call(v, method, params);
    assert!(resp.get("error").is_none(), "{method}: {resp}");
    resp["result"].clone()
}

/// A group as the app creates it, with `accounts` moved into it in this order.
fn group(v: &Vault, name: &str, parent: Option<&str>, accounts: &[i64]) -> String {
    let uuid = v
        .create_user_group_in(name.into(), "folder".into(), parent.map(String::from))
        .unwrap();
    for id in accounts {
        v.move_account_to_group(*id, Some(uuid.clone()), None)
            .unwrap();
    }
    uuid
}

/// The listed groups as (name, depth, position, account ids).
fn tree(v: &Vault) -> Vec<(String, u64, u64, Vec<i64>)> {
    ok(v, "account_groups", Value::Null)["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["name"].as_str().unwrap().to_string(),
                g["depth"].as_u64().unwrap(),
                g["position"].as_u64().unwrap(),
                serde_json::from_value(g["account_ids"].clone()).unwrap(),
            )
        })
        .collect()
}

fn row(name: &str, depth: u64, position: u64, accounts: &[i64]) -> (String, u64, u64, Vec<i64>) {
    (name.to_string(), depth, position, accounts.to_vec())
}

#[test]
fn groups_show_only_what_the_shared_accounts_show() {
    let (_d, v, ids) = vault(&["A", "B", "C", "X", "Y", "Z", "W"]);
    let [a, b, c, x, y, z, _w] = ids[..] else {
        panic!()
    };
    // in sidebar order; X, Y, Z and W are not shared
    let privat = group(&v, "Privat", None, &[x, a]);
    let geheim = group(&v, "Geheim", None, &[y]);
    let familie = group(&v, "Familie", None, &[]);
    let kinder = group(&v, "Kinder", Some(&familie), &[b]);
    let verborgen = group(&v, "Verborgen", None, &[]);
    let tief = group(&v, "Tief", Some(&verborgen), &[z]);
    let innen = group(&v, "Innen", Some(&verborgen), &[]);
    let leer = group(&v, "Leer", None, &[]);
    // C and W stay in "Ohne Gruppe"
    share(&v, &[a, b, c], |_| {});

    assert_eq!(
        tree(&v),
        [
            row("Privat", 0, 0, &[a]),
            row("Familie", 0, 1, &[]),
            row("Kinder", 1, 0, &[b]),
        ],
        "a group with a shared account, also in a subgroup"
    );
    let result = ok(&v, "account_groups", Value::Null);
    assert_eq!(result["ungrouped_account_ids"], json!([c]));
    let by_name = |name: &str| {
        result["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(by_name("Privat")["id"], json!(privat));
    assert_eq!(by_name("Privat")["parent_id"], Value::Null);
    assert_eq!(by_name("Kinder")["parent_id"], json!(familie));
    assert_eq!(by_name("Kinder")["id"], json!(kinder));

    // nothing of the rest: no name, no id, no account, no count
    let text = result.to_string();
    for hidden in [
        "Geheim",
        "Verborgen",
        "Tief",
        "Innen",
        "Leer",
        &geheim,
        &verborgen,
        &tief,
        &innen,
        &leer,
    ] {
        assert!(!text.contains(hidden), "{hidden} shows in {text}");
    }
    let mut numbers = Vec::new();
    fn collect(v: &Value, out: &mut Vec<i64>) {
        match v {
            Value::Number(n) => out.extend(n.as_i64()),
            Value::Array(a) => a.iter().for_each(|x| collect(x, out)),
            Value::Object(o) => o.values().for_each(|x| collect(x, out)),
            _ => {}
        }
    }
    for g in result["groups"].as_array().unwrap() {
        collect(&g["account_ids"], &mut numbers);
        let keys: Vec<&String> = g.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "account_ids",
                "color",
                "depth",
                "id",
                "name",
                "parent_id",
                "position",
                "symbol"
            ],
            "no field that could count hidden accounts"
        );
    }
    collect(&result["ungrouped_account_ids"], &mut numbers);
    numbers.sort_unstable();
    assert_eq!(numbers, [a, b, c], "only shared accounts are named");

    // sharing the account shows its group and the one above it, as stored
    share(&v, &[a, b, c, z], |_| {});
    assert_eq!(
        tree(&v),
        [
            row("Privat", 0, 0, &[a]),
            row("Familie", 0, 1, &[]),
            row("Kinder", 1, 0, &[b]),
            row("Verborgen", 0, 2, &[]),
            row("Tief", 1, 0, &[z]),
        ]
    );
    // a group does not appear when its last unshared account goes
    share(&v, &[a, b, c], |_| {});
    let before = ok(&v, "account_groups", Value::Null);
    v.set_account_archived(y, true).unwrap();
    v.delete_account(y).unwrap();
    assert_eq!(ok(&v, "account_groups", Value::Null), before);

    share(&v, &[], |_| {});
    assert_eq!(tree(&v), []);
    assert_eq!(
        ok(&v, "account_groups", Value::Null)["ungrouped_account_ids"],
        json!([])
    );
}

#[test]
fn groups_and_accounts_come_in_sidebar_order() {
    let (_d, v, ids) = vault(&["A", "B", "C", "D", "E"]);
    let [a, b, c, d, e] = ids[..] else { panic!() };
    let zwei = group(&v, "Zwei", None, &[a, b, c]);
    let eins = group(&v, "Eins", None, &[e]);
    let unter = group(&v, "Unter", Some(&zwei), &[d]);
    v.reorder_user_groups(vec![eins.clone(), zwei.clone(), unter.clone()])
        .unwrap();
    v.reorder_accounts_in_group(Some(zwei.clone()), vec![c, a, b])
        .unwrap();
    v.set_user_group_color(eins.clone(), Some("#2563eb".into()))
        .unwrap();
    v.update_user_group(zwei.clone(), "Zwei".into(), "star".into(), true)
        .unwrap();
    share(&v, &[a, b, c, d, e], |_| {});

    assert_eq!(
        tree(&v),
        [
            row("Eins", 0, 0, &[e]),
            row("Zwei", 0, 1, &[c, a, b]),
            row("Unter", 1, 0, &[d]),
        ]
    );
    // the same tree as the sidebar's, group by group
    let sidebar: Vec<(String, Vec<i64>)> = v
        .list_user_groups()
        .unwrap()
        .into_iter()
        .map(|g| (g.uuid, g.accounts.into_iter().map(|a| a.id).collect()))
        .collect();
    let result = ok(&v, "account_groups", Value::Null);
    let api: Vec<(String, Vec<i64>)> = result["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["id"].as_str().unwrap().to_string(),
                serde_json::from_value(g["account_ids"].clone()).unwrap(),
            )
        })
        .collect();
    assert_eq!(api, sidebar);
    assert_eq!(result["ungrouped_account_ids"], json!([]));
    assert_eq!(result["groups"][0]["color"], "#2563EB");
    assert_eq!(result["groups"][1]["color"], Value::Null);
    assert_eq!(result["groups"][1]["symbol"], "star");
    // the ids of `accounts`, so a client can join
    let accounts: Vec<i64> = ok(&v, "accounts", Value::Null)
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_i64().unwrap())
        .collect();
    assert!(
        api.iter()
            .flat_map(|(_, ids)| ids)
            .all(|id| accounts.contains(id))
    );
}

#[test]
fn group_names_hide_numbers_like_account_names() {
    let (_d, v, ids) = vault(&["Giro 12345678"]);
    group(&v, "Depot 12345678", None, &[ids[0]]);
    share(&v, &ids, |_| {});
    assert_eq!(ok(&v, "accounts", Value::Null)[0]["name"], "Giro [number]");
    assert_eq!(tree(&v)[0].0, "Depot [number]");
    share(&v, &ids, |s| s.share_account_numbers = true);
    assert_eq!(tree(&v)[0].0, "Depot 12345678");
}

#[test]
fn groups_need_access_but_no_write_switch() {
    let (_d, v, ids) = vault(&["A"]);
    group(&v, "Privat", None, &ids);
    let code = |v: &Vault| call(v, "account_groups", Value::Null)["error"]["code"].clone();
    assert_eq!(code(&v), "disabled");
    share(&v, &ids, |_| {});
    // every write switch is off in this scope
    assert_eq!(tree(&v), [row("Privat", 0, 0, &ids)]);
}
