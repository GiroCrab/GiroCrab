use super::super::*;
use super::spares_masked_numbers;
use crate::models::{MatchKind, Rule, RuleField};
use crate::rules::{CompiledRule, RuleInput};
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

/// `share` with rule edits allowed, but account numbers not shared.
fn share_without_numbers(v: &Vault, accounts: &[i64]) -> ShareScope {
    let scope = ShareScope {
        share_account_numbers: false,
        ..share(v, accounts, true)
    };
    v.set_local_api_scope(scope.clone()).unwrap();
    assert_eq!(ok(v, "info", Value::Null)["shares_account_numbers"], false);
    scope
}

/// Rewrites bookings of `account` to these (purpose, amount) pairs, without a category.
fn bookings(v: &Vault, account: i64, rows: &[(&str, i64)]) -> Vec<i64> {
    let db = v.db().unwrap();
    let ids: Vec<i64> = db
        .prepare(
            "SELECT t.id FROM transactions t WHERE t.deleted_ms IS NULL AND t.account_id = ?1
               AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
              ORDER BY t.id LIMIT ?2",
        )
        .unwrap()
        .query_map([account, rows.len() as i64], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(ids.len(), rows.len());
    for (id, (purpose, amount)) in ids.iter().zip(rows) {
        db.execute(
            "UPDATE transactions SET purpose = ?2, amount_cents = ?3, counterparty = 'Musterdepot',
                    booking_text = '', category_id = NULL, rule_id = NULL, category_source = 'none'
              WHERE id = ?1",
            rusqlite::params![id, purpose, amount],
        )
        .unwrap();
    }
    ids
}

/// A booking as a client reads it.
fn booking(v: &Vault, id: i64) -> Value {
    let mut params = json!({ "limit": 500 });
    loop {
        let page = ok(v, "transactions", params.clone());
        if let Some(t) = page["transactions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
        {
            return t.clone();
        }
        params["cursor"] = json!(page["next_cursor"].as_str().expect("booking not listed"));
    }
}

#[test]
fn without_account_numbers_a_keyword_rule_without_digits_is_created_and_applies() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    v.create_tag("Kinder".into(), "#336699".into()).unwrap();
    let ids = bookings(
        &v,
        giro,
        &[
            ("WP-ABRECHNUNG Depot 12345678", -20000),
            ("Sparplan ISIN Musterfonds", -20000),
            ("WP-ABRECHNUNG Depot 12345678", -15000),
            ("Dauerauftrag Miete", -20000),
        ],
    );
    share_without_numbers(&v, &[giro]);

    let created = ok(
        &v,
        "create_rule",
        json!({ "name": "Sparplan Kinder", "field": "purpose", "match_kind": "keyword",
                "pattern": "Sparplan ISIN|WP-ABRECHNUNG", "min_amount_cents": -20000,
                "max_amount_cents": -20000, "category_id": null, "tags": ["Kinder"],
                "account_ids": [giro], "apply": "uncategorized" }),
    );
    assert_eq!(created["changed_transactions"], 2);
    let tagged: Vec<bool> = ids
        .iter()
        .map(|id| booking(&v, *id)["tags"] == json!(["Kinder"]))
        .collect();
    assert_eq!(
        tagged,
        [true, true, false, false],
        "not the other amount, not the other text"
    );
    assert_eq!(
        booking(&v, ids[0])["purpose"],
        "WP-ABRECHNUNG Depot [number]",
        "the number stays masked"
    );
    let r = listed(&v, created["id"].as_i64().unwrap()).unwrap();
    assert_eq!(r["pattern"], "Sparplan ISIN|WP-ABRECHNUNG");
    assert_eq!(r["field"], "purpose");
    assert_eq!(r["match_count"], 0, "a rule without a category counts none");
}

#[test]
fn without_account_numbers_a_pattern_that_could_read_a_number_is_refused() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    let cat = first_category(&v);
    let rule = |extra: &Value| {
        let mut r = json!({ "name": "Test", "pattern": "Miete", "category_id": cat, "account_ids": [giro] });
        r.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        r
    };
    let probes = [
        json!({ "match_kind": "regex", "pattern": "^Vertrag 1" }),
        json!({ "match_kind": "regex", "pattern": r"^Vertrag \d" }),
        // a regex is not looked into: also one that is a plain word
        json!({ "match_kind": "regex" }),
        json!({ "match_kind": "expression" }),
        json!({ "pattern": "Vertrag 1" }),
        // digits of other scripts are masked too; the rest is numeric as well
        json!({ "pattern": "Vertrag ٣" }),
        json!({ "pattern": "Vertrag ３" }),
        json!({ "pattern": "Fläche m²" }),
        json!({ "pattern": "Teil Ⅷ" }),
        json!({ "pattern": "½ Miete" }),
        // a word that is only a separator matches between two digits of a number
        json!({ "pattern": "Miete|-" }),
        json!({ "pattern": "Miete,/" }),
        json!({ "pattern": "Miete\n." }),
        json!({ "field": "counterparty_iban", "pattern": "DE" }),
    ];
    let scope = share_without_numbers(&v, &[giro]);
    let before = v.list_rules().unwrap().len();
    for probe in &probes {
        let error = call(&v, "create_rule", rule(probe))["error"].clone();
        assert_eq!(error["code"], "not_shared", "{probe}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("only keyword rules") && message.contains("no digit"),
            "{probe}: {message}"
        );
    }
    assert_eq!(v.list_rules().unwrap().len(), before, "nothing was stored");
    // control: words with letters and without digits
    for pattern in ["Miete", "Miete|Neben-Kosten", "Müller, Hans\nGmbH & Co."] {
        ok(&v, "create_rule", rule(&json!({ "pattern": pattern })));
    }

    // with account numbers shared, each of them is a rule as before
    v.set_local_api_scope(ShareScope {
        share_account_numbers: true,
        ..scope
    })
    .unwrap();
    for probe in &probes {
        ok(&v, "create_rule", rule(probe));
    }
}

