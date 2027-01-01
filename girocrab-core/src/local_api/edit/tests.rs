use super::super::*;
use crate::test_support::TempDir;
use std::sync::Arc;

fn demo() -> (TempDir, Arc<Vault>) {
    let dir = TempDir::new("local-api-edit");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    v.seed_demo_data().unwrap();
    (dir, v)
}

fn account_id(v: &Vault, name: &str) -> i64 {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == name)
        .unwrap()
        .id
}

/// Shares `accounts`, with edits allowed when `edits`.
fn share(v: &Vault, accounts: &[i64], edits: bool) {
    v.set_local_api_scope(ShareScope {
        enabled: true,
        account_ids: accounts.to_vec(),
        allow_edits: edits,
        ..Default::default()
    })
    .unwrap();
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
        .unwrap()
        .to_string()
}

/// The booking as the API reads it.
fn booking(v: &Vault, id: i64) -> Value {
    let mut params = json!({ "limit": 500 });
    loop {
        let page = ok(v, "transactions", params.clone());
        if let Some(b) = page["transactions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == id)
        {
            return b.clone();
        }
        params["cursor"] = page["next_cursor"].clone();
        assert!(!params["cursor"].is_null(), "booking {id} not served");
    }
}

/// `params` for `set_splits`, based on the split as it is now.
fn on_current(v: &Vault, mut params: Value) -> Value {
    let id = params["transaction_id"].as_i64().unwrap();
    if let Some(state) = booking(v, id).get("split_state") {
        params["expected_split_state"] = state.clone();
    }
    params
}

/// Two bookings of `account` without category, and a category id.
fn uncategorized(v: &Vault, account: i64) -> (i64, i64, i64) {
    let page = ok(
        v,
        "transactions",
        json!({ "account_ids": [account], "uncategorized_only": true }),
    );
    // without tags: the demo tags some uncategorized bookings by counterparty (e.g. an insurer),
    // and the tag tests start from a booking that carries none
    let ids: Vec<i64> = page["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["tags"].as_array().is_some_and(|t| t.is_empty()))
        .map(|b| b["id"].as_i64().unwrap())
        .take(2)
        .collect();
    assert_eq!(ids.len(), 2, "the demo has uncategorized bookings");
    let cats = ok(v, "categories", Value::Null);
    let cat = cats.as_array().unwrap()[0]["id"].as_i64().unwrap();
    (ids[0], ids[1], cat)
}

fn statuses(result: &Value) -> Vec<String> {
    result["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["status"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn edits_need_their_own_switch() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    share(&v, &[giro], false);
    let (id, _, cat) = uncategorized(&v, giro);
    assert_eq!(ok(&v, "info", Value::Null)["allows_edits"], false);
    let set = json!({ "transaction_ids": [id], "category_id": cat });
    assert_eq!(err_code(&v, "set_category", set.clone()), "read_only");
    let tag = json!({ "transaction_ids": [id], "add": ["Dienstreise"] });
    assert_eq!(err_code(&v, "set_tags", tag), "read_only");
    // reading the tags is no edit
    assert!(ok(&v, "tags", Value::Null).is_array());
    share(&v, &[giro], true);
    assert_eq!(ok(&v, "info", Value::Null)["allows_edits"], true);
    assert_eq!(statuses(&ok(&v, "set_category", set)), ["changed"]);
}

#[test]
fn an_api_category_counts_as_manual_and_outlasts_the_rules() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    share(&v, &[giro], true);
    let (id, _, cat) = uncategorized(&v, giro);
    assert_eq!(booking(&v, id)["category_source"], "none");
    let r = ok(
        &v,
        "set_category",
        json!({ "transaction_ids": [id], "category_id": cat }),
    );
    assert_eq!(r["category_id"], cat);
    assert!(!r["category_path"].as_str().unwrap().is_empty());
    assert_eq!(r["results"][0]["previous_source"], "none");
    v.apply_rules(false).unwrap();
    let b = booking(&v, id);
    assert_eq!(b["category_id"], cat);
    assert_eq!(b["category_source"], "manual");
    // the same again writes nothing
    let again = ok(
        &v,
        "set_category",
        json!({ "transaction_ids": [id], "category_id": cat }),
    );
    assert_eq!(statuses(&again), ["unchanged"]);
}

#[test]
fn manual_categories_stay_unless_overwritten_rule_ones_are_replaced() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    share(&v, &[giro], true);
    let cats: Vec<i64> = ok(&v, "categories", Value::Null)
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_i64().unwrap())
        .collect();
    let (manual, _, _) = uncategorized(&v, giro);
    v.set_transaction_category(manual, Some(cats[0])).unwrap();
    let ruled = ok(
        &v,
        "transactions",
        json!({ "account_ids": [giro], "limit": 500 }),
    )["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["category_source"] == "rule")
        .expect("the demo has rule-categorised bookings")
        .clone();
    let ruled_id = ruled["id"].as_i64().unwrap();
    let target = *cats
        .iter()
        .find(|c| Some(**c) != ruled["category_id"].as_i64() && **c != cats[0])
        .unwrap();
    let r = ok(
        &v,
        "set_category",
        json!({ "transaction_ids": [manual, ruled_id], "category_id": target }),
    );
    assert_eq!(statuses(&r), ["skipped_manual", "changed"]);
    assert_eq!(r["results"][0]["previous_source"], "manual");
    assert_eq!(r["results"][1]["previous_source"], "rule");
    assert_eq!(booking(&v, manual)["category_id"], cats[0]);
    assert_eq!(booking(&v, ruled_id)["category_source"], "manual");
    let forced = ok(
        &v,
        "set_category",
        json!({ "transaction_ids": [manual], "category_id": target, "overwrite_manual": true }),
    );
    assert_eq!(statuses(&forced), ["changed"]);
    assert_eq!(booking(&v, manual)["category_id"], target);
    // removing a manual category needs the override too
    let clear = json!({ "transaction_ids": [manual], "category_id": null });
    assert_eq!(statuses(&ok(&v, "set_category", clear)), ["skipped_manual"]);
    let clear = json!({ "transaction_ids": [manual], "overwrite_manual": true });
    assert_eq!(statuses(&ok(&v, "set_category", clear)), ["changed"]);
    assert_eq!(booking(&v, manual)["category_source"], "none");
}

#[test]
fn only_bookings_of_shared_accounts_and_valid_requests() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    let other = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id != giro)
        .unwrap()
        .id;
    share(&v, &[other], true);
    let (hidden, _, cat) = {
        share(&v, &[giro], true);
        uncategorized(&v, giro)
    };
    share(&v, &[other], true);
    let r = ok(
        &v,
        "set_category",
        json!({ "transaction_ids": [hidden, 99_999_999], "category_id": cat }),
    );
    assert_eq!(statuses(&r), ["not_found", "not_found"]);
    assert!(r["results"][0].get("previous_source").is_none());
    let r = ok(
        &v,
        "set_tags",
        json!({ "transaction_ids": [hidden], "add": ["Probe"] }),
    );
    assert_eq!(statuses(&r), ["not_found"]);
    // nothing written on the unshared account
    share(&v, &[giro], true);
    assert_eq!(booking(&v, hidden)["category_source"], "none");
    assert_eq!(booking(&v, hidden)["tags"], json!([]));
    for params in [
        json!({ "transaction_ids": [], "category_id": cat }),
        json!({ "transaction_ids": (1..=501).collect::<Vec<i64>>(), "category_id": cat }),
        json!({ "transaction_ids": [hidden], "category_id": 99_999_999 }),
        json!({ "transaction_ids": [hidden], "category": cat }),
    ] {
        assert_eq!(err_code(&v, "set_category", params), "invalid_params");
    }
    for params in [
        json!({ "transaction_ids": [hidden] }),
        json!({ "transaction_ids": [hidden], "add": ["   "] }),
    ] {
        assert_eq!(err_code(&v, "set_tags", params), "invalid_params");
    }
}

