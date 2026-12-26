//! Same account reachable through two logins (#346): detection, skip, replay.
use crate::connectors::*;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

fn acc(r: &str, iban: &str, number: &str) -> RemoteAccount {
    RemoteAccount {
        external_ref: r.into(),
        name: format!("Konto {r}"),
        owner: String::new(),
        iban: iban.into(),
        account_number: number.into(),
        currency: "EUR".into(),
        kind: AccountKind::Checking,
        balance_cents: 100,
        balance_date: "2026-11-10".into(),
    }
}

fn fetch(accounts: Vec<RemoteAccount>) -> FetchResult {
    FetchResult {
        accounts,
        bank_name: Some("Testbank".into()),
        ..Default::default()
    }
}

fn open(name: &str) -> (crate::test_support::TempDir, std::sync::Arc<Vault>) {
    let dir = crate::test_support::TempDir::new(name);
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    (dir, v)
}

fn login(v: &Vault, connector: &str, name: &str) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO bank_connections(connector, display_name, login_name) VALUES (?1, ?2, ?2)",
        rusqlite::params![connector, name],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn count(v: &Vault) -> usize {
    v.list_accounts().unwrap().len()
}

#[test]
fn second_login_defers_the_shared_child_account() {
    let (_d, v) = open("girocrab-accsel-1");
    let a = login(&v, "fnz", "Mutter");
    let b = login(&v, "fnz", "Vater");
    let own_a = acc("A-own", "", "111");
    let child = acc("KIND", "", "999");
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        a,
        fetch(vec![own_a.clone(), child.clone()]),
    )
    .unwrap();
    assert_eq!(count(&v), 2);
    // nothing to choose on the first login
    assert!(
        v.pending_account_selection_connections()
            .unwrap()
            .is_empty()
    );

    store_fetch(
        &v,
        ConnectorKind::Fnz,
        b,
        fetch(vec![acc("B-own", "", "222"), child]),
    )
    .unwrap();
    // own account imported, shared one held back until the user decides
    assert_eq!(count(&v), 3);
    assert_eq!(v.pending_account_selection_connections().unwrap(), vec![b]);
    let choices = v.connection_account_choices(b).unwrap();
    let kid = choices.iter().find(|c| c.account_ref == "KIND").unwrap();
    assert!(kid.pending && !kid.enabled);
    assert_eq!(kid.existing_connection, "Mutter");
    // a later sync keeps holding it back
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        b,
        fetch(vec![acc("B-own", "", "222"), acc("KIND", "", "999")]),
    )
    .unwrap();
    assert_eq!(count(&v), 3);
}

#[test]
fn choosing_fetch_imports_the_held_back_account() {
    let (_d, v) = open("girocrab-accsel-2");
    let a = login(&v, "fnz", "Mutter");
    let b = login(&v, "fnz", "Vater");
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        a,
        fetch(vec![acc("KIND", "", "999")]),
    )
    .unwrap();
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        b,
        fetch(vec![acc("KIND", "", "999")]),
    )
    .unwrap();
    assert_eq!(count(&v), 1);
    v.clone()
        .set_connection_account_choices(b, vec!["KIND".into()])
        .unwrap();
    assert_eq!(count(&v), 2);
    assert!(
        v.pending_account_selection_connections()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn choosing_skip_keeps_it_out_permanently() {
    let (_d, v) = open("girocrab-accsel-3");
    let a = login(&v, "fnz", "Mutter");
    let b = login(&v, "fnz", "Vater");
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        a,
        fetch(vec![acc("KIND", "", "999")]),
    )
    .unwrap();
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        b,
        fetch(vec![acc("KIND", "", "999")]),
    )
    .unwrap();
    v.clone().set_connection_account_choices(b, vec![]).unwrap();
    assert!(
        v.pending_account_selection_connections()
            .unwrap()
            .is_empty()
    );
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        b,
        fetch(vec![acc("KIND", "", "999")]),
    )
    .unwrap();
    assert_eq!(count(&v), 1);
    // still listed (and re-enableable) in the settings
    let choices = v.connection_account_choices(b).unwrap();
    assert!(
        choices
            .iter()
            .any(|c| c.account_ref == "KIND" && !c.enabled)
    );
}

