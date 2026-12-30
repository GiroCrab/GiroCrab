use super::*;
const BANK: &str = "00000000-0000-4000-8000-000000000001";
pub(super) fn body(status: &str, reference: &str, amount: &str, merchant: &str) -> String {
    format!(
        r#"{{"transactions":[{{"amount":{amount},"currency":"EUR","transactionDate":"2026-11-12T00:00:00","status":"{status}","reference":"{reference}","uniqueReference":"{reference}","merchantName":"{merchant}"}}]}}"#
    )
}
pub(super) fn setup() -> (Arc<Vault>, i64, crate::test_support::TempDir) {
    let dir = crate::test_support::TempDir::new("advanzia");
    let v = Vault::open(
        dir.join("fake.girocrab").to_string_lossy().into(),
        vec![7; 32],
    )
    .unwrap();
    let id = v
        .add_bank_connection(
            ConnectorKind::Advanzia,
            "Testkarte".into(),
            "fictional-login".into(),
        )
        .unwrap();
    v.advanzia_profile(id).unwrap();
    (v, id, dir)
}
fn sync(v: &Arc<Vault>, id: i64, bodies: Vec<String>, balance: &str) -> CoreResult<SyncSummary> {
    v.clone().import_advanzia_capture(
        id,
        BANK.into(),
        v.advanzia_profile(id)?.profile_id,
        bodies,
        balance.into(),
        None,
    )
}
pub(super) fn rows(v: &Vault) -> Vec<(i64, String, i64, Option<i64>)> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare("SELECT id,external_id,amount_cents,deleted_ms FROM transactions ORDER BY id")
        .unwrap();
    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}