#[test]
fn tags_are_added_by_name_created_when_missing_and_removed() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    share(&v, &[giro], true);
    let (a, b, _) = uncategorized(&v, giro);
    let r = ok(
        &v,
        "set_tags",
        json!({ "transaction_ids": [a, b, a], "add": ["Dienstreise", "dienstreise "] }),
    );
    assert_eq!(r["created_tags"], json!(["Dienstreise"]));
    assert_eq!(
        statuses(&r),
        ["changed", "changed"],
        "duplicates count once"
    );
    assert_eq!(booking(&v, a)["tags"], json!(["Dienstreise"]));
    let tags = ok(&v, "tags", Value::Null);
    let tag = tags
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Dienstreise")
        .unwrap();
    assert_eq!(tag["booking_count"], 2);
    let r = ok(
        &v,
        "set_tags",
        json!({ "transaction_ids": [a], "add": ["Dienstreise"], "remove": ["unbekannt"] }),
    );
    assert_eq!(r["created_tags"], json!([]));
    assert_eq!(statuses(&r), ["unchanged"]);
    let r = ok(
        &v,
        "set_tags",
        json!({ "transaction_ids": [a], "remove": ["DIENSTREISE"] }),
    );
    assert_eq!(statuses(&r), ["changed"]);
    assert_eq!(booking(&v, a)["tags"], json!([]));
    assert_eq!(booking(&v, b)["tags"], json!(["Dienstreise"]));
}