#[test]
fn same_number_at_a_different_bank_is_no_overlap() {
    let (_d, v) = open("girocrab-accsel-4");
    let a = login(&v, "fnz", "FNZ");
    let b = login(&v, "paypal", "Andere Bank");
    store_fetch(&v, ConnectorKind::Fnz, a, fetch(vec![acc("X", "", "999")])).unwrap();
    store_fetch(
        &v,
        ConnectorKind::PayPal,
        b,
        fetch(vec![acc("Y", "", "999")]),
    )
    .unwrap();
    assert_eq!(count(&v), 2);
    assert!(
        v.pending_account_selection_connections()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn same_iban_matches_across_connectors() {
    let (_d, v) = open("girocrab-accsel-5");
    let a = login(&v, "fnz", "FNZ");
    let b = login(&v, "paypal", "Zweiter Zugang");
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        a,
        fetch(vec![acc("X", "DE02 1203 0000 0000 2020 51", "")]),
    )
    .unwrap();
    store_fetch(
        &v,
        ConnectorKind::PayPal,
        b,
        fetch(vec![acc("Y", "de02120300000000202051", "")]),
    )
    .unwrap();
    assert_eq!(v.pending_account_selection_connections().unwrap(), vec![b]);
}

#[test]
fn deleting_a_login_forgets_its_account_choice() {
    let (_d, v) = open("girocrab-accsel-6");
    let a = login(&v, "fnz", "Mutter");
    let b = login(&v, "fnz", "Vater");
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        a,
        fetch(vec![acc("KIND", "", "999")]),
    )
    .unwrap();
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        b,
        fetch(vec![acc("KIND", "", "999")]),
    )
    .unwrap();
    assert_eq!(v.pending_account_selection_connections().unwrap(), vec![b]);
    let key_b = crate::connectors::account_selection::key(&v.db().unwrap(), b).unwrap();
    v.delete_bank_connection(b).unwrap();
    assert!(
        v.pending_account_selection_connections()
            .unwrap()
            .is_empty()
    );
    let left: i64 = v
        .db()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM settings WHERE key = ?1",
            [key_b],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn skipped_refs_name_switched_off_and_archived_accounts() {
    let (_dir, v) = open("girocrab-skipped-refs");
    let conn = v
        .add_bank_connection(ConnectorKind::AlteLeipziger, String::new(), "login".into())
        .unwrap();
    let all = vec![acc("A", "", "1"), acc("B", "", "2"), acc("C", "", "3")];
    store_fetch(&v, ConnectorKind::AlteLeipziger, conn, fetch(all)).unwrap();
    {
        let db = v.db().unwrap();
        assert!(
            super::super::account_selection::skipped_refs(&db, conn)
                .unwrap()
                .is_empty()
        );
    }
    v.clone()
        .set_connection_account_choices(conn, vec!["A".into(), "C".into()])
        .unwrap();
    let db = v.db().unwrap();
    db.execute(
        "UPDATE accounts SET archived_unix = 1 WHERE external_ref = 'C'",
        [],
    )
    .unwrap();
    assert_eq!(
        super::super::account_selection::skipped_refs(&db, conn).unwrap(),
        vec!["B".to_string(), "C".to_string()]
    );
}

fn archived_of(v: &Vault, name: &str) -> bool {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == name)
        .unwrap()
        .archived_unix
        .is_some()
}

#[test]
fn switching_an_account_off_archives_it_and_on_reactivates_it() {
    let (_d, v) = open("girocrab-accsel-archive");
    let a = login(&v, "fnz", "Login");
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        a,
        fetch(vec![acc("A", "", "1"), acc("B", "", "2")]),
    )
    .unwrap();
    assert!(!archived_of(&v, "Konto A") && !archived_of(&v, "Konto B"));

    // off: the account is archived (hidden from the total, no longer fetched), its data stays
    v.clone()
        .set_connection_account_choices(a, vec!["A".into()])
        .unwrap();
    assert!(!archived_of(&v, "Konto A"));
    assert!(archived_of(&v, "Konto B"));
    assert_eq!(count(&v), 2);
    let choices = v.connection_account_choices(a).unwrap();
    assert!(
        choices
            .iter()
            .find(|c| c.account_ref == "A")
            .unwrap()
            .enabled
    );
    assert!(
        !choices
            .iter()
            .find(|c| c.account_ref == "B")
            .unwrap()
            .enabled
    );

    // saving an unchanged selection changes nothing
    v.clone()
        .set_connection_account_choices(a, vec!["A".into()])
        .unwrap();
    assert!(archived_of(&v, "Konto B"));

    // on again: reactivated
    v.clone()
        .set_connection_account_choices(a, vec!["A".into(), "B".into()])
        .unwrap();
    assert!(!archived_of(&v, "Konto B"));
}