#[test]
fn without_account_numbers_the_other_limits_of_a_new_rule_stay() {
    let (_d, v) = demo();
    let (giro, other) = accounts(&v);
    let cat = first_category(&v);
    let rule = |extra: Value| {
        let mut r = json!({ "name": "Test", "pattern": "Miete", "category_id": cat, "account_ids": [giro] });
        r.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        r
    };
    let scope = share_without_numbers(&v, &[giro]);
    let message = |params: Value| {
        let error = call(&v, "create_rule", params)["error"].clone();
        assert_eq!(error["code"], "not_shared");
        error["message"].as_str().unwrap().to_string()
    };

    // an account that is not shared
    assert_eq!(
        message(rule(json!({ "account_ids": [giro, other] }))),
        format!("account {other} is not shared")
    );
    // a field that is not shared
    v.set_local_api_scope(ShareScope {
        share_purpose: false,
        ..scope.clone()
    })
    .unwrap();
    for field in ["any", "purpose", "booking_text"] {
        assert_eq!(
            message(rule(json!({ "field": field }))),
            "the rule would read fields that are not shared"
        );
    }
    ok(&v, "create_rule", rule(json!({ "field": "counterparty" })));
    // rule edits switched off
    v.set_local_api_scope(ShareScope {
        allow_rule_edits: false,
        ..scope.clone()
    })
    .unwrap();
    assert_eq!(err_code(&v, "create_rule", rule(json!({}))), "read_only");
    // control: the same request with the switch on
    v.set_local_api_scope(scope).unwrap();
    ok(&v, "create_rule", rule(json!({})));
}

/// Decided, not missed (module comment, "Accepted rest"): a keyword without
/// digits reaches the letters of a masked IBAN, never its digits.
#[test]
fn without_account_numbers_a_letter_run_inside_an_iban_still_matches() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    let cat = first_category(&v);
    let ids = bookings(
        &v,
        giro,
        &[
            ("Miete an NL91 ABNA 0417 1643 00", -90000),
            ("Miete an Max Mustermann", -90000),
        ],
    );
    share_without_numbers(&v, &[giro]);
    assert_eq!(booking(&v, ids[0])["purpose"], "Miete an [IBAN]");
    let hits = |pattern: &str| {
        ok(
            &v,
            "create_rule",
            json!({ "name": "Test", "field": "purpose", "pattern": pattern, "category_id": cat,
                    "account_ids": [giro], "apply": "uncategorized" }),
        )["changed_transactions"]
            .clone()
    };

    // control: a bank code that is not in the IBAN
    assert_eq!(hits("INGB"), 0);
    assert!(booking(&v, ids[0])["category_id"].is_null());
    // the bank code
    assert_eq!(hits("ABNA"), 1);
    assert_eq!(booking(&v, ids[0])["category_id"], cat);
    assert!(booking(&v, ids[1])["category_id"].is_null());
    // a digit of it cannot be asked for
    assert_eq!(
        err_code(
            &v,
            "create_rule",
            json!({ "name": "Test", "field": "purpose", "pattern": "NL9", "category_id": cat,
                    "account_ids": [giro] })
        ),
        "not_shared"
    );
}