/// #2773: the tags of a split booking belong to its parts; `set_tags` reports `split`
/// and the parts list their own tags.
#[test]
fn a_split_booking_keeps_its_parts_tags() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    share(&v, &[giro], true);
    let (a, b, _) = uncategorized(&v, giro);
    let amount = booking(&v, a)["amount_cents"].as_i64().unwrap();
    let part = |amount_cents| crate::models::TransactionSplitInput {
        uuid: None,
        category_id: None,
        amount_cents,
        note: String::new(),
    };
    v.set_transaction_splits(a, vec![part(amount / 2), part(amount - amount / 2)])
        .unwrap();
    let r = ok(
        &v,
        "set_tags",
        json!({ "transaction_ids": [a, b], "add": ["Dienstreise"] }),
    );
    assert_eq!(statuses(&r), ["split", "changed"]);
    let split = booking(&v, a);
    assert_eq!(split["tags"], json!([]));
    assert_eq!(split["parts"][0]["tags"], json!([]));

    let uuid = v.list_transaction_splits(a).unwrap()[0].uuid.clone();
    let tag = v
        .list_tags()
        .unwrap()
        .into_iter()
        .find(|t| t.name == "Dienstreise")
        .unwrap();
    v.set_part_tags(a, uuid, vec![tag.id]).unwrap();
    let split = booking(&v, a);
    assert_eq!(split["tags"], json!(["Dienstreise"]));
    assert_eq!(split["parts"][0]["tags"], json!(["Dienstreise"]));
    assert_eq!(split["parts"][1]["tags"], json!([]));
}

#[test]
fn tag_counts_stay_within_the_shared_accounts() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    let other = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id != giro)
        .unwrap()
        .id;
    share(&v, &[other], true);
    let (hidden, _, _) = {
        share(&v, &[giro], true);
        uncategorized(&v, giro)
    };
    ok(
        &v,
        "set_tags",
        json!({ "transaction_ids": [hidden], "add": ["Nur Giro"] }),
    );
    let count = |v: &Vault| {
        ok(v, "tags", Value::Null)
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Nur Giro")
            .unwrap()["booking_count"]
            .clone()
    };
    assert_eq!(count(&v), 1);
    // The giro account is no longer shared: the name stays, its use does not show.
    share(&v, &[other], false);
    assert_eq!(count(&v), 0);
    share(&v, &[], false);
    assert_eq!(count(&v), 0);
}

#[test]
fn the_same_category_from_a_rule_becomes_the_users_own() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    share(&v, &[giro], true);
    let ruled = ok(
        &v,
        "transactions",
        json!({ "account_ids": [giro], "limit": 500 }),
    )["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["category_source"] == "rule")
        .expect("the demo has rule-categorised bookings")
        .clone();
    let r = ok(
        &v,
        "set_category",
        json!({ "transaction_ids": [ruled["id"]], "category_id": ruled["category_id"] }),
    );
    assert_eq!(statuses(&r), ["changed"]);
    assert_eq!(r["results"][0]["previous_source"], "rule");
    let b = booking(&v, ruled["id"].as_i64().unwrap());
    assert_eq!(b["category_id"], ruled["category_id"]);
    assert_eq!(b["category_source"], "manual");
    // now it is the user's: the same request again writes nothing
    let r = ok(
        &v,
        "set_category",
        json!({ "transaction_ids": [ruled["id"]], "category_id": ruled["category_id"] }),
    );
    assert_eq!(statuses(&r), ["unchanged"]);
}