#[test]
fn parser_rejects_schema_status_dates_currency_and_conflicting_ids() {
    for raw in [
        "{}".into(),
        body("SETTLED", "a", "1.00", "TEST SHOP"),
        body("PENDING", "", "1.00", "TEST SHOP"),
        body("APPROVED", "a", "1.001", "TEST SHOP"),
        body("APPROVED", "a", "1.00", "TEST SHOP").replace("EUR", "USD"),
        body("APPROVED", "a", "1.00", "TEST SHOP").replace("2026-11-12", "2026-02-30"),
    ] {
        assert!(parse_captures(&[raw]).is_err());
    }
    assert!(
        parse_captures(&[
            body("APPROVED", "same", "1", "TEST SHOP"),
            body("APPROVED", "same", "2", "TEST SHOP")
        ])
        .is_err()
    );
    assert!(parse_captures(&[]).is_err());
}
#[test]
fn imports_bank_credit_amounts_separately_and_handles_optional_values() {
    let (vault, connection, _dir) = setup();
    let fetch = |amounts| {
        sync(
            &vault,
            connection,
            vec![r#"{"transactions":[]}"#.into()],
            amounts,
        )
    };
    let account = || vault.list_accounts().unwrap().remove(0);

    fetch(r#"{"balance":-1200.23,"creditLimit":5000,"openToBuy":3512.19}"#).unwrap();
    assert_eq!(account().balance_cents, -120_023);
    assert_eq!(account().credit_limit_cents, Some(500_000));
    assert_eq!(account().available_credit_cents, Some(351_219));

    // A cached value without evidence for the exact pair cannot be exported or displayed.
    let id = account().id;
    vault
        .db()
        .unwrap()
        .execute(
            "UPDATE accounts SET available_credit_cents=0 WHERE id=?1",
            [id],
        )
        .unwrap();
    assert_eq!(account().available_credit_cents, None);
    fetch(r#"{"balance":-1200.23,"creditLimit":5000,"openToBuy":0}"#).unwrap();
    assert_eq!(account().available_credit_cents, Some(0));

    fetch(r#"{"balance":-650,"creditLimit":"wrong","openToBuy":0}"#).unwrap();
    assert_eq!(account().balance_cents, -65_000);
    assert_eq!(account().credit_limit_cents, Some(500_000));
    assert_eq!(account().available_credit_cents, None);

    assert!(fetch(r#"{"balance":null,"openToBuy":123}"#).is_err());
    assert_eq!(account().available_credit_cents, None);

    fetch(r#"{"balance":-660,"creditLimit":-1,"openToBuy":1.001}"#).unwrap();
    assert_eq!(account().balance_cents, -66_000);
    assert_eq!(account().credit_limit_cents, Some(500_000));
    assert_eq!(account().available_credit_cents, None);

    fetch(r#"{"balance":-670,"creditLimit":0,"openToBuy":-1.23}"#).unwrap();
    assert_eq!(account().credit_limit_cents, None);
    assert_eq!(account().available_credit_cents, None);

    fetch(r#"{"balance":-670,"creditLimit":5000,"openToBuy":-1.23}"#).unwrap();
    assert_eq!(account().available_credit_cents, Some(-123));

    fetch("-670").unwrap();
    assert_eq!(account().available_credit_cents, None);
}

#[test]
fn saved_card_check_requires_binding_and_the_same_login() {
    let (vault, connection, _dir) = setup();
    assert!(!vault.advanzia_has_saved_card(connection).unwrap());
    sync(
        &vault,
        connection,
        vec![r#"{"transactions":[]}"#.into()],
        "0",
    )
    .unwrap();
    assert!(vault.advanzia_has_saved_card(connection).unwrap());
    vault
        .update_bank_connection(
            connection,
            "Testkarte".into(),
            "another-fictional-login".into(),
        )
        .unwrap();
    assert!(!vault.advanzia_has_saved_card(connection).unwrap());
}

#[test]
fn parser_signed_cents_and_balance_are_strict_and_errors_are_value_free() {
    for (s, n) in [("-1265.23", -126523), ("0", 0), ("49.79", 4979)] {
        assert_eq!(parse_card_amounts(s).unwrap().balance, n);
    }
    for s in [
        "null",
        "true",
        "\"12.34\"",
        "{}",
        "[]",
        "1.001",
        "1000000000",
    ] {
        assert!(parse_card_amounts(s).is_err());
    }
    let e = parse_captures(&[body(
        "APPROVED",
        "secret-reference",
        "{}",
        "PRIVATE MERCHANT",
    )])
    .unwrap_err()
    .to_string();
    assert!(!e.contains("PRIVATE"));
    assert!(!e.contains("secret-reference"));
}
#[test]
fn repeat_import_is_idempotent_and_zero_balance_is_authoritative() {
    let (v, id, _d) = setup();
    let a = body("APPROVED", "demo-post", "-20.98", "TEST SHOP");
    assert_eq!(
        sync(&v, id, vec![a.clone()], "-500")
            .unwrap()
            .transactions_imported,
        1
    );
    assert_eq!(sync(&v, id, vec![a], "0").unwrap().transactions_imported, 0);
    assert_eq!(rows(&v).len(), 1);
    assert_eq!(v.list_accounts().unwrap()[0].balance_cents, 0);
    assert_eq!(
        sync(&v, id, vec![r#"{"transactions":[]}"#.into()], "0")
            .unwrap()
            .accounts_updated,
        1
    );
}
fn current_snapshot(entries: &[&str]) -> String {
    serde_json::json!({
        "transactions": entries.iter().map(|entry| {
            serde_json::from_str::<Value>(entry).unwrap()["transactions"][0].clone()
        }).collect::<Vec<_>>(),
    })
    .to_string()
}

#[test]
fn a_fuel_hold_disappears_when_the_bank_removes_it_even_at_a_different_amount() {
    let (v, id, _d) = setup();
    let hold = body("PENDING", "reserve", "-120", "TEST FUEL");
    let post = body("APPROVED", "purchase", "-30", "TEST FUEL PAYMENT");
    sync(&v, id, vec![current_snapshot(&[&hold, &post])], "-30").unwrap();
    let before = rows(&v);
    assert_eq!(before.len(), 2);
    assert!(before.iter().all(|row| row.3.is_none()));
    let booked = before.iter().find(|row| row.2 == -3000).unwrap().0;
    for _ in 0..2 {
        // An older cached page still has the hold. It supplies posted history only.
        sync(&v, id, vec![hold.clone(), post.clone()], "-30").unwrap();
        assert!(v.advanzia_open_holds(id).unwrap().is_empty());
        let current = rows(&v);
        assert!(
            current
                .iter()
                .find(|row| row.2 == -12000)
                .unwrap()
                .3
                .is_some()
        );
        assert_eq!(
            current.iter().find(|row| row.3.is_none()).unwrap().0,
            booked
        );
    }
}

#[test]
fn current_snapshot_drops_released_holds_without_a_posting_and_is_account_scoped() {
    let (v, id, _d) = setup();
    let other = v
        .add_bank_connection(ConnectorKind::Advanzia, "Other".into(), "other-test".into())
        .unwrap();
    let released = body("PENDING", "release", "-120", "TEST FUEL");
    let kept = body("PENDING", "keep", "-120", "TEST FUEL");
    sync(&v, id, vec![current_snapshot(&[&released, &kept])], "0").unwrap();
    sync(&v, other, vec![released.clone()], "0").unwrap();
    sync(&v, id, vec![kept], "0").unwrap();
    assert_eq!(v.advanzia_open_holds(id).unwrap().len(), 1);
    sync(&v, id, vec![current_snapshot(&[])], "0").unwrap();
    assert!(v.advanzia_open_holds(id).unwrap().is_empty());
    assert_eq!(v.advanzia_open_holds(other).unwrap().len(), 1);
}

#[test]
fn failed_current_snapshot_leaves_existing_bookings_and_holds_untouched() {
    let (v, id, _d) = setup();
    let hold = body("PENDING", "reserve", "-120", "TEST FUEL");
    let post = body("APPROVED", "purchase", "-30", "TEST FUEL");
    sync(&v, id, vec![hold], "0").unwrap();
    let before = rows(&v);
    assert!(sync(&v, id, vec![post.clone(), "{}".into()], "-30").is_err());
    assert!(sync(&v, id, vec![current_snapshot(&[])], "null").is_err());
    assert_eq!(rows(&v), before);
}

#[test]
fn a_hold_reported_again_revives_the_original_row_and_keeps_the_bank_balance() {
    let (v, id, _d) = setup();
    let hold = body("PENDING", "reserve", "-120", "TEST FUEL");
    sync(&v, id, vec![hold.clone()], "-73.18").unwrap();
    let row_id = v.advanzia_open_holds(id).unwrap()[0].id;
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET note='test note' WHERE id=?1",
            [row_id],
        )
        .unwrap();
    sync(&v, id, vec![current_snapshot(&[])], "0").unwrap();
    assert!(v.advanzia_open_holds(id).unwrap().is_empty());
    assert_eq!(v.list_accounts().unwrap()[0].balance_cents, 0);

    sync(&v, id, vec![hold], "-73.18").unwrap();
    assert_eq!(rows(&v).len(), 1);
    assert_eq!(v.advanzia_open_holds(id).unwrap()[0].id, row_id);
    assert_eq!(v.list_accounts().unwrap()[0].balance_cents, -7318);
    let note: String = v
        .db()
        .unwrap()
        .query_row("SELECT note FROM transactions WHERE id=?1", [row_id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(note, "test note");
}

#[test]
fn synchronized_snapshot_reopening_respects_permanent_deletion() {
    let (a, a_id, a_dir) = setup();
    let (b, b_id, b_dir) = setup();
    let a_path = a_dir.join("fake.girocrab").to_string_lossy().into_owned();
    let b_path = b_dir.join("fake.girocrab").to_string_lossy().into_owned();
    let hold = body("PENDING", "reserve", "-120", "TEST FUEL");
    sync(&a, a_id, vec![hold.clone()], "0").unwrap();
    sync(&a, a_id, vec![current_snapshot(&[])], "0").unwrap();
    sync(&b, b_id, vec![current_snapshot(&[])], "0").unwrap();
    b.merge_other_vault(a_path.clone(), vec![7; 32]).unwrap();
    assert!(b.advanzia_open_holds(b_id).unwrap().is_empty());

    sync(&b, b_id, vec![hold.clone()], "0").unwrap();
    a.merge_other_vault(b_path.clone(), vec![7; 32]).unwrap();
    assert_eq!(rows(&a).len(), 1);
    let row_id = a.advanzia_open_holds(a_id).unwrap()[0].id;
    a.discard_advanzia_hold(a_id, row_id).unwrap();
    sync(&b, b_id, vec![hold.clone()], "0").unwrap();
    b.merge_other_vault(a_path, vec![7; 32]).unwrap();
    a.merge_other_vault(b_path, vec![7; 32]).unwrap();

    for (vault, connection) in [(&a, a_id), (&b, b_id)] {
        sync(vault, connection, vec![hold.clone()], "0").unwrap();
        assert_eq!(rows(vault).len(), 1);
        assert!(vault.advanzia_open_holds(connection).unwrap().is_empty());
    }
}

#[test]
fn two_vaults_and_two_logins_have_distinct_persistent_namespaces() {
    let (a, id, _d) = setup();
    let (b, id_b, _e) = setup();
    let p = a.advanzia_profile(id).unwrap();
    assert_eq!(p.profile_id, a.advanzia_profile(id).unwrap().profile_id);
    assert_ne!(p.profile_id, b.advanzia_profile(id_b).unwrap().profile_id);
    let other = a
        .add_bank_connection(
            ConnectorKind::Advanzia,
            "Other".into(),
            "another-fictional-login".into(),
        )
        .unwrap();
    assert_ne!(p.profile_id, a.advanzia_profile(other).unwrap().profile_id);
    sync(
        &a,
        id,
        vec![body("APPROVED", "same", "-1", "TEST SHOP")],
        "-1",
    )
    .unwrap();
    sync(
        &a,
        other,
        vec![body("APPROVED", "same", "-1", "TEST SHOP")],
        "-1",
    )
    .unwrap();
    assert_eq!(rows(&a).len(), 2);
}
#[test]
fn wrong_card_or_invalid_balance_does_not_partially_import() {
    let (v, id, _d) = setup();
    sync(&v, id, vec![body("APPROVED", "a", "-1", "TEST SHOP")], "-1").unwrap();
    assert!(
        v.clone()
            .import_advanzia_capture(
                id,
                "00000000-0000-4000-8000-000000000002".into(),
                v.advanzia_profile(id).unwrap().profile_id,
                vec![body("APPROVED", "b", "-2", "TEST SHOP")],
                "-3".into(),
                None
            )
            .is_err()
    );
    assert!(
        sync(
            &v,
            id,
            vec![body("APPROVED", "b", "-2", "TEST SHOP")],
            "null"
        )
        .is_err()
    );
    assert_eq!(rows(&v).len(), 1);
    assert_eq!(v.list_accounts().unwrap()[0].balance_cents, -100);
}
#[test]
fn explicit_target_is_bound_atomically_and_existing_work_is_kept() {
    let (v, id, _d) = setup();
    let target = {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO account_groups(name) VALUES ('Invented cards')",
            [],
        )
        .unwrap();
        db.execute("INSERT INTO accounts(group_id,name,kind,currency,external_ref) VALUES ((SELECT id FROM account_groups LIMIT 1),'Invented imported card','credit_card','EUR','imported-test')",[]).unwrap();
        db.last_insert_rowid()
    };
    v.clone()
        .import_advanzia_capture(
            id,
            BANK.into(),
            v.advanzia_profile(id).unwrap().profile_id,
            vec![body("APPROVED", "p", "-1", "TEST SHOP")],
            "-1".into(),
            Some(target),
        )
        .unwrap();
    let a = v.list_accounts().unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].id, target);
    assert_eq!(a[0].name, "Invented imported card");
    let (_, state) = connection(&v.db().unwrap(), id).unwrap();
    assert!(state.target_account_id.is_none());
    assert!(state.import_aliases.is_empty());
    assert!(
        v.clone()
            .import_advanzia_capture(
                id,
                BANK.into(),
                v.advanzia_profile(id).unwrap().profile_id,
                vec![body("APPROVED", "q", "-2", "TEST SHOP")],
                "-2".into(),
                Some(target)
            )
            .is_err()
    );
    assert_eq!(rows(&v).len(), 1);
}
#[test]
fn discard_is_explicit_scoped_and_tombstoned() {
    let (v, id, _d) = setup();
    let p = body("PENDING", "hold", "-1", "TEST SHOP");
    sync(&v, id, vec![p.clone()], "0").unwrap();
    let hold = v.advanzia_open_holds(id).unwrap()[0].id;
    let other = v
        .add_bank_connection(ConnectorKind::Advanzia, "Other".into(), "other-test".into())
        .unwrap();
    assert!(v.discard_advanzia_hold(other, hold).is_err());
    v.discard_advanzia_hold(id, hold).unwrap();
    sync(&v, id, vec![p], "0").unwrap();
    assert!(v.advanzia_open_holds(id).unwrap().is_empty());
}
#[tokio::test]
async fn adapter_never_logs_in_or_fetches_without_browser() {
    let (v, id, _d) = setup();
    let s = v.begin_sync(id, "".into(), false).unwrap();
    assert!(matches!(
        s.start().await,
        Err(CoreError::BrowserLoginRequired { .. })
    ));
    assert!(
        super::super::bank_catalog()
            .iter()
            .any(|b| b.kind == ConnectorKind::Advanzia)
    );
    assert_eq!(
        ConnectorKind::from_str("advanzia"),
        Some(ConnectorKind::Advanzia)
    );
}

#[test]
fn changing_login_rotates_profile_and_rejects_the_previous_session() {
    let (v, id, _d) = setup();
    let old = v.advanzia_profile(id).unwrap().profile_id;
    v.update_bank_connection(id, "Testkarte".into(), "changed-fictional-login".into())
        .unwrap();
    let new = v.advanzia_profile(id).unwrap().profile_id;
    assert_ne!(old, new);
    assert!(
        v.clone()
            .import_advanzia_capture(
                id,
                BANK.into(),
                old,
                vec![body("APPROVED", "p", "-1", "TEST SHOP")],
                "-1".into(),
                None
            )
            .is_err()
    );
    assert!(rows(&v).is_empty());
}
#[test]
fn archived_account_is_not_changed_by_a_fetch() {
    let (v, id, _d) = setup();
    sync(
        &v,
        id,
        vec![body("APPROVED", "p1", "-10", "TEST SHOP")],
        "-10",
    )
    .unwrap();
    v.db()
        .unwrap()
        .execute("UPDATE accounts SET archived_unix=1", [])
        .unwrap();
    sync(
        &v,
        id,
        vec![body("APPROVED", "p2", "-20", "TEST SHOP")],
        "-30",
    )
    .unwrap();
    assert_eq!(rows(&v).len(), 1);
    assert_eq!(v.list_accounts().unwrap()[0].balance_cents, -1000);
}

#[test]
fn authentication_method_is_persisted_per_connection_and_survives_import() {
    let (v, id, _d) = setup();
    let other = v
        .add_bank_connection(ConnectorKind::Advanzia, "Other".into(), "other-test".into())
        .unwrap();
    assert_eq!(v.advanzia_profile(id).unwrap().auth_method, "sms");
    v.set_advanzia_auth_method(id, "app".into()).unwrap();
    sync(
        &v,
        id,
        vec![body("APPROVED", "test", "-1", "TEST SHOP")],
        "-1",
    )
    .unwrap();
    assert_eq!(v.advanzia_profile(id).unwrap().auth_method, "app");
    assert_eq!(v.advanzia_profile(other).unwrap().auth_method, "sms");
    assert!(v.set_advanzia_auth_method(id, "untrusted".into()).is_err());
    assert_eq!(v.advanzia_profile(id).unwrap().auth_method, "app");
}

#[test]
fn bank_picker_finds_every_supported_portal_without_claiming_free_accounts() {
    for query in [
        "Advanzia",
        "mein.advanzia.com",
        "Gebührenfrei",
        "Gebuehrenfrei",
        "mein.gebuhrenfrei.com",
    ] {
        assert!(
            super::super::bank_directory::search(query, vec![], 10)
                .iter()
                .any(|bank| bank.connector == Some(ConnectorKind::Advanzia))
        );
    }
    assert!(
        !super::super::bank_directory::search("Gebührenfreies Girokonto", vec![], 10)
            .iter()
            .any(|bank| bank.connector == Some(ConnectorKind::Advanzia))
    );
}

/// The app keeps a browser data store and, if asked, the password under the profile
/// of a login. A deleted login lists it for removal, as other portal logins do.
#[test]
fn deleted_login_lists_its_profile_for_removal() {
    let (v, id, _dir) = setup();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    let listed = |v: &Vault| {
        v.get_setting(crate::vault::accounts::PORTAL_STORES_REMOVED.into())
            .unwrap()
            .unwrap_or_default()
    };
    assert!(!listed(&v).contains(&profile));
    v.delete_bank_connection(id).unwrap();
    assert!(listed(&v).lines().any(|l| l == profile));
}

/// Restoring a login brings its profile back into use: the app must no longer remove
/// what belongs to it, while entries of other logins stay.
#[test]
fn a_restored_login_keeps_its_profile() {
    let (v, id, dir) = setup();
    let key = || crate::vault::accounts::PORTAL_STORES_REMOVED.to_string();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    let backup = dir.path().join("a.bak").to_string_lossy().to_string();
    v.write_backup(backup.clone(), "password-123".into())
        .unwrap();
    v.set_setting(key(), "of-another-login".into()).unwrap();
    v.delete_bank_connection(id).unwrap();
    assert!(v.get_setting(key()).unwrap().unwrap().contains(&profile));

    v.restore_backup(backup, "password-123".into()).unwrap();
    assert_eq!(v.advanzia_profile(id).unwrap().profile_id, profile);
    assert_eq!(
        v.get_setting(key()).unwrap().as_deref(),
        Some("of-another-login")
    );
}

/// The same when the login comes back with a merge: a device that restored a backup without
/// it may still have its profile on the list.
#[test]
fn a_login_a_merge_brings_back_keeps_its_profile() {
    let (peer, id, _peer_dir) = setup();
    let profile = peer.advanzia_profile(id).unwrap().profile_id;
    let dir = crate::test_support::TempDir::new("advanzia-merge-back");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let v = Vault::open(path, vec![9; 32]).unwrap();
    let key = || crate::vault::accounts::PORTAL_STORES_REMOVED.to_string();
    v.set_setting(key(), format!("of-another-login\n{profile}"))
        .unwrap();
    v.merge_other_vault(peer.file_path(), vec![7; 32]).unwrap();
    let back = v.list_bank_connections().unwrap()[0].id;
    assert_eq!(v.advanzia_profile(back).unwrap().profile_id, profile);
    assert_eq!(
        v.get_setting(key()).unwrap().as_deref(),
        Some("of-another-login")
    );
}

/// A merge revives the login this device deleted, while its clean-up is still pending or has
/// failed: the state went with the deletion, so the login gets a new profile. The old order
/// stays for the old one and never reaches what the revived login uses.
#[test]
fn a_pending_clean_up_does_not_reach_a_login_a_merge_revives() {
    let (v, id, _dir) = setup();
    let old = v.advanzia_profile(id).unwrap().profile_id;
    v.delete_bank_connection(id).unwrap();
    let (peer, peer_id, _peer_dir) = setup();
    peer.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET created_ms = ?1",
            [crate::dates::now_ms() + 1_000],
        )
        .unwrap();
    let removed = |v: &Vault| {
        v.get_setting(crate::vault::accounts::PORTAL_STORES_REMOVED.into())
            .unwrap()
    };
    for _ in 0..2 {
        // the second time as after a clean-up that failed and runs again
        v.merge_other_vault(peer.file_path(), vec![7; 32]).unwrap();
        let revived = v.advanzia_profile(id).unwrap().profile_id;
        assert_ne!(revived, old);
        assert_ne!(revived, peer.advanzia_profile(peer_id).unwrap().profile_id);
        assert_eq!(removed(&v).as_deref(), Some(old.as_str()));
        assert!(!v.advanzia_password_written(revived).unwrap());
    }
    v.forget_portal_store_removals(vec![old]).unwrap();
    assert_eq!(removed(&v), None);
}

fn stores_to_remove(v: &Vault) -> Vec<String> {
    let listed = v.portal_store_removals().unwrap();
    listed.into_iter().map(|r| r.store_id).collect()
}

/// Another portal or user name gives a login a new profile: what the app keeps under the old one
/// goes, what it keeps under the new one stays.
#[test]
fn a_replaced_profile_is_listed_for_removal() {
    let (v, id, _dir) = setup();
    let first = v.advanzia_profile(id).unwrap().profile_id;
    assert!(stores_to_remove(&v).is_empty());

    v.set_advanzia_portal(id, "tagesgeld".into()).unwrap();
    let second = v.advanzia_profile(id).unwrap().profile_id;
    assert_eq!(stores_to_remove(&v), std::slice::from_ref(&first));

    v.update_bank_connection(id, String::new(), "renamed".into())
        .unwrap();
    let third = v.advanzia_profile(id).unwrap().profile_id;
    assert_eq!(stores_to_remove(&v), [first, second]);
    assert!(!v.advanzia_password_written(third.clone()).unwrap());
    // nothing changed since: the profile stays
    assert_eq!(v.advanzia_profile(id).unwrap().profile_id, third);
}

/// The new user name comes from another device.
#[test]
fn a_user_name_changed_by_a_merge_lists_the_old_profile() {
    let (v, id, _dir) = setup();
    let old = v.advanzia_profile(id).unwrap().profile_id;
    let peer_dir = crate::test_support::TempDir::new("advanzia-renaming-peer");
    let path = peer_dir.join("v.db").to_string_lossy().to_string();
    let peer = Vault::open(path, vec![9; 32]).unwrap();
    peer.merge_other_vault(v.file_path(), vec![7; 32]).unwrap();
    let peer_id = peer.list_bank_connections().unwrap()[0].id;
    peer.update_bank_connection(peer_id, String::new(), "renamed".into())
        .unwrap();
    v.merge_other_vault(peer.file_path(), vec![9; 32]).unwrap();
    assert_eq!(v.list_bank_connections().unwrap()[0].login_name, "renamed");
    assert_ne!(v.advanzia_profile(id).unwrap().profile_id, old);
    assert_eq!(stores_to_remove(&v), [old]);
}

/// Another login still keeps its data under the old profile: that stays.
#[test]
fn a_replaced_profile_another_login_uses_is_not_listed() {
    let (v, id, _dir) = setup();
    let other = v
        .add_bank_connection(ConnectorKind::Advanzia, "Zweite".into(), "other".into())
        .unwrap();
    let listed = || {
        // as stored: `portal_store_removals` leaves out what a login uses
        v.get_setting(crate::vault::accounts::PORTAL_STORES_REMOVED.into())
            .unwrap()
    };
    for portal_change in [false, true] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE bank_connections SET state_json =
                    (SELECT state_json FROM bank_connections WHERE id = ?1) WHERE id = ?2",
                [id, other],
            )
            .unwrap();
        if portal_change {
            v.set_advanzia_portal(other, "tagesgeld".into()).unwrap();
        }
        // without it: the copied state belongs to another user name
        let own = v.advanzia_profile(other).unwrap().profile_id;
        assert_ne!(own, v.advanzia_profile(id).unwrap().profile_id);
        assert_eq!(listed(), None, "portal change: {portal_change}");
    }
}

/// A new login has no old profile, whichever portal it starts with.
#[test]
fn the_first_profile_of_a_login_lists_nothing() {
    let (v, _id, _dir) = setup();
    for portal in ["card", "gebuhrenfrei", "tagesgeld"] {
        let id = v
            .add_advanzia_connection(format!("new-{portal}"), portal.into())
            .unwrap();
        v.advanzia_profile(id).unwrap();
        assert!(stores_to_remove(&v).is_empty(), "{portal}");
    }
}

/// The old profile cannot be listed: the login keeps it, and its portal, until it can.
#[test]
fn a_profile_that_cannot_be_listed_is_not_replaced() {
    let (v, id, _dir) = setup();
    let old = v.advanzia_profile(id).unwrap().profile_id;
    let stored = || profile_of(&v.db().unwrap(), id).unwrap();
    let sql = |sql: &str| v.db().unwrap().execute_batch(sql).unwrap();
    sql("CREATE TEMP TRIGGER fail BEFORE INSERT ON main.settings
         WHEN NEW.key = 'web.portal_store.removed' BEGIN SELECT RAISE(ABORT, 'disk'); END");
    assert!(v.set_advanzia_portal(id, "tagesgeld".into()).is_err());
    assert_eq!(stored(), old);
    assert_eq!(v.advanzia_profile(id).unwrap().portal, "card");

    v.update_bank_connection(id, String::new(), "renamed".into())
        .unwrap();
    assert!(v.advanzia_profile(id).is_err());
    assert_eq!(stored(), old);
    assert!(stores_to_remove(&v).is_empty());

    sql("DROP TRIGGER fail");
    assert_ne!(v.advanzia_profile(id).unwrap().profile_id, old);
    assert_eq!(stores_to_remove(&v), [old]);
}

/// Two rows of one login become one: what the app keeps for the removed row goes, unless the
/// row that stays uses the same profile.
#[test]
fn a_folded_duplicate_lists_its_own_profile_only() {
    for shared in [false, true] {
        let (v, keep, _dir) = setup();
        let duplicate = v
            .add_bank_connection(ConnectorKind::Advanzia, "Zweite".into(), "other".into())
            .unwrap();
        let mut profile = v.advanzia_profile(duplicate).unwrap().profile_id;
        if shared {
            v.db()
                .unwrap()
                .execute(
                    "UPDATE bank_connections SET state_json =
                        (SELECT state_json FROM bank_connections WHERE id = ?1) WHERE id = ?2",
                    [keep, duplicate],
                )
                .unwrap();
            profile = String::new();
        }
        let fold = crate::vault::connections::fold_duplicate_connection;
        fold(&v.db().unwrap(), keep, duplicate).unwrap();
        let listed = v
            .get_setting(crate::vault::accounts::PORTAL_STORES_REMOVED.into())
            .unwrap();
        assert_eq!(listed.unwrap_or_default(), profile, "shared: {shared}");
    }
}

/// Two live logins on one profile: deleting one leaves what the other still uses, the last
/// one hands it over.
#[test]
fn a_shared_profile_is_listed_with_its_last_login() {
    let (v, id, _dir) = setup();
    let other = v
        .add_bank_connection(ConnectorKind::Advanzia, "Zweite".into(), "other".into())
        .unwrap();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET state_json =
                (SELECT state_json FROM bank_connections WHERE id = ?1) WHERE id = ?2",
            [id, other],
        )
        .unwrap();
    let key = || crate::vault::accounts::PORTAL_STORES_REMOVED.to_string();
    v.delete_bank_connection(id).unwrap();
    assert_eq!(v.get_setting(key()).unwrap(), None);
    v.delete_bank_connection(other).unwrap();
    assert_eq!(v.get_setting(key()).unwrap(), Some(profile));
}

/// A password written while its login disappeared is listed for removal again, also
/// when the first clean-up is already through. A live login's is not.
#[test]
fn a_password_written_for_a_deleted_login_is_listed_again() {
    let (v, id, _dir) = setup();
    let key = || crate::vault::accounts::PORTAL_STORES_REMOVED.to_string();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    assert!(!v.advanzia_password_written(profile.clone()).unwrap());
    assert_eq!(v.get_setting(key()).unwrap(), None);

    v.delete_bank_connection(id).unwrap();
    v.forget_portal_store_removals(vec![profile.clone()])
        .unwrap();
    assert!(v.advanzia_password_written(profile.clone()).unwrap());
    assert_eq!(
        v.get_setting(key()).unwrap().as_deref(),
        Some(profile.as_str())
    );
}

/// Without a profile there is nothing to remove, and no login that was deleted.
#[test]
fn an_empty_profile_is_never_listed() {
    let (v, _id, _dir) = setup();
    let key = || crate::vault::accounts::PORTAL_STORES_REMOVED.to_string();
    for listed in [None, Some("of-another-login")] {
        v.set_setting(key(), listed.unwrap_or_default().into())
            .unwrap();
        assert!(!v.advanzia_password_written(String::new()).unwrap());
        v.queue_portal_store_removal(String::new()).unwrap();
        assert_eq!(v.get_setting(key()).unwrap().as_deref(), listed);
    }
}

/// The app has removed what a login left behind; before it says so, the login comes back (with
/// a restore, or a merge into a vault that no longer knows it) and is deleted again. The old
/// acknowledgement does not cover the new data, whether or not there is a password.
#[test]
fn an_old_acknowledgement_leaves_a_newer_order() {
    for merged in [false, true] {
        let (peer, id, dir) = setup();
        let profile = peer.advanzia_profile(id).unwrap().profile_id;
        let other = crate::test_support::TempDir::new("advanzia-order");
        let v = if merged {
            Vault::open(other.join("v.db").display().to_string(), vec![9; 32]).unwrap()
        } else {
            peer.clone()
        };
        let backup = dir.path().join("a.bak").display().to_string();
        v.write_backup(backup.clone(), "password-123".into())
            .unwrap();
        if merged {
            v.queue_portal_store_removal(profile.clone()).unwrap();
        } else {
            v.delete_bank_connection(id).unwrap();
        }
        let done = v.portal_store_removals().unwrap();
        assert_eq!(done.len(), 1, "merged: {merged}");

        if merged {
            v.merge_other_vault(peer.file_path(), vec![7; 32]).unwrap();
        } else {
            v.restore_backup(backup, "password-123".into()).unwrap();
        }
        assert_eq!(v.portal_store_removals().unwrap(), []);
        let back = v.list_bank_connections().unwrap()[0].id;
        v.delete_bank_connection(back).unwrap();
        v.queue_portal_store_removal("of-another-login".into())
            .unwrap();
        let newer = v.portal_store_removals().unwrap();
        assert_eq!(newer[0].store_id, profile);

        v.acknowledge_portal_store_removals(done).unwrap();
        assert_eq!(v.portal_store_removals().unwrap(), newer);
        for _ in 0..2 {
            // the second time there is nothing left to take off
            v.acknowledge_portal_store_removals(newer[..1].to_vec())
                .unwrap();
            assert_eq!(v.portal_store_removals().unwrap(), newer[1..]);
        }
    }
}

/// A password written while its profile waits on the list needs a removal of its own.
#[test]
fn a_password_written_meanwhile_outlives_the_acknowledgement() {
    let (v, id, _dir) = setup();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    v.delete_bank_connection(id).unwrap();
    let done = v.portal_store_removals().unwrap();
    assert!(v.advanzia_password_written(profile.clone()).unwrap());
    v.acknowledge_portal_store_removals(done).unwrap();
    assert_eq!(v.portal_store_removals().unwrap()[0].store_id, profile);
}

/// A restore broke off after it brought a login back, before it took it off the list: opening the
/// vault does that, so that the clean-up that follows leaves the login's data alone.
#[test]
fn opening_the_vault_takes_a_live_login_off_the_list() {
    let (v, id, _dir) = setup();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    let path = v.file_path();
    for store in [profile, "of-another-login".into()] {
        v.queue_portal_store_removal(store).unwrap();
    }
    let listed = v.portal_store_removals().unwrap();
    drop(v);
    let v = Vault::open(path, vec![7; 32]).unwrap();
    assert_eq!(v.portal_store_removals().unwrap(), listed);
    let key = crate::vault::accounts::PORTAL_STORES_REMOVED.to_string();
    assert_eq!(
        v.get_setting(key).unwrap().as_deref(),
        Some("of-another-login")
    );
}

/// Taking a live login off the list failed, so it is still on it: the clean-up is not told to
/// remove its data. Once the login is deleted, it is.
#[test]
fn a_live_login_on_the_list_is_not_handed_to_the_clean_up() {
    let (v, id, _dir) = setup();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    for store in [profile.clone(), "of-another-login".into()] {
        v.queue_portal_store_removal(store).unwrap();
    }
    let stores = || -> Vec<String> {
        let listed = v.portal_store_removals().unwrap();
        listed.into_iter().map(|r| r.store_id).collect()
    };
    assert_eq!(stores(), ["of-another-login"]);
    v.delete_bank_connection(id).unwrap();
    assert_eq!(stores(), [profile, "of-another-login".into()]);
}

/// A login of another portal with a key of its own (`advanzia:<portal>`) is a login like any
/// other: its new password stays, and what it kept goes once it is deleted.
#[test]
fn a_portal_with_its_own_key_keeps_and_cleans_its_profile() {
    let (v, id, _dir) = setup();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    let sql = "UPDATE bank_connections SET connector = 'advanzia:gebuhrenfrei' WHERE id = ?1";
    v.db().unwrap().execute(sql, [id]).unwrap();

    assert!(!v.advanzia_password_written(profile.clone()).unwrap());
    assert!(v.portal_store_removals().unwrap().is_empty());
    v.delete_bank_connection(id).unwrap();
    let listed = v.portal_store_removals().unwrap();
    assert!(listed.len() == 1 && listed[0].store_id == profile);
}

/// Entries of an app version without orders are kept, worked off and renewed like others, and
/// a restore leaves the orders of this device alone.
#[test]
fn entries_without_an_order_are_worked_off() {
    let (v, _id, dir) = setup();
    let key = || crate::vault::accounts::PORTAL_STORES_REMOVED.to_string();
    let backup = dir.path().join("a.bak").display().to_string();
    v.write_backup(backup.clone(), "password-123".into())
        .unwrap();
    v.set_setting(key(), "store-a\nstore-b".into()).unwrap();
    let old = v.portal_store_removals().unwrap();
    assert!(old.len() == 2 && old.iter().all(|r| r.order.is_none()));

    v.queue_portal_store_removal("store-a".into()).unwrap();
    let renewed = v.portal_store_removals().unwrap();
    v.restore_backup(backup, "password-123".into()).unwrap();
    assert_eq!(v.portal_store_removals().unwrap(), renewed);
    v.acknowledge_portal_store_removals(old).unwrap();
    assert_eq!(v.portal_store_removals().unwrap(), renewed[..1]);
    assert_eq!(v.get_setting(key()).unwrap().as_deref(), Some("store-a"));
}

/// The database fails halfway through the acknowledgement: every entry stays with its order.
#[test]
fn a_failed_acknowledgement_keeps_every_entry() {
    let (v, _id, _dir) = setup();
    for store in ["store-a", "store-b"] {
        v.queue_portal_store_removal(store.into()).unwrap();
    }
    let listed = v.portal_store_removals().unwrap();
    let sql = |sql: &str| v.db().unwrap().execute_batch(sql).unwrap();
    sql("CREATE TEMP TRIGGER fail BEFORE UPDATE ON main.settings
         WHEN OLD.key = 'web.portal_store.removed' BEGIN SELECT RAISE(ABORT, 'disk'); END");
    let done = listed[..1].to_vec();
    assert!(v.acknowledge_portal_store_removals(done.clone()).is_err());
    assert_eq!(v.portal_store_removals().unwrap(), listed);
    sql("DROP TRIGGER fail");
    v.acknowledge_portal_store_removals(done).unwrap();
    assert_eq!(v.portal_store_removals().unwrap(), listed[1..]);
}

/// A stored state the app cannot read in full still names its profile: a live login keeps what
/// is stored under it, a deleted one hands it to the clean-up, other entries stay listed.
#[test]
fn an_unreadable_state_still_names_its_profile() {
    let (v, id, _dir) = setup();
    let key = || crate::vault::accounts::PORTAL_STORES_REMOVED.to_string();
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    let state = serde_json::json!({ "profile_id": profile, "bank_account_id": 5 }).to_string();
    // of another type than expected, and cut off
    for broken in [&state[..state.len() - 1], &state] {
        v.db()
            .unwrap()
            .execute(
                "UPDATE bank_connections SET state_json = ?1 WHERE id = ?2",
                rusqlite::params![broken, id],
            )
            .unwrap();
        assert!(v.advanzia_profile(id).is_err());
        assert!(!v.advanzia_password_written(profile.clone()).unwrap());
        v.set_setting(key(), format!("of-another-login\n{profile}"))
            .unwrap();
        Vault::keep_stores_in_use(&v.db().unwrap()).unwrap();
        assert_eq!(
            v.get_setting(key()).unwrap().as_deref(),
            Some("of-another-login")
        );
    }
    v.delete_bank_connection(id).unwrap();
    let listed = v.get_setting(key()).unwrap().unwrap();
    assert!(listed.lines().any(|l| l == profile));
}

fn matching_card_body(entries: &[(&str, &str, &str)]) -> String {
    let transactions: Vec<_> = entries
        .iter()
        .map(|(status, reference, purpose)| {
            serde_json::json!({
                "amount": -12.34, "currency": "EUR",
                "transactionDate": "2026-11-12",
                "status": status, "uniqueReference": reference, "reference": reference,
                "merchantName": "FICTIONAL SHOP", "text": purpose
            })
        })
        .collect();
    serde_json::json!({ "transactions": transactions }).to_string()
}

pub(super) fn transaction_edits(v: &Vault, row: i64) -> (Option<i64>, String) {
    v.db()
        .unwrap()
        .query_row(
            "SELECT category_id,note FROM transactions WHERE id=?1",
            [row],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

#[test]
fn advanzia_copies_edits_while_hold_is_open_but_never_to_a_later_duplicate() {
    let (v, id, _dir) = setup();
    let hold = ("PENDING", "hold", "Fictional Order A");
    let booking = ("APPROVED", "booked", "FICTIONAL ORDER A");
    let duplicate = ("APPROVED", "another-booking", hold.2);
    let sync_entries = |entries: &[(&str, &str, &str)]| {
        sync(&v, id, vec![matching_card_body(entries)], "-12.34").unwrap();
    };

    sync_entries(&[hold]);
    let hold_id = rows(&v)[0].0;
    let category = v
        .create_category("Test category".into(), None, "tag".into(), "#000000".into())
        .unwrap();
    v.set_transaction_category(hold_id, Some(category)).unwrap();
    v.update_transaction_note(hold_id, "test note".into())
        .unwrap();
    let rule = v
        .save_rule(crate::models::Rule {
            id: 0,
            name: "Test rule".into(),
            category_id: category,
            field: crate::models::RuleField::Purpose,
            match_kind: crate::models::MatchKind::Keyword,
            pattern: hold.2.into(),
            case_sensitive: true,
            min_amount_cents: None,
            max_amount_cents: None,
            account_ids: vec![],
            priority: 0,
            enabled: true,
            match_count: 0,
            tag_ids: vec![],
        })
        .unwrap();

    sync_entries(&[hold, booking]);
    assert_eq!(v.advanzia_open_holds(id).unwrap().len(), 1);
    let first = rows(&v)[1].0;
    assert_eq!(
        transaction_edits(&v, first),
        (Some(category), "test note".into())
    );
    assert_eq!(transaction_edits(&v, hold_id), (None, "test note".into()));
    let csv = v
        .export_booking_csv(crate::export::BookingCsvRequest {
            filter: crate::models::BookingFilter {
                category_id: Some(category),
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
    assert_eq!(csv.booking_count, 1);
    v.update_transaction_text(first, "Fictional shop".into(), "Edited bank purpose".into())
        .unwrap();
    v.apply_rules(true).unwrap();
    assert_eq!(transaction_edits(&v, hold_id).0, None);
    v.apply_rule(rule, true).unwrap();
    sync_entries(&[hold, booking]);
    assert_eq!(transaction_edits(&v, hold_id), (None, "test note".into()));
    v.delete_rule(rule).unwrap();

    v.update_transaction_note(first, "edited after booking".into())
        .unwrap();
    sync_entries(&[hold, booking, duplicate]);
    let stored = rows(&v);
    assert_eq!(stored.len(), 3);
    assert!(stored.iter().all(|row| row.3.is_none()));
    assert_eq!(
        transaction_edits(&v, first),
        (Some(category), "edited after booking".into())
    );
    assert_eq!(transaction_edits(&v, stored[2].0), (None, String::new()));

    sync_entries(&[booking, duplicate]);
    assert!(v.advanzia_open_holds(id).unwrap().is_empty());
    assert_eq!(transaction_edits(&v, first).1, "edited after booking");
}

#[test]
fn advanzia_does_not_copy_edits_to_ambiguous_or_different_postings() {
    let (v, id, _dir) = setup();
    let hold = ("PENDING", "hold", "FICTIONAL ORDER B");
    sync(&v, id, vec![matching_card_body(&[hold])], "0").unwrap();
    let hold_id = rows(&v)[0].0;
    v.update_transaction_note(hold_id, "test note".into())
        .unwrap();

    let entries = [
        hold,
        ("APPROVED", "first", hold.2),
        ("APPROVED", "second", "Fictional Order B"),
        ("APPROVED", "different", "FICTIONAL ORDER C"),
    ];
    sync(&v, id, vec![matching_card_body(&entries)], "-37.02").unwrap();
    let stored = rows(&v);
    assert_eq!(stored.len(), 4);
    for row in &stored[1..] {
        assert_eq!(transaction_edits(&v, row.0), (None, String::new()));
    }
}

pub(super) const TRANSFER_HOLD: (&str, &str, &str) = ("PENDING", "hold-sync", "Fictional order");
pub(super) const TRANSFER_POST: (&str, &str, &str) = ("APPROVED", "post-sync", "FICTIONAL ORDER");

pub(super) fn sync_matching(v: &Arc<Vault>, id: i64, entries: &[(&str, &str, &str)]) {
    sync(v, id, vec![matching_card_body(entries)], "-12.34").unwrap();
}

pub(super) fn transfer_category(v: &Vault, name: &str) -> i64 {
    v.create_category(name.into(), None, "tag".into(), "#000000".into())
        .unwrap()
}

#[test]
fn advanzia_sync_reconciles_a_newer_source_edit_in_both_merge_orders() {
    for posting_edited in [false, true] {
        for posting_side_first in [false, true] {
            let (a, id, dir) = setup();
            sync_matching(&a, id, &[TRANSFER_HOLD]);
            let hold = rows(&a)[0].0;
            let old = transfer_category(&a, "Old choice");
            let newer = transfer_category(&a, "New choice");
            let posted_choice = transfer_category(&a, "Direct choice");
            a.set_transaction_category(hold, Some(old)).unwrap();

            let snapshot = dir.join("peer.girocrab").to_string_lossy().to_string();
            a.write_snapshot(snapshot.clone()).unwrap();
            let b = Vault::open(snapshot, vec![7; 32]).unwrap();
            a.set_transaction_category(hold, Some(newer)).unwrap();
            sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
            let posting = rows(&b)[1].0;
            if posting_edited {
                b.set_transaction_category(posting, Some(posted_choice))
                    .unwrap();
            }

            let (first, second) = if posting_side_first {
                (&b, &a)
            } else {
                (&a, &b)
            };
            first
                .merge_other_vault(second.file_path(), vec![7; 32])
                .unwrap();
            second
                .merge_other_vault(first.file_path(), vec![7; 32])
                .unwrap();
            for vault in [&a, &b] {
                assert_eq!(
                    transaction_edits(vault, posting).0,
                    Some(if posting_edited { posted_choice } else { newer })
                );
                assert_eq!(
                    transaction_edits(vault, hold).0,
                    posting_edited.then_some(newer)
                );
            }
        }
    }
}

#[test]
fn advanzia_sync_undoes_only_copied_edits_when_two_devices_link_different_postings() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    let category = transfer_category(&a, "Held choice");
    a.set_transaction_category(hold, Some(category)).unwrap();
    a.update_transaction_note(hold, "test note".into()).unwrap();

    let snapshot = dir.join("conflict.girocrab").to_string_lossy().to_string();
    a.write_snapshot(snapshot.clone()).unwrap();
    let b = Vault::open(snapshot, vec![7; 32]).unwrap();
    let second_post = ("APPROVED", "different-post", "FICTIONAL ORDER");
    sync_matching(&a, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    sync_matching(&b, id, &[TRANSFER_HOLD, second_post]);
    let edited = rows(&a)[1].1.clone();
    a.update_transaction_note(rows(&a)[1].0, "direct edit".into())
        .unwrap();

    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
    b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
    for vault in [&a, &b] {
        let bookings = rows(vault);
        assert_eq!(bookings.len(), 3);
        assert_eq!(
            transaction_edits(vault, hold),
            (Some(category), "test note".into())
        );
        for (row, external, _, _) in &bookings[1..] {
            let note = if *external == edited {
                "direct edit"
            } else {
                ""
            };
            assert_eq!(transaction_edits(vault, *row), (None, note.into()));
        }
    }
}

#[test]
fn advanzia_sync_keeps_a_propagated_category_if_the_posting_gets_a_direct_edit() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    let original = transfer_category(&a, "Initial");
    let newer = transfer_category(&a, "Newer");
    let direct = transfer_category(&a, "Direct");
    a.set_transaction_category(hold, Some(original)).unwrap();
    let file = dir.join("peer.girocrab").to_string_lossy().into_owned();
    a.write_snapshot(file.clone()).unwrap();
    let b = Vault::open(file, vec![7; 32]).unwrap();

    sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    let posting = rows(&b)[1].0;
    a.set_transaction_category(hold, Some(newer)).unwrap();
    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
    assert_eq!(transaction_edits(&a, posting).0, Some(newer));
    assert_eq!(transaction_edits(&a, hold).0, None);
    b.set_transaction_category(posting, Some(direct)).unwrap();

    b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
    for replica in [&a, &b] {
        assert_eq!(transaction_edits(replica, posting).0, Some(direct));
        assert_eq!(transaction_edits(replica, hold).0, Some(newer));
    }
}

#[test]
fn advanzia_sync_carries_a_category_after_a_note_only_transfer() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    a.update_transaction_note(hold, "note only".into()).unwrap();
    let category = transfer_category(&a, "Offline choice");
    let file = dir.join("peer.girocrab").to_string_lossy().into_owned();
    a.write_snapshot(file.clone()).unwrap();
    let b = Vault::open(file, vec![7; 32]).unwrap();

    sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    let posting = rows(&b)[1].0;
    a.set_transaction_category(hold, Some(category)).unwrap();
    b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
    assert_eq!(
        transaction_edits(&b, posting),
        (Some(category), "note only".into())
    );
    assert_eq!(transaction_edits(&b, hold), (None, "note only".into()));
}

#[test]
fn advanzia_sync_keeps_the_initial_copy_consumed_after_a_note_only_replica_merges() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    a.update_transaction_note(hold, "note".into()).unwrap();
    let category = transfer_category(&a, "Initial");
    let direct = transfer_category(&a, "Direct");
    let file = dir.join("peer.girocrab").to_string_lossy().into_owned();
    a.write_snapshot(file.clone()).unwrap();
    let b = Vault::open(file, vec![7; 32]).unwrap();

    a.set_transaction_category(hold, Some(category)).unwrap();
    sync_matching(&a, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    let posting = rows(&a)[1].0;
    a.set_transaction_category(posting, Some(direct)).unwrap();

    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
    b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
    for replica in [&a, &b] {
        assert_eq!(transaction_edits(replica, posting).0, Some(direct));
        assert_eq!(transaction_edits(replica, hold).0, None);
    }
}

fn apply_hold_rule(v: &Vault, category: i64) {
    v.save_rule(crate::models::Rule {
        id: 0,
        name: "Test rule".into(),
        category_id: category,
        field: crate::models::RuleField::Purpose,
        match_kind: crate::models::MatchKind::Keyword,
        pattern: TRANSFER_HOLD.2.into(),
        case_sensitive: true,
        min_amount_cents: None,
        max_amount_cents: None,
        account_ids: vec![],
        priority: 0,
        enabled: true,
        match_count: 0,
        tag_ids: vec![],
    })
    .unwrap();
    v.apply_rules(true).unwrap();
}

#[test]
fn advanzia_sync_preserves_clear_across_rule_revisions() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    let original = transfer_category(&a, "Original");
    let revised = transfer_category(&a, "Revised");
    a.set_transaction_category(hold, Some(original)).unwrap();
    let file = dir.join("peer.girocrab").to_string_lossy().into_owned();
    a.write_snapshot(file.clone()).unwrap();
    let b = Vault::open(file, vec![7; 32]).unwrap();
    sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    let posting = rows(&b)[1].0;
    assert_eq!(transaction_edits(&b, posting).0, Some(original));

    a.set_transaction_category(hold, None).unwrap();
    apply_hold_rule(&a, original);
    assert_eq!(transaction_edits(&a, hold).0, Some(original));
    let mut rule = a
        .list_rules()
        .unwrap()
        .into_iter()
        .find(|r| r.name == "Test rule")
        .unwrap();
    rule.category_id = revised;
    a.save_rule(rule).unwrap();
    a.apply_rules(false).unwrap();
    assert_eq!(transaction_edits(&a, hold).0, Some(revised));

    b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
    for replica in [&a, &b] {
        assert_eq!(transaction_edits(replica, posting).0, None);
        assert_eq!(transaction_edits(replica, hold).0, Some(revised));
        let stamps: (i64, i64) = replica
            .db()
            .unwrap()
            .query_row(
                "SELECT m.category_ms, h.advanzia_category_clear_ms
             FROM advanzia_hold_matches m JOIN transactions h ON h.id=m.hold_id
             WHERE h.id=?1 AND h.category_ms>h.advanzia_category_clear_ms",
                [hold],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(stamps.0, stamps.1);
    }
}

/// Clearing the hold's category through the local interface counts like clearing it in the app.
#[test]
fn advanzia_sync_carries_a_clear_made_through_the_local_api() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    let category = transfer_category(&a, "Original");
    a.set_transaction_category(hold, Some(category)).unwrap();
    let file = dir.join("peer.girocrab").to_string_lossy().into_owned();
    a.write_snapshot(file.clone()).unwrap();
    let b = Vault::open(file, vec![7; 32]).unwrap();
    sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    let posting = rows(&b)[1].0;
    assert_eq!(transaction_edits(&b, posting).0, Some(category));

    let accounts = a.list_accounts().unwrap();
    a.set_local_api_scope(crate::local_api::ShareScope {
        enabled: true,
        account_ids: accounts.iter().map(|a| a.id).collect(),
        allow_edits: true,
        ..Default::default()
    })
    .unwrap();
    let request = serde_json::json!({ "v": 1, "method": "set_category", "params": {
        "transaction_ids": [hold], "category_id": null, "overwrite_manual": true
    } });
    let answer = a.local_api_request(&request.to_string());
    assert!(answer.contains("\"changed\""), "{answer}");

    b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
    for replica in [&a, &b] {
        assert_eq!(transaction_edits(replica, posting).0, None);
    }
}

#[test]
fn advanzia_sync_distinguishes_explicit_hold_clears_from_other_empty_categories() {
    for (explicit, direct, refill) in [
        (true, false, false),
        (true, true, false),
        (false, false, false),
        (true, false, true),
    ] {
        let (a, id, dir) = setup();
        sync_matching(&a, id, &[TRANSFER_HOLD]);
        let hold = rows(&a)[0].0;
        let category = transfer_category(&a, "Initial");
        let manual = transfer_category(&a, "Direct");
        a.set_transaction_category(hold, Some(category)).unwrap();
        let file = dir.join("peer.girocrab").to_string_lossy().into_owned();
        a.write_snapshot(file.clone()).unwrap();
        let b = Vault::open(file, vec![7; 32]).unwrap();
        sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
        let posting = rows(&b)[1].0;

        if explicit {
            a.set_transaction_category(hold, None).unwrap();
        } else {
            // A newer empty field alone is not evidence that the user cleared it.
            a.db()
                .unwrap()
                .execute(
                    "UPDATE transactions SET category_id=NULL, category_source='none',
                   category_ms=category_ms+1 WHERE id=?1",
                    [hold],
                )
                .unwrap();
        }
        if refill {
            apply_hold_rule(&a, manual);
            assert_eq!(transaction_edits(&a, hold).0, Some(manual));
        }
        if direct {
            b.set_transaction_category(posting, Some(manual)).unwrap();
        }
        b.merge_other_vault(a.file_path(), vec![7; 32]).unwrap();
        a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
        for replica in [&a, &b] {
            assert_eq!(transaction_edits(replica, hold).0, refill.then_some(manual));
            assert_eq!(
                transaction_edits(replica, posting).0,
                if direct {
                    Some(manual)
                } else if explicit {
                    None
                } else {
                    Some(category)
                }
            );
        }
    }
}

#[test]
fn advanzia_sync_reverts_a_disputed_category_even_if_replicas_copied_different_versions() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    let original = transfer_category(&a, "Original");
    let newer = transfer_category(&a, "Newer");
    a.set_transaction_category(hold, Some(original)).unwrap();
    let copy = |name| {
        let file = dir.join(name).to_string_lossy().into_owned();
        a.write_snapshot(file.clone()).unwrap();
        Vault::open(file, vec![7; 32]).unwrap()
    };
    let b = copy("peer.girocrab");
    let c = copy("third.girocrab");
    sync_matching(&a, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    b.set_transaction_category(hold, Some(newer)).unwrap();
    sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    sync_matching(
        &c,
        id,
        &[
            TRANSFER_HOLD,
            ("APPROVED", "disputed-post", TRANSFER_POST.2),
        ],
    );
    b.merge_other_vault(c.file_path(), vec![7; 32]).unwrap();
    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();

    assert_eq!(transaction_edits(&a, hold).0, Some(newer));
    for row in &rows(&a)[1..] {
        assert_eq!(transaction_edits(&a, row.0).0, None);
    }
}

#[test]
fn advanzia_sync_reverts_a_disputed_category_after_a_redirect() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    let original = transfer_category(&a, "Original");
    let survivor = transfer_category(&a, "Survivor");
    a.set_transaction_category(hold, Some(original)).unwrap();
    let file = dir.join("peer.girocrab").to_string_lossy().into_owned();
    a.write_snapshot(file.clone()).unwrap();
    let b = Vault::open(file, vec![7; 32]).unwrap();
    sync_matching(&a, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    sync_matching(
        &b,
        id,
        &[
            TRANSFER_HOLD,
            ("APPROVED", "disputed-post", TRANSFER_POST.2),
        ],
    );
    {
        let db = a.db().unwrap();
        db.execute(
            "UPDATE categories SET merged_into=(SELECT uuid FROM categories WHERE id=?2),
              deleted_ms=1 WHERE id=?1",
            [original, survivor],
        )
        .unwrap();
        db.execute(
            "UPDATE transactions SET category_id=?2 WHERE category_id=?1",
            [original, survivor],
        )
        .unwrap();
    }

    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
    assert_eq!(transaction_edits(&a, hold).0, Some(survivor));
    for row in &rows(&a)[1..] {
        assert_eq!(transaction_edits(&a, row.0).0, None);
    }
}

#[test]
fn advanzia_sync_reverts_a_disputed_note_even_if_replicas_copied_different_versions() {
    let (a, id, dir) = setup();
    sync_matching(&a, id, &[TRANSFER_HOLD]);
    let hold = rows(&a)[0].0;
    a.update_transaction_note(hold, "original long note".into())
        .unwrap();
    let copy = |name| {
        let file = dir.join(name).to_string_lossy().into_owned();
        a.write_snapshot(file.clone()).unwrap();
        Vault::open(file, vec![7; 32]).unwrap()
    };
    let b = copy("peer.girocrab");
    let c = copy("third.girocrab");
    sync_matching(&a, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    b.update_transaction_note(hold, "new".into()).unwrap();
    sync_matching(&b, id, &[TRANSFER_HOLD, TRANSFER_POST]);
    sync_matching(
        &c,
        id,
        &[
            TRANSFER_HOLD,
            ("APPROVED", "disputed-post", TRANSFER_POST.2),
        ],
    );
    b.merge_other_vault(c.file_path(), vec![7; 32]).unwrap();

    a.merge_other_vault(b.file_path(), vec![7; 32]).unwrap();
    assert_eq!(transaction_edits(&a, hold).1, "new");
    for row in &rows(&a)[1..] {
        assert_eq!(transaction_edits(&a, row.0).1, "");
    }
}

#[test]
fn advanzia_rules_do_not_mistake_a_manual_clear_and_a_deleted_posting_for_a_transfer() {
    let (v, id, _dir) = setup();
    sync_matching(&v, id, &[TRANSFER_POST]);
    sync_matching(&v, id, &[TRANSFER_POST, TRANSFER_HOLD]);
    let booking = rows(&v)[0].0;
    let hold = rows(&v)[1].0;
    let category = transfer_category(&v, "Rule choice");
    v.set_transaction_category(hold, Some(category)).unwrap();
    v.set_transaction_category(hold, None).unwrap();
    v.delete_bookings(vec![booking]).unwrap();
    apply_hold_rule(&v, category);
    assert_eq!(transaction_edits(&v, hold).0, Some(category));
}

const GEBUHRENFREI_CARD: &str = "00000000-0000-4000-8000-000000000002";
fn sync_gebuhrenfrei(v: &Arc<Vault>, id: i64) -> CoreResult<SyncSummary> {
    v.clone().import_advanzia_capture(
        id,
        GEBUHRENFREI_CARD.into(),
        v.advanzia_profile(id)?.profile_id,
        vec![body("APPROVED", "invented", "-12.34", "TEST SHOP")],
        r#"{"balance":-12.34,"creditLimit":5000,"openToBuy":4987.66}"#.into(),
        None,
    )
}

#[test]
fn the_gebuhrenfrei_portal_imports_a_card_and_stays_bound_to_it() {
    let (v, _, _directory) = setup();
    let id = v
        .add_advanzia_connection("fictional-login".into(), "gebuhrenfrei".into())
        .unwrap();
    assert_eq!(v.advanzia_profile(id).unwrap().portal, "gebuhrenfrei");
    let summary = sync_gebuhrenfrei(&v, id).unwrap();
    assert_eq!(summary.transactions_imported, 1);
    let accounts = v.list_accounts().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].connector, Some(ConnectorKind::Advanzia));
    assert_eq!(accounts[0].kind, AccountKind::CreditCard);
    assert_eq!(accounts[0].balance_cents, -1234);
    assert_eq!(accounts[0].available_credit_cents, Some(498_766));
    assert!(v.advanzia_has_saved_card(id).unwrap());
    for other in ["card", "tagesgeld"] {
        assert!(v.set_advanzia_portal(id, other.into()).is_err());
    }
    assert_eq!(v.advanzia_profile(id).unwrap().portal, "gebuhrenfrei");
}

#[test]
fn the_same_user_name_at_two_card_portals_is_two_logins() {
    let (v, card, _directory) = setup();
    let before = v.advanzia_profile(card).unwrap();
    let add = |portal: &str| v.add_advanzia_connection("fictional-login".into(), portal.into());
    let gebuhrenfrei = add("gebuhrenfrei").unwrap();
    assert_ne!(gebuhrenfrei, card);
    // Adding either one again finds it, and the first login keeps its browser session.
    assert_eq!(add("gebuhrenfrei").unwrap(), gebuhrenfrei);
    assert_eq!(add("card").unwrap(), card);
    let after = v.advanzia_profile(card).unwrap();
    assert_eq!(
        (after.portal.as_str(), after.profile_id),
        ("card", before.profile_id)
    );
    // An existing login is never turned into one of the other portal.
    assert!(v.set_advanzia_portal(card, "gebuhrenfrei".into()).is_err());
    assert_eq!(v.deduplicate_bank_connections().unwrap(), 0);
    sync(
        &v,
        card,
        vec![body("APPROVED", "other", "-5", "TEST")],
        "-5",
    )
    .unwrap();
    sync_gebuhrenfrei(&v, gebuhrenfrei).unwrap();
    assert_eq!(v.list_bank_connections().unwrap().len(), 2);
}

#[test]
fn merging_devices_keeps_logins_of_two_card_portals_apart() {
    let (a, card, a_dir) = setup();
    sync(
        &a,
        card,
        vec![body("APPROVED", "other", "-5", "TEST")],
        "-5",
    )
    .unwrap();
    let b_dir = crate::test_support::TempDir::new("advanzia-peer");
    let b = Vault::open(
        b_dir.join("fake.girocrab").to_string_lossy().into(),
        vec![7; 32],
    )
    .unwrap();
    let id = b
        .add_advanzia_connection("fictional-login".into(), "gebuhrenfrei".into())
        .unwrap();
    sync_gebuhrenfrei(&b, id).unwrap();
    let path = |dir: &crate::test_support::TempDir| {
        dir.join("fake.girocrab").to_string_lossy().into_owned()
    };
    a.merge_other_vault(path(&b_dir), vec![7; 32]).unwrap();
    b.merge_other_vault(path(&a_dir), vec![7; 32]).unwrap();
    for v in [&a, &b] {
        let mut seen: Vec<_> = v
            .list_bank_connections()
            .unwrap()
            .into_iter()
            .map(|c| {
                let profile = v.advanzia_profile(c.id).unwrap();
                let accounts = v.list_accounts().unwrap();
                let bound = accounts.iter().filter(|a| a.connection_id == Some(c.id));
                (profile.portal, profile.bank_account_id, bound.count())
            })
            .collect();
        seen.sort();
        assert_eq!(
            seen,
            [
                ("card".to_string(), Some(BANK.to_string()), 1),
                ("gebuhrenfrei".into(), Some(GEBUHRENFREI_CARD.into()), 1),
            ]
        );
    }
}

/// A rename or a deletion clears the stored state; the login must not fall back to
/// the other bank site.
#[test]
fn a_gebuhrenfrei_login_keeps_its_portal_without_stored_state() {
    let (v, _, _directory) = setup();
    let add = || v.add_advanzia_connection("first".into(), "gebuhrenfrei".into());
    let id = add().unwrap();
    v.update_bank_connection(id, String::new(), "second".into())
        .unwrap();
    assert_eq!(v.advanzia_profile(id).unwrap().portal, "gebuhrenfrei");
    v.update_bank_connection(id, String::new(), "first".into())
        .unwrap();
    v.delete_bank_connection(id).unwrap();
    assert_eq!(add().unwrap(), id);
    assert_eq!(v.advanzia_profile(id).unwrap().portal, "gebuhrenfrei");
}

/// Turns a login into what the first builds with this portal stored (#4147).
fn store_under_the_plain_key(v: &Vault, id: i64) {
    let changed = v
        .db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET connector = 'advanzia',
                    sync_key = replace(sync_key, 'advanzia:gebuhrenfrei|', 'advanzia|'),
                    state_json = json_set(state_json, '$.portal', 'gebuhrenfrei') WHERE id = ?1",
            [id],
        )
        .unwrap();
    assert_eq!(changed, 1);
}
fn open_in(dir: &crate::test_support::TempDir) -> Arc<Vault> {
    let path = dir.join("fake.girocrab").to_string_lossy().into();
    Vault::open(path, vec![7; 32]).unwrap()
}
fn keys(v: &Vault) -> Vec<(String, String)> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare("SELECT connector, sync_key FROM bank_connections WHERE deleted_ms IS NULL")
        .unwrap();
    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn an_early_gebuhrenfrei_login_moves_to_its_own_key_on_open() {
    let dir = crate::test_support::TempDir::new("advanzia-early");
    let v = open_in(&dir);
    let add = |v: &Vault, portal: &str| {
        v.add_advanzia_connection("fictional-login".into(), portal.into())
            .unwrap()
    };
    let id = add(&v, "gebuhrenfrei");
    sync_gebuhrenfrei(&v, id).unwrap();
    let before = v.advanzia_profile(id).unwrap();
    store_under_the_plain_key(&v, id);
    // Added again before the repair ran: one login is left, with its bookings.
    assert_ne!(add(&v, "gebuhrenfrei"), id);
    drop(v);

    let v = open_in(&dir);
    let key = "advanzia:gebuhrenfrei|fictional-login|";
    assert_eq!(keys(&v), [("advanzia:gebuhrenfrei".into(), key.into())]);
    let after = v.advanzia_profile(id).unwrap();
    assert_eq!(after.profile_id, before.profile_id);
    assert_eq!(after.bank_account_id, before.bank_account_id);
    sync_gebuhrenfrei(&v, id).unwrap();
    assert_eq!(rows(&v).len(), 1);
    assert_eq!(v.list_accounts().unwrap().len(), 1);
    assert_ne!(add(&v, "card"), id);
}

#[test]
fn a_peer_with_an_early_gebuhrenfrei_login_merges_into_the_same_login() {
    let a_dir = crate::test_support::TempDir::new("advanzia-a");
    let a = open_in(&a_dir);
    let id = a
        .add_advanzia_connection("fictional-login".into(), "gebuhrenfrei".into())
        .unwrap();
    sync_gebuhrenfrei(&a, id).unwrap();
    let path = |dir: &crate::test_support::TempDir| {
        dir.join("fake.girocrab").to_string_lossy().into_owned()
    };
    let b_dir = crate::test_support::TempDir::new("advanzia-b");
    let b = open_in(&b_dir);
    b.merge_other_vault(path(&a_dir), vec![7; 32]).unwrap();
    let b_id = b.list_bank_connections().unwrap()[0].id;
    store_under_the_plain_key(&b, b_id);

    a.merge_other_vault(path(&b_dir), vec![7; 32]).unwrap();
    assert_eq!(a.list_bank_connections().unwrap().len(), 1);
    assert_eq!(a.list_accounts().unwrap().len(), 1);
    assert_eq!(rows(&a).len(), 1);
}