/// Decided, not missed (module comment, "Accepted rest"): the IBAN mask can take
/// the words after an IBAN-like token with it, and a keyword still reads them.
#[test]
fn without_account_numbers_words_the_iban_mask_swallows_still_match() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    let cat = first_category(&v);
    let ids = bookings(
        &v,
        giro,
        &[
            ("Rechnung AB12 vom Kunden Hans Meier 2024 0815", -100),
            ("Rechnung AB12 vom Kunden Erika Muster 2024 0815", -100),
        ],
    );
    share_without_numbers(&v, &[giro]);
    for id in &ids {
        assert_eq!(booking(&v, *id)["purpose"], "Rechnung [IBAN]");
    }
    let created = ok(
        &v,
        "create_rule",
        json!({ "name": "Test", "field": "purpose", "pattern": "Hans Meier", "category_id": cat,
                "account_ids": [giro], "apply": "uncategorized" }),
    );
    assert_eq!(created["changed_transactions"], 1);
    assert_eq!(booking(&v, ids[0])["category_id"], cat);
    assert!(booking(&v, ids[1])["category_id"].is_null());
}

/// A keyword is matched literally (`regex::escape` in the engine): what would
/// read digits as a regular expression is a text like any other.
#[test]
fn without_account_numbers_a_keyword_that_reads_like_a_regex_is_matched_literally() {
    let (_d, v) = demo();
    let (giro, _) = accounts(&v);
    let patterns = [r"\d", r"Vertrag \d", "[[:digit:]]", r"\pN", "g .", "g .*R"];
    let own: Vec<String> = patterns
        .iter()
        .map(|p| format!("Muster {p} Ende"))
        .collect();
    let mut rows = vec![("Vertrag 12345678 Rate", -100)];
    rows.extend(own.iter().map(|text| (text.as_str(), -100)));
    let ids = bookings(&v, giro, &rows);
    share_without_numbers(&v, &[giro]);
    for (n, pattern) in patterns.iter().enumerate() {
        let tag = format!("Muster {n}");
        v.create_tag(tag.clone(), "#336699".into()).unwrap();
        ok(
            &v,
            "create_rule",
            json!({ "name": "Test", "field": "purpose", "pattern": pattern, "tags": [tag],
                    "account_ids": [giro], "apply": "uncategorized" }),
        );
        let tagged = |id: i64| {
            booking(&v, id)["tags"]
                .as_array()
                .unwrap()
                .contains(&json!(tag))
        };
        assert!(!tagged(ids[0]), "{pattern:?} reads the masked number");
        assert!(tagged(ids[n + 1]), "{pattern:?} is in its own text");
    }
}

/// Whether a keyword rule with this pattern matches a purpose, through the rule engine.
fn keyword_hits(pattern: &str) -> impl Fn(&str) -> bool + use<> {
    let rule = CompiledRule::compile(Rule {
        id: 0,
        name: "Test".into(),
        category_id: 1,
        field: RuleField::Purpose,
        match_kind: MatchKind::Keyword,
        pattern: pattern.into(),
        case_sensitive: false,
        min_amount_cents: None,
        max_amount_cents: None,
        account_ids: Vec::new(),
        priority: 0,
        enabled: true,
        match_count: 0,
        tag_ids: Vec::new(),
    })
    .unwrap();
    move |text| {
        rule.matches(&RuleInput {
            id: 0,
            account_id: 1,
            amount_cents: 0,
            counterparty: "",
            counterparty_iban: "",
            purpose: text,
            booking_text: "",
            note: "",
            currency: "EUR",
            account_iban: "",
        })
    }
}

/// The check judges the words the engine matches. Should the engine ever split a
/// pattern where the check does not, a word that is only a separator would pass
/// behind that character (`Qq;-`) and match between two digits.
#[test]
fn the_engine_splits_a_keyword_pattern_nowhere_the_check_does_not() {
    // every character below U+3100 and of the compatibility forms (small and
    // fullwidth punctuation), a sample of the rest
    let chars = (0..=char::MAX as u32)
        .filter(|u| *u < 0x3100 || (0xFE00..0x1_0000).contains(u) || u % 37 == 0)
        .filter_map(char::from_u32)
        .filter(|c| !c.is_numeric());
    let (mut words, mut split_at) = (Vec::new(), Vec::new());
    for c in chars {
        let word = format!("Qq{c}-");
        if spares_masked_numbers(&word) {
            words.push(word);
        } else {
            split_at.push(c);
        }
    }
    // control: the walk came past the separators, where the check sees the word `-`
    assert!(
        split_at.contains(&'|') && split_at.contains(&','),
        "{split_at:?}"
    );
    // many words per rule: a compiled rule per character takes ten seconds
    for chunk in words.chunks(200) {
        let pattern = chunk.join("|");
        assert!(spares_masked_numbers(&pattern));
        if keyword_hits(&pattern)("1-2") {
            let word = chunk.iter().find(|word| keyword_hits(word)("1-2"));
            panic!("the engine splits {word:?} where the check does not");
        }
    }
}