#[test]
fn a_tag_cannot_be_added_and_removed_at_once() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    share(&v, &[giro], true);
    let (id, _, _) = uncategorized(&v, giro);
    let both = json!({ "transaction_ids": [id], "add": ["Probe"], "remove": [" probe "] });
    assert_eq!(err_code(&v, "set_tags", both), "invalid_params");
    assert_eq!(booking(&v, id)["tags"], json!([]));
}

/// #2770: `set_splits` replaces or removes split parts, returns the booking in `transactions`
/// format with `uuid` and `note`, inherits the booking's category and tags, and respects
/// `allow_edits` and `share_notes`.
#[test]
fn set_splits_creates_updates_and_removes_parts() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    let cats = v.list_categories(None, None).unwrap();
    let cat1 = cats[0].id;
    let cat2 = cats[1].id;
    share(&v, &[giro], false);

    // Pick a non-split, non-pending booking with a non-zero amount we can split in two.
    let target = ok(
        &v,
        "transactions",
        json!({ "account_ids": [giro], "limit": 500 }),
    )["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| {
            b["flow"] != "split"
                && b["pending"] == false
                && b["amount_cents"].as_i64().unwrap().abs() >= 2
        })
        .expect("demo has a splittable booking")
        .clone();
    let id = target["id"].as_i64().unwrap();
    let amount = target["amount_cents"].as_i64().unwrap();
    let a = amount / 2;
    let b = amount - a;

    // `allow_edits` alone (without `allow_split_edits`) refuses `set_splits` (#2886).
    share(&v, &[giro], true);
    assert_eq!(ok(&v, "info", Value::Null)["allows_split_edits"], false);
    assert_eq!(
        err_code(
            &v,
            "set_splits",
            json!({
                "transaction_id": id,
                "parts": [
                    { "amount_cents": a, "category_id": cat1 },
                    { "amount_cents": b, "category_id": cat2 }
                ]
            }),
        ),
        "read_only"
    );

    // Give the booking a manual category + tag first, then enable `allow_split_edits`.
    ok(
        &v,
        "set_category",
        json!({ "transaction_ids": [id], "category_id": cat1, "overwrite_manual": true }),
    );
    ok(
        &v,
        "set_tags",
        json!({ "transaction_ids": [id], "add": ["Urlaub"] }),
    );
    let scope = v.local_api_scope().unwrap();
    v.set_local_api_scope(ShareScope {
        allow_split_edits: true,
        ..scope
    })
    .unwrap();
    assert_eq!(ok(&v, "info", Value::Null)["allows_split_edits"], true);

    // Splitting a manually categorized booking requires `overwrite_manual: true`.
    assert_eq!(
        err_code(
            &v,
            "set_splits",
            json!({
                "transaction_id": id,
                "parts": [
                    { "amount_cents": a },
                    { "amount_cents": b, "category_id": null }
                ]
            }),
        ),
        "invalid_params"
    );

    // With `overwrite_manual: true`: part 0 omits `category_id` -> inherits `cat1`; part 1 passes
    // explicit `null` -> uncategorized; both inherit the booking's "Urlaub" tag. Part 0 carries
    // a note with an IBAN.
    let split = ok(
        &v,
        "set_splits",
        json!({
            "transaction_id": id,
            "overwrite_manual": true,
            "parts": [
                { "amount_cents": a, "note": "Anteil DE02 1203 0000 0000 2020 51" },
                { "amount_cents": b, "category_id": null, "note": "" }
            ]
        }),
    );
    assert_eq!(split["id"], id);
    assert_eq!(split["flow"], "split");
    assert_eq!(split["category_id"], Value::Null);
    assert_eq!(split["tags"], json!(["Urlaub"]));
    let parts = split["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    let uuid0 = parts[0]["uuid"].as_str().unwrap().to_string();
    let uuid1 = parts[1]["uuid"].as_str().unwrap().to_string();
    assert!(!uuid0.is_empty() && !uuid1.is_empty() && uuid0 != uuid1);
    assert_eq!(parts[0]["amount_cents"], a);
    assert_eq!(parts[0]["category_id"], cat1);
    assert_eq!(parts[0]["tags"], json!(["Urlaub"]));
    assert!(parts[0].get("note").is_none(), "notes are not shared yet");
    assert_eq!(parts[1]["amount_cents"], b);
    assert_eq!(parts[1]["category_id"], Value::Null);
    assert_eq!(parts[1]["tags"], json!(["Urlaub"]));
    assert!(parts[1].get("note").is_none());

    // Retaining `uuid0` while omitting `note` (with `share_notes` off) preserves the withheld note!
    ok(
        &v,
        "set_splits",
        on_current(
            &v,
            json!({
                "transaction_id": id,
                "parts": [
                    { "uuid": uuid0, "amount_cents": a, "category_id": cat1 },
                    { "uuid": uuid1, "amount_cents": b, "category_id": null }
                ]
            }),
        ),
    );

    // Turn on `share_notes` (without `share_account_numbers`): IBANs are masked, withheld note
    // survived the round-trip, empty note stays absent.
    let scope = v.local_api_scope().unwrap();
    v.set_local_api_scope(ShareScope {
        share_notes: true,
        ..scope
    })
    .unwrap();
    let read_back = booking(&v, id);
    assert_eq!(read_back["parts"][0]["uuid"], uuid0);
    assert_eq!(read_back["parts"][0]["note"], "Anteil [IBAN]");
    assert!(read_back["parts"][1].get("note").is_none());

    // Echoing back the masked note on a retained `uuid` preserves the unmasked stored IBAN.
    ok(
        &v,
        "set_splits",
        on_current(
            &v,
            json!({
                "transaction_id": id,
                "parts": [
                    { "uuid": uuid0, "amount_cents": a, "category_id": cat1, "note": "Anteil [IBAN]" },
                    { "uuid": uuid1, "amount_cents": b, "category_id": null }
                ]
            }),
        ),
    );

    // With `share_account_numbers` enabled too, the original unmasked IBAN is still intact.
    let scope = v.local_api_scope().unwrap();
    v.set_local_api_scope(ShareScope {
        share_account_numbers: true,
        ..scope
    })
    .unwrap();
    assert_eq!(
        booking(&v, id)["parts"][0]["note"],
        "Anteil DE02 1203 0000 0000 2020 51"
    );

    // Explicit `"note": null` clears a retained part's note.
    let cleared = ok(
        &v,
        "set_splits",
        on_current(
            &v,
            json!({
                "transaction_id": id,
                "parts": [
                    { "uuid": uuid0, "amount_cents": a, "category_id": cat1, "note": null },
                    { "uuid": uuid1, "amount_cents": b, "category_id": null }
                ]
            }),
        ),
    );
    assert!(cleared["parts"][0].get("note").is_none());

    // Updating by passing `uuid0` keeps its identity and part tag; omitting `uuid` creates a new
    // part; omitting `category_id` on an already-split booking leaves the part uncategorized.
    let updated = ok(
        &v,
        "set_splits",
        on_current(
            &v,
            json!({
                "transaction_id": id,
                "parts": [
                    { "uuid": uuid0, "amount_cents": a, "category_id": cat2, "note": "Wocheneinkauf" },
                    { "amount_cents": b, "note": "Putzmittel" }
                ]
            }),
        ),
    );
    assert_eq!(updated["parts"][0]["uuid"], uuid0);
    assert_eq!(updated["parts"][0]["category_id"], cat2);
    assert_eq!(updated["parts"][0]["tags"], json!(["Urlaub"]));
    assert_eq!(updated["parts"][0]["note"], "Wocheneinkauf");
    assert_ne!(updated["parts"][1]["uuid"], uuid1);
    assert_eq!(updated["parts"][1]["category_id"], Value::Null);
    assert_eq!(updated["parts"][1]["note"], "Putzmittel");

    // Duplicate `uuid` in the same request is rejected.
    assert_eq!(
        err_code(
            &v,
            "set_splits",
            on_current(
                &v,
                json!({
                    "transaction_id": id,
                    "parts": [
                        { "uuid": uuid0, "amount_cents": a, "category_id": cat2 },
                        { "uuid": uuid0, "amount_cents": b, "category_id": cat1 }
                    ]
                })
            ),
        ),
        "invalid_params"
    );

    // `"parts": []` removes the split and reports `changed == true`.
    let req = json!({
        "v": 1,
        "method": "set_splits",
        "params": { "transaction_id": id, "parts": [] }
    });
    let mut current = req.clone();
    current["params"] = on_current(&v, req["params"].clone());
    let (unsplit, changed) = v.local_api_dispatch(&current.to_string(), false).unwrap();
    assert!(changed);
    assert_ne!(unsplit["flow"], "split");
    assert!(unsplit.get("parts").is_none());

    // `"parts": []` on an already-unsplit booking is a true no-op (`changed == false`, no stamp).
    let before_ms: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT splits_ms FROM transactions WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    let (noop, changed) = v.local_api_dispatch(&req.to_string(), false).unwrap();
    assert!(!changed);
    assert_eq!(noop["id"], id);
    let after_ms: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT splits_ms FROM transactions WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(after_ms, before_ms);
}

