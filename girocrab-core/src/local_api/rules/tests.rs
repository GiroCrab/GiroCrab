use super::super::*;
use crate::models::{MatchKind, Rule, RuleField};
use crate::test_support::TempDir;
use std::sync::Arc;

fn demo() -> (TempDir, Arc<Vault>) {
    let dir = TempDir::new("local-api-rules");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    v.seed_demo_data().unwrap();
    (dir, v)
}

fn accounts(v: &Vault) -> (i64, i64) {
    let all = v.list_accounts().unwrap();
    let giro = all
        .iter()
        .find(|a| a.name == "Musterbank Girokonto")
        .unwrap()
        .id;
    let other = all.iter().find(|a| a.id != giro).unwrap().id;
    (giro, other)
}

/// Shares `accounts` with everything readable; `rules` allows `create_rule`.
fn share(v: &Vault, accounts: &[i64], rules: bool) -> ShareScope {
    let scope = ShareScope {
        enabled: true,
        account_ids: accounts.to_vec(),
        share_account_numbers: true,
        share_notes: true,
        allow_rule_edits: rules,
        ..Default::default()
    };
    v.set_local_api_scope(scope.clone()).unwrap();
    scope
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

fn err_code(v: &Vault, method: &str, params: Value) -> String {
    call(v, method, params)["error"]["code"]
        .as_str()
        .unwrap_or_else(|| panic!("{method} did not fail"))
        .to_string()
}

fn first_category(v: &Vault) -> i64 {
    let db = v.db().unwrap();
    db.query_row(
        "SELECT min(id) FROM categories WHERE deleted_ms IS NULL",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

/// A rule as the app saves it.
fn app_rule(v: &Vault, name: &str, field: RuleField, accounts: Vec<i64>) -> i64 {
    v.save_rule(Rule {
        id: 0,
        name: name.into(),
        category_id: first_category(v),
        field,
        match_kind: MatchKind::Keyword,
        pattern: "DE89370400440532013000".into(),
        case_sensitive: false,
        min_amount_cents: None,
        max_amount_cents: None,
        account_ids: accounts,
        priority: 5,
        enabled: true,
        match_count: 0,
        tag_ids: Vec::new(),
    })
    .unwrap()
}

fn listed(v: &Vault, id: i64) -> Option<Value> {
    ok(v, "rules", Value::Null)
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .cloned()
}

/// Uncategorised live bookings per side: on `account`, and on every other account.
fn uncategorized(v: &Vault, account: i64) -> (i64, i64) {
    let db = v.db().unwrap();
    let count = |sql: &str| -> i64 { db.query_row(sql, [account], |r| r.get(0)).unwrap() };
    (
        count(
            "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL AND category_id IS NULL \
             AND account_id = ?1",
        ),
        count(
            "SELECT count(*) FROM transactions WHERE deleted_ms IS NULL AND category_id IS NULL \
             AND account_id != ?1",
        ),
    )
}

#[test]
fn rules_show_only_what_reaches_shared_accounts() {
    let (_d, v) = demo();
    let (giro, other) = accounts(&v);
    let everywhere = app_rule(&v, "Überall", RuleField::Any, vec![]);
    let both = app_rule(&v, "Beide", RuleField::Any, vec![giro, other]);
    let hidden = app_rule(&v, "Nur anderes Konto", RuleField::Any, vec![other]);
    share(&v, &[giro], false);

    assert_eq!(listed(&v, everywhere).unwrap()["account_ids"], json!([]));
    assert_eq!(listed(&v, both).unwrap()["account_ids"], json!([giro]));
    assert!(listed(&v, hidden).is_none(), "only on an unshared account");
    share(&v, &[], false);
    assert_eq!(
        ok(&v, "rules", Value::Null),
        json!([]),
        "no account shared, no rule"
    );
    share(&v, &[giro], false);
    let r = listed(&v, everywhere).unwrap();
    assert_eq!(r["name"], "Überall");
    assert_eq!(r["field"], "any");
    assert_eq!(r["match_kind"], "keyword");
    assert_eq!(r["pattern"], "DE89370400440532013000");
}

#[test]
fn match_counts_leave_out_unshared_accounts() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    share(&v, &[giro], false);
    let db = v.db().unwrap();
    let (rule, total, on_giro): (i64, i64, i64) = db
        .query_row(
            "SELECT rule_id, count(*), sum(account_id = ?1) FROM transactions
              WHERE deleted_ms IS NULL AND rule_id IS NOT NULL
              GROUP BY rule_id ORDER BY sum(account_id != ?1) DESC LIMIT 1",
            [giro],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    drop(db);
    assert!(
        on_giro < total,
        "the demo has a rule matching on another account"
    );
    let r = listed(&v, rule).expect("a starter rule has no account limit");
    assert_eq!(r["match_count"], on_giro);
}

#[test]
fn patterns_and_names_follow_the_shared_fields() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    let iban = app_rule(
        &v,
        "Miete Max Mustermann",
        RuleField::CounterpartyIban,
        vec![],
    );
    let payee = app_rule(&v, "Max Mustermann", RuleField::Counterparty, vec![]);
    let scope = share(&v, &[giro], false);

    v.set_local_api_scope(ShareScope {
        share_account_numbers: false,
        ..scope.clone()
    })
    .unwrap();
    assert!(listed(&v, iban).unwrap()["pattern"].is_null());
    // shared field, but the IBAN inside the pattern is masked like in booking texts
    assert_eq!(listed(&v, payee).unwrap()["pattern"], "[IBAN]");

    v.set_local_api_scope(ShareScope {
        share_counterparty: false,
        ..scope
    })
    .unwrap();
    let r = listed(&v, payee).unwrap();
    assert!(r["pattern"].is_null());
    assert!(r["name"].is_null(), "a rule's name is often the payee");
    assert_eq!(
        listed(&v, iban).unwrap()["pattern"],
        "DE89370400440532013000"
    );
}

#[test]
fn creating_rules_needs_its_own_switch() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    let scope = share(&v, &[giro], false);
    v.set_local_api_scope(ShareScope {
        allow_edits: true,
        ..scope
    })
    .unwrap();
    let rule = json!({ "name": "Bäcker", "pattern": "Bäckerei", "category_id": first_category(&v),
                       "account_ids": [giro] });
    assert_eq!(ok(&v, "info", Value::Null)["allows_rule_edits"], false);
    assert_eq!(err_code(&v, "create_rule", rule.clone()), "read_only");
    assert!(
        ok(&v, "rules", Value::Null).is_array(),
        "reading needs no switch"
    );

    share(&v, &[giro], true);
    assert_eq!(ok(&v, "info", Value::Null)["allows_rule_edits"], true);
    let id = ok(&v, "create_rule", rule)["id"].as_i64().unwrap();
    let r = listed(&v, id).unwrap();
    assert_eq!(r["account_ids"], json!([giro]));
    assert_eq!(r["enabled"], true);
    // after the user's rules, only the starter rule for transfers stays behind it (#3510)
    let rules = v.list_rules().unwrap();
    assert_eq!(rules[rules.len() - 2].id, id);
    assert_eq!(rules.last().unwrap().match_kind, MatchKind::CounterBooking);
}

#[test]
fn a_new_rule_stays_on_shared_accounts_and_shared_fields() {
    let (_d, v) = demo();
    let (giro, other) = accounts(&v);
    let scope = share(&v, &[giro], true);
    let cat = first_category(&v);
    let rule = |extra: Value| {
        let mut r =
            json!({ "name": "Test", "pattern": "x", "category_id": cat, "account_ids": [giro] });
        r.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        r
    };
    let before = v.list_rules().unwrap().len();

    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "account_ids": [] }))),
        "invalid_params"
    );
    assert_eq!(
        err_code(
            &v,
            "create_rule",
            rule(json!({ "account_ids": [giro, other] }))
        ),
        "not_shared"
    );
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "account_ids": [-5] }))),
        "not_shared"
    );
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "category_id": -5 }))),
        "invalid_params"
    );
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "category_id": null }))),
        "invalid_params"
    );
    assert_eq!(
        err_code(
            &v,
            "create_rule",
            rule(json!({ "tags": ["Gibt es nicht"] }))
        ),
        "invalid_params"
    );
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "field": "note" }))),
        "invalid_params"
    );
    assert_eq!(
        err_code(
            &v,
            "create_rule",
            rule(json!({ "match_kind": "regex", "pattern": "(" }))
        ),
        "invalid_params"
    );
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "pattern": "  " }))),
        "invalid_params"
    );
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "name": "x".repeat(201) }))),
        "invalid_params"
    );
    assert_eq!(
        err_code(
            &v,
            "create_rule",
            rule(json!({ "min_amount_cents": 5, "max_amount_cents": 1 }))
        ),
        "invalid_params"
    );
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "apply": "all" }))),
        "invalid_params"
    );
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "priority": 1 }))),
        "invalid_params"
    );

    v.set_local_api_scope(ShareScope {
        share_account_numbers: false,
        ..scope
    })
    .unwrap();
    assert_eq!(
        err_code(
            &v,
            "create_rule",
            rule(json!({ "field": "counterparty_iban" }))
        ),
        "not_shared"
    );
    // texts hide long numbers, which a pattern on the raw text could read back
    assert_eq!(err_code(&v, "create_rule", rule(json!({}))), "not_shared");
    assert_eq!(
        err_code(&v, "create_rule", rule(json!({ "field": "purpose" }))),
        "not_shared"
    );
    // a search expression can read every field
    assert_eq!(
        err_code(
            &v,
            "create_rule",
            rule(json!({ "match_kind": "expression" }))
        ),
        "not_shared"
    );
    assert_eq!(v.list_rules().unwrap().len(), before, "nothing was stored");
}