/// What the pattern check rests on: a keyword it accepts tells a text with a
/// masked number from no other text that reads the same to the client. Every
/// substring of the raw text is tried as a pattern, alone and with a second
/// keyword before and after it, through the rule engine.
#[test]
fn an_accepted_keyword_never_matches_through_a_masked_number() {
    let masked = ShareScope::default();
    assert!(!masked.share_account_numbers);
    // (raw text, as the client reads it, a refused pattern that would tell them apart)
    let texts = [
        ("Vertrag 12345678 Rate", "Vertrag [number] Rate", "g 1"),
        ("Kto 1234 5678 90 alt", "Kto [number] alt", "4 5"),
        ("Karte 4111-1111-1111 neu", "Karte [number] neu", "-"),
        ("Az 12/345/678 Mahnung", "Az [number] Mahnung", "/"),
        ("Kd 123.456.789 Abschlag", "Kd [number] Abschlag", "."),
        (
            "Nr 12\u{a0}345\u{a0}678 Beleg",
            "Nr [number] Beleg",
            "2\u{a0}3",
        ),
        (
            "Nr 12\u{202f}345\u{202f}678 Beleg",
            "Nr [number] Beleg",
            "345",
        ),
        ("Tab 123\t456 Ende", "Tab [number] Ende", "3\t4"),
        (
            "Nr 12345678 am 15.11.2026",
            "Nr [number] am 15.11.2026",
            "r 1234",
        ),
        (
            "Nr 12345678 am 2026-11-15",
            "Nr [number] am 2026-11-15",
            "678",
        ),
        ("Kto ١٢٣٤٥٦٧٨ Miete", "Kto [number] Miete", "o ١"),
        ("Kto １２３４５６７８ Miete", "Kto [number] Miete", "８ M"),
        ("Ref 12-٣٤/５６.78 A|B,C", "Ref [number] A|B,C", "/"),
    ];
    for (raw, shown, probe) in texts {
        assert_eq!(shared_text(&masked, true, raw).as_deref(), Some(shown));
        let starts: Vec<usize> = raw
            .char_indices()
            .map(|(i, _)| i)
            .chain([raw.len()])
            .collect();
        let (mut accepted, mut refused_probes) = (0, Vec::new());
        for (n, from) in starts.iter().enumerate() {
            for to in &starts[n + 1..] {
                let part = &raw[*from..*to];
                // `Qqq` is in no text
                for pattern in [part.into(), format!("Qqq|{part}"), format!("{part}\nQqq")] {
                    let hits = keyword_hits(&pattern);
                    let only_raw = hits(raw) && !hits(shown);
                    if spares_masked_numbers(&pattern) {
                        assert!(!only_raw, "{pattern:?} reads the number in {raw:?}");
                        accepted += usize::from(hits(raw));
                    } else if only_raw {
                        refused_probes.push(pattern);
                    }
                }
            }
        }
        // control: the walk came past both kinds, accepted keywords that are in
        // the text and a refused one that reads the number
        assert!(accepted >= 10, "{raw:?}: {accepted}");
        assert!(
            refused_probes.iter().any(|p| p == probe),
            "{raw:?}: {probe:?}"
        );
    }

    // The mask's digits (`\d` of the regex crate) are all numeric for the check:
    // behind a letter, so that the digit alone decides (a lone digit is refused
    // already for having no letter).
    let all: String = (0..=char::MAX as u32).filter_map(char::from_u32).collect();
    let digits = regex::Regex::new(r"\d").unwrap();
    assert!(digits.find_iter(&all).count() > 600);
    assert!(spares_masked_numbers("Q"));
    for digit in digits.find_iter(&all) {
        assert!(
            !spares_masked_numbers(&format!("Q{}", digit.as_str())),
            "{:?}",
            digit.as_str()
        );
    }
}