#[test]
fn set_splits_validates_params_and_hides_unshared_bookings() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    let other = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id != giro)
        .unwrap()
        .id;
    let cat = v.list_categories(None, None).unwrap()[0].id;
    share(&v, &[other], true);
    let hidden = ok(
        &v,
        "transactions",
        json!({ "account_ids": [other], "limit": 1 }),
    )["transactions"][0]["id"]
        .as_i64()
        .unwrap();

    share(&v, &[giro], true);
    let scope = v.local_api_scope().unwrap();
    v.set_local_api_scope(ShareScope {
        allow_split_edits: true,
        ..scope
    })
    .unwrap();
    let target = ok(
        &v,
        "transactions",
        json!({ "account_ids": [giro], "limit": 500 }),
    )["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| {
            b["flow"] != "split"
                && b["pending"] == false
                && b["category_source"] != "manual"
                && b["amount_cents"].as_i64().unwrap().abs() >= 2
        })
        .expect("demo has a splittable booking")
        .clone();
    let id = target["id"].as_i64().unwrap();
    let amount = target["amount_cents"].as_i64().unwrap();
    let a = amount / 2;
    let b = amount - a;

    // Unknown and unshared ids both return `not_shared` (never leaking existence).
    for bad_id in [999_999_999_i64, hidden] {
        assert_eq!(
            err_code(
                &v,
                "set_splits",
                json!({
                    "transaction_id": bad_id,
                    "parts": [
                        { "amount_cents": a, "category_id": cat },
                        { "amount_cents": b, "category_id": cat }
                    ]
                }),
            ),
            "not_shared"
        );
    }

    // Missing required fields, wrong sum, single part, zero part, unknown category, unknown uuid.
    for bad in [
        json!({ "parts": [] }),
        json!({ "transaction_id": id }),
        json!({
            "transaction_id": id,
            "parts": [
                { "amount_cents": a, "category_id": cat },
                { "amount_cents": b + 1, "category_id": cat }
            ]
        }),
        json!({
            "transaction_id": id,
            "parts": [{ "amount_cents": amount, "category_id": cat }]
        }),
        json!({
            "transaction_id": id,
            "parts": [
                { "amount_cents": amount, "category_id": cat },
                { "amount_cents": 0, "category_id": cat }
            ]
        }),
        json!({
            "transaction_id": id,
            "parts": [
                { "amount_cents": a, "category_id": 999_999 },
                { "amount_cents": b, "category_id": cat }
            ]
        }),
        json!({
            "transaction_id": id,
            "parts": [
                { "uuid": "does-not-exist", "amount_cents": a, "category_id": cat },
                { "amount_cents": b, "category_id": cat }
            ]
        }),
        json!({
            "transaction_id": id,
            "parts": [
                { "amount_cents": a, "category_id": cat, "note": "x".repeat(2001) },
                { "amount_cents": b, "category_id": cat }
            ]
        }),
    ] {
        assert_eq!(err_code(&v, "set_splits", bad), "invalid_params");
    }

    // Pending booking cannot be split.
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET external_id = 'pending-test' WHERE id = ?1",
            [id],
        )
        .unwrap();
    assert_eq!(
        err_code(
            &v,
            "set_splits",
            json!({
                "transaction_id": id,
                "parts": [
                    { "amount_cents": a, "category_id": cat },
                    { "amount_cents": b, "category_id": cat }
                ]
            }),
        ),
        "invalid_params"
    );
}