#[test]
fn an_account_archived_by_hand_shows_as_off_and_stays_archived() {
    let (_d, v) = open("girocrab-accsel-archive-hand");
    let a = login(&v, "fnz", "Login");
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        a,
        fetch(vec![acc("A", "", "1"), acc("B", "", "2")]),
    )
    .unwrap();
    let b = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|x| x.name == "Konto B")
        .unwrap()
        .id;
    v.set_account_archived(b, true).unwrap();
    // the list shows it as switched off, so saving what the list shows keeps it archived
    let choices = v.connection_account_choices(a).unwrap();
    assert!(
        !choices
            .iter()
            .find(|c| c.account_ref == "B")
            .unwrap()
            .enabled
    );
    let enabled: Vec<String> = choices
        .iter()
        .filter(|c| c.enabled)
        .map(|c| c.account_ref.clone())
        .collect();
    v.clone()
        .set_connection_account_choices(a, enabled)
        .unwrap();
    assert!(archived_of(&v, "Konto B"));
}

#[test]
fn deleted_choice_only_disappears_after_complete_inventory() {
    let (_d, v) = open("girocrab-accsel-deleted-inventory");
    let conn = login(&v, "fnz", "Login");
    let a = acc("A", "", "1");
    let b = acc("B", "", "2");
    store_fetch(
        &v,
        ConnectorKind::Fnz,
        conn,
        fetch(vec![a.clone(), b.clone()]),
    )
    .unwrap();
    let old = v
        .list_accounts()
        .unwrap()
        .iter()
        .find(|a| a.name == "Konto B")
        .unwrap()
        .id;
    v.set_account_archived(old, true).unwrap();
    v.delete_account(old).unwrap();
    let choice = || {
        v.connection_account_choices(conn)
            .unwrap()
            .into_iter()
            .find(|c| c.account_ref == "B")
            .map(|c| c.enabled)
    };
    assert_eq!(choice(), Some(false));
    store_fetch(&v, ConnectorKind::Fnz, conn, fetch(vec![a.clone(), b])).unwrap();
    assert_eq!(count(&v), 1);
    store_fetch(&v, ConnectorKind::Fnz, conn, fetch(vec![a.clone()])).unwrap();
    assert_eq!(choice(), Some(false));
    let mut complete = fetch(vec![a]);
    complete.account_inventory = Some(["A".to_string()].into());
    store_fetch(&v, ConnectorKind::Fnz, conn, complete).unwrap();
    assert_eq!(choice(), None);
}

#[test]
fn renamed_deleted_equateplus_account_keeps_its_reopen_request() {
    let (_d, v) = open("girocrab-accsel-eq-rename-deleted");
    let conn = login(&v, "equateplus", "Login");
    let other = acc("module:other", "", "2");
    store_fetch(
        &v,
        ConnectorKind::EquatePlus,
        conn,
        fetch(vec![acc("legacy", "", "1"), other.clone()]),
    )
    .unwrap();
    let old = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Konto legacy")
        .unwrap()
        .id;
    v.set_account_archived(old, true).unwrap();
    v.delete_account(old).unwrap();
    v.clone()
        .set_connection_account_choices(conn, vec!["legacy".into(), "module:other".into()])
        .unwrap();
    let mut renamed = fetch(vec![acc("module:reopened", "", "1"), other]);
    renamed.renamed_refs = vec![("legacy".into(), "module:reopened".into())];
    store_fetch(&v, ConnectorKind::EquatePlus, conn, renamed).unwrap();
    let fresh = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Konto module:reopened")
        .unwrap();
    assert_ne!(fresh.id, old);
    assert_eq!(count(&v), 2);
}

