//! Gebührenfrei logins as the first builds with that portal stored them (#4147): under the
//! plain Advanzia key. Uses only interfaces those builds had.
use super::tests::{body, setup};
use super::*;

const CARD: &str = "00000000-0000-4000-8000-000000000001";
const OTHER_CARD: &str = "00000000-0000-4000-8000-000000000002";

fn store_early_portal(v: &Vault, id: i64) {
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET state_json = json_set(state_json, '$.portal', 'gebuhrenfrei')
              WHERE id = ?1",
            [id],
        )
        .unwrap();
}
fn fetch(v: &Arc<Vault>, id: i64, card: &str) {
    let profile = v.advanzia_profile(id).unwrap().profile_id;
    let bodies = vec![body("APPROVED", card, "-5", "TEST")];
    v.clone()
        .import_advanzia_capture(id, card.into(), profile, bodies, "-5".into(), None)
        .unwrap();
}

#[test]
fn the_same_user_name_at_another_portal_is_a_login_of_its_own() {
    let (v, early, dir) = setup();
    store_early_portal(&v, early);
    fetch(&v, early, OTHER_CARD);
    drop(v);
    let path = dir.join("fake.girocrab").to_string_lossy().into();
    let v = Vault::open(path, vec![7; 32]).unwrap();
    let card = v
        .add_bank_connection(
            ConnectorKind::Advanzia,
            String::new(),
            "fictional-login".into(),
        )
        .unwrap();
    assert_ne!(card, early);
    assert_eq!(v.advanzia_profile(card).unwrap().portal, "card");
    assert_eq!(v.advanzia_profile(early).unwrap().portal, "gebuhrenfrei");
}

#[test]
fn merged_devices_do_not_put_both_cards_on_one_login() {
    let (a, card, _a_dir) = setup();
    fetch(&a, card, CARD);
    let (b, early, b_dir) = setup();
    store_early_portal(&b, early);
    fetch(&b, early, OTHER_CARD);
    let path = b_dir.join("fake.girocrab").to_string_lossy().into();
    a.merge_other_vault(path, vec![7; 32]).unwrap();
    let mut logins: Vec<_> = a
        .list_accounts()
        .unwrap()
        .into_iter()
        .filter_map(|account| account.connection_id)
        .collect();
    logins.sort_unstable();
    logins.dedup();
    assert_eq!(logins.len(), 2);
}