#[test]
fn explicit_part_tags_require_both_permissions_and_replace_atomically() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    share(&v, &[giro], true);
    let (id, _, _) = uncategorized(&v, giro);
    ok(
        &v,
        "set_tags",
        json!({"transaction_ids":[id], "add":["Reise123"]}),
    );
    let before = booking(&v, id);
    let amount = before["amount_cents"].as_i64().unwrap();
    let mut request = json!({"transaction_id": id, "parts":[
        {"amount_cents": amount/2, "tags":[]},
        {"amount_cents": amount-amount/2, "tags":["reise123","Reise123"]}
    ]});
    let allow = |edits| {
        v.set_local_api_scope(ShareScope {
            enabled: true,
            account_ids: vec![giro],
            allow_split_edits: true,
            allow_edits: edits,
            ..Default::default()
        })
        .unwrap()
    };
    assert_eq!(err_code(&v, "set_splits", request.clone()), "read_only");
    allow(false);
    assert_eq!(err_code(&v, "set_splits", request.clone()), "read_only");
    allow(true);
    // Simulate inconsistent legacy data. Never choose an arbitrary matching tag.
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO tags(uuid, name) VALUES ('first-tag', 'Bus'), ('second-tag', 'BUS')",
            [],
        )
        .unwrap();
    let tags_before = ok(&v, "tags", Value::Null);
    for invalid in [Value::Null, json!(["missing-tag"]), json!(["bus"])] {
        let mut bad = request.clone();
        bad["parts"][1]["tags"] = invalid;
        assert_eq!(err_code(&v, "set_splits", bad), "invalid_params");
        assert_eq!(booking(&v, id), before);
        assert_eq!(ok(&v, "tags", Value::Null), tags_before);
    }
    let split = ok(&v, "set_splits", request.clone());
    assert_eq!(split["parts"][0]["tags"], json!([]));
    assert_eq!(split["parts"][1]["tags"], json!(["Reise123"]));
    for n in 0..2 {
        request["parts"][n]["uuid"] = split["parts"][n]["uuid"].clone();
    }
    request["parts"][1].as_object_mut().unwrap().remove("tags");
    request["parts"].as_array_mut().unwrap().reverse();
    let updated = ok(&v, "set_splits", on_current(&v, request.clone()));
    assert_eq!(updated["parts"][0]["tags"], json!(["Reise123"]));
    request["parts"][0]["tags"] = json!([]);
    ok(&v, "set_splits", on_current(&v, request));
    assert_eq!(booking(&v, id)["tags"], json!([]));
}