/// The entry without an account that a FinTS bank lists (#2997) was stored with an empty
/// reference. The next fetch removes it, also from the account selection.
#[test]
fn a_stored_fints_entry_without_an_account_goes_with_the_next_fetch() {
    let (_d, v) = open("girocrab-accsel-accountless");
    let kind = ConnectorKind::FinTsGeneric;
    let id = login(&v, kind.as_str(), "Bank");
    let giro = acc(
        "DE89370400440532013000",
        "DE89370400440532013000",
        "0532013000",
    );
    let refs = || -> Vec<String> {
        let choices = v.connection_account_choices(id).unwrap();
        choices.into_iter().map(|c| c.account_ref).collect()
    };
    store_fetch(&v, kind, id, fetch(vec![giro.clone(), acc("", "", "")])).unwrap();
    assert_eq!((count(&v), refs().len()), (2, 2));

    // a sync of the other account alone leaves it
    let mut single = fetch(vec![giro.clone()]);
    single.keep_only(&giro.external_ref);
    store_fetch(&v, kind, id, single).unwrap();
    assert_eq!((count(&v), refs().len()), (2, 2));

    store_fetch(&v, kind, id, fetch(vec![giro.clone()])).unwrap();
    assert_eq!(count(&v), 1);
    assert_eq!(refs(), [giro.external_ref]);
}

#[test]
fn a_fints_entry_without_an_account_stays_while_it_holds_a_booking() {
    let (_d, v) = open("girocrab-accsel-accountless-used");
    let kind = ConnectorKind::FinTsGeneric;
    let id = login(&v, kind.as_str(), "Bank");
    let giro = acc(
        "DE89370400440532013000",
        "DE89370400440532013000",
        "0532013000",
    );
    let mut first = fetch(vec![giro.clone(), acc("", "", "")]);
    first.transactions.push(RemoteTransaction {
        external_id: "b1".into(),
        booking_date: "2026-11-10".into(),
        currency: "EUR".into(),
        ..Default::default()
    });
    store_fetch(&v, kind, id, first).unwrap();

    store_fetch(&v, kind, id, fetch(vec![giro])).unwrap();
    assert_eq!(count(&v), 2);
}

/// comdirect's API: giro (IBAN) and depot (no IBAN, number without sub-account).
fn comdirect_login(v: &std::sync::Arc<Vault>, depot_number: &str) -> i64 {
    let c = login(v, "comdirect", "comdirect");
    let depot = RemoteAccount {
        kind: AccountKind::Brokerage,
        name: "Depot".into(),
        ..acc("DEP-REST", "", depot_number)
    };
    let mut api = fetch(vec![acc("GIRO-REST", "DE10200411550123456789", ""), depot]);
    api.accounts_complete = true;
    store_fetch(v, ConnectorKind::Comdirect, c, api).unwrap();
    c
}

/// The first FinTS fetch after „Abrufweg umstellen“: other references, the
/// depot number with comdirect's sub-account `00`.
fn first_fints_fetch(v: &Vault, c: i64) {
    let depot = RemoteAccount {
        kind: AccountKind::Brokerage,
        name: "Depot".into(),
        ..acc("123456700-Depot", "", "123456700")
    };
    let mut fints = fetch(vec![acc("0123456789", "DE10200411550123456789", ""), depot]);
    fints.accounts_complete = true;
    store_fetch(v, ConnectorKind::FinTsGeneric, c, fints).unwrap();
}

fn choices_of(v: &Vault, c: i64) -> Vec<(String, bool)> {
    let mut rows: Vec<_> = v
        .connection_account_choices(c)
        .unwrap()
        .into_iter()
        .map(|c| (c.account_ref, c.enabled))
        .collect();
    rows.sort();
    rows
}

/// #3285: after the switch every account is listed once, before and after
/// the first fetch on the new way; the old API entries are gone.
#[test]
fn switching_comdirect_lists_every_account_once() {
    let (_d, v) = open("girocrab-accsel-switch");
    let c = comdirect_login(&v, "1234567");
    // the user saved the selection once: entries under the API references
    v.clone()
        .set_connection_account_choices(c, vec!["GIRO-REST".into(), "DEP-REST".into()])
        .unwrap();
    v.switch_comdirect_access(c).unwrap();
    assert_eq!(choices_of(&v, c).len(), 2);
    first_fints_fetch(&v, c);
    assert_eq!(count(&v), 2);
    assert_eq!(
        choices_of(&v, c),
        [
            ("0123456789".into(), true),
            ("123456700-Depot".into(), true)
        ]
    );
}