#[test]
fn applying_a_new_rule_touches_only_uncategorized_bookings_on_shared_accounts() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    share(&v, &[giro], true);
    let (on_giro, elsewhere) = uncategorized(&v, giro);
    assert!(
        on_giro > 0 && elsewhere > 0,
        "the demo has uncategorized bookings everywhere"
    );
    let categorized_before: Vec<(i64, Option<i64>)> = {
        let db = v.db().unwrap();
        let mut stmt = db
            .prepare("SELECT id, category_id FROM transactions WHERE category_id IS NOT NULL ORDER BY id")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let cat = first_category(&v);

    // matches every booking: the account limit is what keeps the others out
    let created = ok(
        &v,
        "create_rule",
        json!({ "name": "Alles", "match_kind": "regex", "pattern": ".", "category_id": cat,
                "account_ids": [giro], "apply": "uncategorized" }),
    );
    let (left, elsewhere_after) = uncategorized(&v, giro);
    assert!(
        left < on_giro,
        "bookings on the shared account got the category"
    );
    // what is left are split bookings: their parts carry the categories
    assert_eq!(created["changed_transactions"], on_giro - left);
    assert_eq!(elsewhere_after, elsewhere, "no booking on another account");
    let db = v.db().unwrap();
    let split: i64 = db
        .query_row(
            "SELECT count(*) FROM transactions t WHERE t.deleted_ms IS NULL AND t.category_id IS NULL
               AND t.account_id = ?1
               AND EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)",
            [giro],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, split);
    for (id, category) in categorized_before {
        let now: Option<i64> = db
            .query_row(
                "SELECT category_id FROM transactions WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(now, category, "booking {id} kept its category");
    }
    drop(db);

    let quiet = ok(
        &v,
        "create_rule",
        json!({ "name": "Später", "pattern": "x", "category_id": cat, "account_ids": [giro] }),
    );
    assert!(
        quiet.get("changed_transactions").is_none(),
        "apply defaults to none"
    );
}