/// #4096: a retained part keeps its category when `category_id` is omitted, like its note and
/// tags; `null` still clears it and a new part of a split booking starts without one.
#[test]
fn set_splits_keeps_the_category_of_a_retained_part() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    let cats = v.list_categories(None, None).unwrap();
    let (cat1, cat2) = (cats[0].id, cats[1].id);
    v.set_local_api_scope(ShareScope {
        enabled: true,
        account_ids: vec![giro],
        allow_split_edits: true,
        ..Default::default()
    })
    .unwrap();
    let (id, _, _) = uncategorized(&v, giro);
    let amount = booking(&v, id)["amount_cents"].as_i64().unwrap();
    let set = |parts: Value| {
        let params = on_current(&v, json!({ "transaction_id": id, "parts": parts }));
        ok(&v, "set_splits", params)["parts"].clone()
    };
    let categories = |parts: &Value| -> Vec<Value> {
        let parts = parts.as_array().unwrap();
        parts.iter().map(|p| p["category_id"].clone()).collect()
    };

    let split = set(json!([
        { "amount_cents": 1, "category_id": cat1 },
        { "amount_cents": amount - 1, "category_id": cat2 }
    ]));
    let (first, second) = (&split[0]["uuid"], &split[1]["uuid"]);

    // New amounts in another order: the category follows the uuid, not the position.
    let kept = set(json!([
        { "uuid": second, "amount_cents": amount - 2 },
        { "uuid": first, "amount_cents": 2 }
    ]));
    assert_eq!(categories(&kept), [json!(cat2), json!(cat1)]);

    let changed = set(json!([
        { "uuid": first, "amount_cents": 1, "category_id": null },
        { "uuid": second, "amount_cents": amount - 2 },
        { "amount_cents": 1 }
    ]));
    assert_eq!(
        categories(&changed),
        [Value::Null, json!(cat2), Value::Null]
    );
}