/// #3285: a depot switched off before the switch is taken over and stays
/// off; it used to come back as a second, active depot.
#[test]
fn switching_comdirect_keeps_a_switched_off_depot() {
    let (_d, v) = open("girocrab-accsel-switch-off");
    let c = comdirect_login(&v, "1234567");
    v.clone()
        .set_connection_account_choices(c, vec!["GIRO-REST".into()])
        .unwrap();
    assert!(archived_of(&v, "Depot"));
    v.switch_comdirect_access(c).unwrap();
    first_fints_fetch(&v, c);
    assert_eq!(count(&v), 2);
    assert!(archived_of(&v, "Depot"));
    assert_eq!(
        choices_of(&v, c),
        [
            ("0123456789".into(), true),
            ("123456700-Depot".into(), false)
        ]
    );
}

/// A switched-off depot with another number is a closed one: a new depot
/// never lands in it (#1461).
#[test]
fn switching_comdirect_adds_a_new_depot_next_to_a_closed_one() {
    let (_d, v) = open("girocrab-accsel-switch-closed");
    let c = comdirect_login(&v, "7654321");
    v.clone()
        .set_connection_account_choices(c, vec!["GIRO-REST".into()])
        .unwrap();
    v.switch_comdirect_access(c).unwrap();
    first_fints_fetch(&v, c);
    assert_eq!(count(&v), 3);
}

/// #3285 (review): two depots, the switched-off one fetched first. Each
/// is taken over by its number; the active depot used to take the other's
/// reference and the real one came back as a third depot.
#[test]
fn switching_comdirect_takes_over_two_depots_by_number() {
    let (_d, v) = open("girocrab-accsel-switch-two");
    let c = login(&v, "comdirect", "comdirect");
    let depot = |r: &str, name: &str, number: &str| RemoteAccount {
        kind: AccountKind::Brokerage,
        name: name.into(),
        ..acc(r, "", number)
    };
    let mut api = fetch(vec![
        acc("GIRO-REST", "DE10200411550123456789", ""),
        depot("DEP-A", "Depot A", "1111111"),
        depot("DEP-B", "Depot B", "2222222"),
    ]);
    api.accounts_complete = true;
    store_fetch(&v, ConnectorKind::Comdirect, c, api).unwrap();
    v.clone()
        .set_connection_account_choices(c, vec!["GIRO-REST".into(), "DEP-A".into()])
        .unwrap();
    v.switch_comdirect_access(c).unwrap();
    let mut fints = fetch(vec![
        acc("0123456789", "DE10200411550123456789", ""),
        depot("222222200-Depot", "Depot B", "222222200"),
        depot("111111100-Depot", "Depot A", "111111100"),
    ]);
    fints.accounts_complete = true;
    store_fetch(&v, ConnectorKind::FinTsGeneric, c, fints).unwrap();
    assert_eq!(count(&v), 3);
    let db = v.db().unwrap();
    let ref_of = |name: &str| -> String {
        db.query_row(
            "SELECT external_ref FROM accounts WHERE name = ?1",
            [name],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(ref_of("Depot A"), "111111100-Depot");
    assert_eq!(ref_of("Depot B"), "222222200-Depot");
    drop(db);
    assert!(archived_of(&v, "Depot B"));
    assert!(!archived_of(&v, "Depot A"));
}

/// #1081: the login's sync time says nothing about an account that was switched
/// off meanwhile, so a connector gets the last stored fetch per account.
#[test]
fn a_switched_off_account_keeps_the_day_of_its_last_stored_fetch() {
    let (_d, v) = open("girocrab-accsel-last-fetch");
    let kind = ConnectorKind::VolkswagenBank;
    let conn = login(&v, kind.as_str(), "VW");
    let both = || fetch(vec![acc("A", "", "111"), acc("B", "", "222")]);
    store_fetch(&v, kind, conn, both()).unwrap();
    let day = |n: i64| crate::dates::iso(crate::dates::today() - crate::dates::days(n));
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_balance_observations SET fetched_ms = unixepoch(?1) * 1000",
            [day(120)],
        )
        .unwrap();
    v.clone()
        .set_connection_account_choices(conn, vec!["A".into()])
        .unwrap();
    store_fetch(&v, kind, conn, both()).unwrap();
    v.clone()
        .set_connection_account_choices(conn, vec!["A".into(), "B".into()])
        .unwrap();

    let sync = v.clone().begin_sync(conn, "pin".into(), true).unwrap();
    let last = sync.clone_context().unwrap().last_fetch_by_account;
    assert_eq!(last["B"], day(120));
    // a UTC day, so up to one off from the local one
    assert!(last["A"] >= day(1), "{last:?}");
}