#[test]
fn a_rule_can_add_existing_tags_only() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    share(&v, &[giro], true);
    v.create_tag("Dienstreise".into(), "#336699".into())
        .unwrap();
    let id = ok(
        &v,
        "create_rule",
        json!({ "name": "Reisen", "pattern": "Hotel", "tags": ["dienstreise"], "account_ids": [giro] }),
    )["id"]
        .as_i64()
        .unwrap();
    let r = listed(&v, id).unwrap();
    assert!(r["category_id"].is_null(), "a tag-only rule");
    assert_eq!(r["tags"], json!(["Dienstreise"]));
}

/// The starter rule for transfers looks at every own account, a client's rule stands before it:
/// the count it gets back does not tell of a counter booking on an account that is not shared.
#[test]
fn the_count_does_not_depend_on_an_unshared_account() {
    for counter_booking in [false, true] {
        let (_d, v) = demo();
        let (giro, other) = accounts(&v);
        let add = |account: i64, cents: i64| {
            v.db()
                .unwrap()
                .execute(
                    "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents,
                                              purpose, category_source)
                     VALUES (?1, 'api-test-' || ?1, '2026-01-02', ?2, 'Umbuchung Probe4711', 'none')",
                    [account, cents],
                )
                .unwrap();
        };
        add(giro, -123_45);
        if counter_booking {
            add(other, 123_45);
        }
        share(&v, &[giro], true);
        let made = ok(
            &v,
            "create_rule",
            json!({ "name": "Probe", "pattern": "Probe4711", "category_id": first_category(&v),
                    "account_ids": [giro], "apply": "uncategorized" }),
        );
        assert_eq!(made["changed_transactions"], 1, "{counter_booking}");
    }
}