/// #4049: an edit replaces all parts, so it only counts for the split the client has read.
#[test]
fn set_splits_refuses_an_edit_based_on_another_split() {
    let (_d, v) = demo();
    let giro = account_id(&v, "Musterbank Girokonto");
    v.set_local_api_scope(ShareScope {
        enabled: true,
        account_ids: vec![giro],
        allow_split_edits: true,
        ..Default::default()
    })
    .unwrap();
    let (id, _, cat) = uncategorized(&v, giro);
    let amount = booking(&v, id)["amount_cents"].as_i64().unwrap();
    assert!(booking(&v, id).get("split_state").is_none());
    let (a, b) = (amount / 2, amount - amount / 2);
    let edit =
        json!({ "transaction_id": id, "parts": [{ "amount_cents": a }, { "amount_cents": b }] });
    let remove = json!({ "transaction_id": id, "parts": [] });
    let split = ok(&v, "set_splits", edit.clone());
    assert_eq!(split["split_state"], booking(&v, id)["split_state"]);

    // read before the booking was split, or never read
    for blind in [&edit, &remove] {
        assert_eq!(err_code(&v, "set_splits", blind.clone()), "conflict");
    }

    let uuid = |n: usize| split["parts"][n]["uuid"].as_str().unwrap().to_string();
    let tag = v.create_tag("Reise".into(), String::new()).unwrap().id;
    let part =
        |n: usize, amount_cents, note: &str, category_id| crate::models::TransactionSplitInput {
            uuid: Some(uuid(n)),
            category_id,
            amount_cents,
            note: note.into(),
        };
    // each of these happens in the app after the client has read the booking
    let changes: [(&str, Box<dyn Fn()>); 4] = [
        (
            "note, which is not shared",
            Box::new(|| {
                v.set_transaction_splits(
                    id,
                    vec![part(0, a, "Garantie", None), part(1, b, "", None)],
                )
                .unwrap()
            }),
        ),
        (
            // two devices can write different notes with the same stamp; the merge keeps one
            "note at the same stamp",
            Box::new(|| {
                v.db()
                    .unwrap()
                    .execute(
                        "UPDATE transaction_splits SET note = 'Zubehör' WHERE uuid = ?1",
                        [uuid(0)],
                    )
                    .unwrap();
            }),
        ),
        (
            "category",
            Box::new(|| {
                v.set_transaction_splits(
                    id,
                    vec![part(0, a, "Garantie", Some(cat)), part(1, b, "", None)],
                )
                .unwrap()
            }),
        ),
        (
            "tag",
            Box::new(|| v.set_part_tags(id, uuid(0), vec![tag]).unwrap()),
        ),
    ];
    for (what, change) in changes {
        let (edit, remove) = (on_current(&v, edit.clone()), on_current(&v, remove.clone()));
        change();
        let before = (
            booking(&v, id),
            v.list_transaction_splits(id).unwrap()[0].note.clone(),
        );
        for stale in [edit, remove] {
            assert_eq!(err_code(&v, "set_splits", stale), "conflict", "{what}");
        }
        let after = (
            booking(&v, id),
            v.list_transaction_splits(id).unwrap()[0].note.clone(),
        );
        assert_eq!(after, before, "{what}");
    }

    // saving the hidden note again does not confirm it by an unchanged state
    let known = booking(&v, id);
    let mut guess = json!({ "transaction_id": id, "parts": known["parts"] });
    for part in guess["parts"].as_array_mut().unwrap() {
        let part = part.as_object_mut().unwrap();
        part.retain(|k, _| matches!(k.as_str(), "uuid" | "amount_cents" | "category_id"));
    }
    guess["parts"][0]["note"] = json!(v.list_transaction_splits(id).unwrap()[0].note);
    let saved = ok(&v, "set_splits", on_current(&v, guess));
    assert_eq!(saved["parts"], known["parts"]);
    assert_ne!(saved["split_state"], known["split_state"]);

    // a change beside the split does not get in the way
    let remove = on_current(&v, remove);
    v.update_transaction_note(id, "Notiz".into()).unwrap();
    v.set_transaction_checked(id, true).unwrap();
    let unsplit = ok(&v, "set_splits", remove.clone());
    assert!(unsplit.get("split_state").is_none());
    // the split is gone: its state no longer fits
    assert_eq!(err_code(&v, "set_splits", remove), "conflict");
}
