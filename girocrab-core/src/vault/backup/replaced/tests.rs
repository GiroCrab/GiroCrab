use std::sync::Arc;

use super::{OTHER, RestorePreview};
use crate::asset_classification::{AssetClass, InstrumentKind};
use crate::error::CoreError;
use crate::vault::Vault;

const PASSWORD: &str = "Krabbe am Strand 7";

fn path(tag: &str) -> String {
    crate::test_support::thread_temp_path(&format!("replaced-{tag}.db"))
        .to_string_lossy()
        .into()
}

fn open(tag: &str) -> Arc<Vault> {
    Vault::open(path(tag), vec![7; 32]).unwrap()
}

fn run(v: &Vault, sql: &str) {
    v.db().unwrap().execute_batch(sql).unwrap();
}

/// A vault as a new user has it: the starter categories and rules, nothing else.
fn fresh(tag: &str) -> Arc<Vault> {
    let v = open(tag);
    v.seed_starter_categories().unwrap();
    v
}

/// A backup of a vault with accounts.
fn backup() -> String {
    let src = open("src");
    src.seed_demo_data().unwrap();
    let file = path("bak");
    src.write_backup(file.clone(), PASSWORD.into()).unwrap();
    file
}

fn restore(v: &Vault, file: &str, state: &str) -> Result<bool, CoreError> {
    v.restore_confirmed_backup(file.into(), PASSWORD.into(), state.into())
}

#[test]
fn a_new_vault_has_nothing_to_lose() {
    for v in [open("empty"), fresh("fresh")] {
        let p = v.restore_preview().unwrap();
        let state = p.state.clone();
        assert_eq!(
            p,
            RestorePreview {
                state,
                ..Default::default()
            }
        );
    }
    // so it needs no confirmation either, whatever state is passed
    let v = fresh("fresh-restore");
    assert!(restore(&v, &backup(), "").unwrap());
    assert!(v.account_count().unwrap() > 0);
}

#[test]
fn own_access_data_without_a_bank_connection_needs_a_confirmation() {
    let file = backup();
    for key in [
        "enablebanking.private_key_pem",
        "comdirect.client_id",
        "fints.product_id",
    ] {
        let v = fresh(key);
        v.set_setting(key.into(), "test-value".into()).unwrap();
        let p = v.restore_preview().unwrap();
        assert!(p.needs_confirmation && p.other, "{key}");
        assert!(!restore(&v, &file, "").unwrap(), "{key}: not confirmed");
        let kept = v.get_setting(key.into()).unwrap();
        assert_eq!(kept.as_deref(), Some("test-value"), "{key}");
    }
}

/// Defaults, display settings, values a restore keeps on this device and loaded prices.
#[test]
fn settings_and_prices_that_are_not_lost_need_no_confirmation() {
    let v = fresh("not-lost");
    for (key, value) in [
        ("paypal.environment", "live"),
        ("merchants.online_logos", "duckduckgo"),
        ("sync.days_back", "90"),
        ("sync.psd2_auto_hours", "12"),
        ("fints.url.52090000", "https://bank.example/fints"),
    ] {
        v.set_setting(key.into(), value.into()).unwrap();
    }
    run(
        &v,
        "INSERT INTO asset_prices(symbol, date, price_cents) VALUES ('XAU', '2026-01-02', 200000)",
    );
    assert!(!v.restore_preview().unwrap().needs_confirmation);
}

/// (what the vault holds, SQL that adds it, the expected figures)
fn data_without_accounts() -> Vec<(&'static str, &'static str, RestorePreview)> {
    let p = RestorePreview::default;
    vec![
        (
            "tag",
            "INSERT INTO tags(uuid, name) VALUES ('t', 'Urlaub')",
            RestorePreview { tags: 1, ..p() },
        ),
        (
            "stored document",
            "INSERT INTO booking_documents(title, pdf_bytes) VALUES ('Beleg', x'00')",
            RestorePreview {
                documents: 1,
                ..p()
            },
        ),
        (
            "linked receipt",
            "INSERT INTO document_links(uuid, url) VALUES ('l', 'https://example.org/1')",
            RestorePreview {
                documents: 1,
                ..p()
            },
        ),
        (
            "transfer template",
            "INSERT INTO transfer_templates(name, recipient_name, recipient_iban)
             VALUES ('Miete', 'Vermietung', 'DE00')",
            RestorePreview { other: true, ..p() },
        ),
        (
            "bank connection",
            "INSERT INTO bank_connections(connector, display_name) VALUES ('fints', 'Bank')",
            RestorePreview { other: true, ..p() },
        ),
        (
            "metal price entered by hand",
            "INSERT INTO asset_prices(symbol, date, price_cents, source)
             VALUES ('XAU', '2026-01-02', 200000, 'manual')",
            RestorePreview { other: true, ..p() },
        ),
    ]
}

#[test]
fn a_vault_without_accounts_is_replaced_only_after_a_confirmation() {
    let file = backup();
    for (i, (what, sql, want)) in data_without_accounts().into_iter().enumerate() {
        let v = fresh(&format!("data-{i}"));
        run(&v, sql);
        let p = v.restore_preview().unwrap();
        let want = RestorePreview {
            needs_confirmation: true,
            state: p.state.clone(),
            ..want
        };
        assert_eq!(p, want, "{what}");

        assert!(!restore(&v, &file, "").unwrap(), "{what}: not confirmed");
        assert_eq!(v.restore_preview().unwrap(), want, "{what}: nothing lost");
        assert!(restore(&v, &file, &p.state).unwrap());
        assert!(v.account_count().unwrap() > 0, "{what}: restored");
    }
}

#[test]
fn an_own_category_or_rule_needs_a_confirmation() {
    let v = fresh("own-category");
    let starter: u32 = v
        .db()
        .unwrap()
        .query_row("SELECT count(*) FROM categories", [], |r| r.get(0))
        .unwrap();
    run(
        &v,
        "INSERT INTO categories(name, uuid) VALUES ('Boot', 'c')",
    );
    let p = v.restore_preview().unwrap();
    assert!(p.needs_confirmation);
    assert_eq!(p.categories, starter + 1);

    let v = fresh("own-rule");
    run(
        &v,
        "UPDATE rules SET pattern = 'Hafen', updated_ms = 5
          WHERE id = (SELECT min(id) FROM rules)",
    );
    let p = v.restore_preview().unwrap();
    assert!(p.needs_confirmation);
    assert!(p.rules > 0);
}

/// The financial role of a starter category is the user's choice, too.
#[test]
fn a_changed_role_of_a_starter_category_needs_a_confirmation() {
    let v = fresh("own-role");
    run(
        &v,
        "UPDATE categories SET role = 'transfer', role_ms = 5
          WHERE id = (SELECT min(id) FROM categories)",
    );
    assert!(v.restore_preview().unwrap().categories > 0);
}

/// Its colour is the user's choice as well: a restore asks rather than replacing it unseen.
#[test]
fn a_recoloured_starter_category_needs_a_confirmation() {
    let v = fresh("own-colour");
    let (id, name, symbol, color): (i64, String, String, String) = v
        .db()
        .unwrap()
        .query_row(
            "SELECT id, name, sf_symbol, color_hex FROM categories WHERE parent_id IS NULL LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    let change = |color: &str| {
        v.update_category(id, name.clone(), None, symbol.clone(), color.into())
            .unwrap()
    };
    // saved without a change
    change(&color);
    assert!(!v.restore_preview().unwrap().needs_confirmation);
    change("#123456");
    let p = v.restore_preview().unwrap();
    assert!(p.needs_confirmation && p.categories > 0);
}

/// The apps keep subscriptions entered by hand and contract details in a setting.
#[test]
fn subscriptions_need_a_confirmation() {
    let file = backup();
    for (key, value) in [
        (
            "subscriptions.v2",
            r#"{"entries":{},"manual":[{"id":"1","name":"Zeitung"}]}"#,
        ),
        ("subscriptions.v1", r#"{"serie":"Notiz"}"#),
    ] {
        let v = fresh(key);
        v.set_setting(key.into(), value.into()).unwrap();
        assert!(v.restore_preview().unwrap().other, "{key}");
        assert!(!restore(&v, &file, "").unwrap(), "{key}: not confirmed");
        assert_eq!(v.get_setting(key.into()).unwrap().as_deref(), Some(value));
    }
    let v = fresh("no-subscriptions");
    // left over from before v2, which the apps read instead
    v.set_setting("subscriptions.v1".into(), r#"{"serie":"Notiz"}"#.into())
        .unwrap();
    v.set_setting(
        "subscriptions.v2".into(),
        r#"{"entries":{},"manual":[]}"#.into(),
    )
    .unwrap();
    assert!(!v.restore_preview().unwrap().needs_confirmation);
}

/// A removed price or symbol leaves a marker, also under the other key of a coin.
#[test]
fn removed_prices_and_symbols_need_no_confirmation() {
    let v = fresh("removed");
    run(
        &v,
        "INSERT INTO security_symbols(isin, symbol, exchange, currency, source, changed_ms)
         VALUES ('IE00B4L5Y983', '', '', '', 'manual', 5);
         INSERT INTO security_prices(key, date, price_micros, currency, source, units_date, imported_ms)
         VALUES ('IE00B4L5Y983', '2026-01-02', 0, 'EUR', 'csv', '2026-01-02', 5)",
    );
    assert!(!v.restore_preview().unwrap().needs_confirmation);
    run(&v, "UPDATE security_prices SET price_micros = 9");
    assert!(v.restore_preview().unwrap().other);

    // a coin under its ISIN and its ticker: the newer state counts, whichever key has it
    for (old, new) in [
        ("XF000BTC0017", "crypto:BTC"),
        ("crypto:BTC", "XF000BTC0017"),
    ] {
        run(
            &v,
            &format!(
                "DELETE FROM security_prices;
                 INSERT INTO security_prices(key, date, price_micros, currency, source, units_date, imported_ms)
                 VALUES ('{old}', '2026-01-02', 9, 'EUR', 'csv', '2026-01-02', 5),
                        ('{new}', '2026-01-02', 0, 'EUR', 'csv', '2026-01-02', 6)"
            ),
        );
        assert!(!v.restore_preview().unwrap().needs_confirmation, "{old}");
    }
}

/// Back to the automatic classification: the row stays for the sync, the choice is gone.
#[test]
fn a_reset_security_classification_needs_no_confirmation() {
    let v = fresh("classification");
    let key = || "crypto:BTC".to_string();
    let other = || v.restore_preview().unwrap().other;
    v.set_asset_class_override(key(), Some(AssetClass::Commodity))
        .unwrap();
    v.set_instrument_override(key(), Some(InstrumentKind::Fund))
        .unwrap();
    assert!(other());
    v.set_asset_class_override(key(), None).unwrap();
    assert!(other(), "the instrument is still the user's choice");
    v.set_instrument_override(key(), None).unwrap();
    assert!(!v.restore_preview().unwrap().needs_confirmation);
}

#[test]
fn an_outdated_confirmation_replaces_nothing() {
    let file = backup();
    let v = fresh("outdated");
    v.create_tag("Urlaub".into(), String::new()).unwrap();
    let shown = v.restore_preview().unwrap();
    // a sync or the local API adds something while the question is open
    v.create_tag("Arbeit".into(), String::new()).unwrap();

    assert!(!restore(&v, &file, &shown.state).unwrap());
    let names: Vec<String> = v.list_tags().unwrap().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["Urlaub", "Arbeit"]);
    assert_eq!(v.account_count().unwrap(), 0);

    // shown again and confirmed again
    let again = v.restore_preview().unwrap();
    assert_eq!(again.tags, 2);
    assert!(restore(&v, &file, &again.state).unwrap());
    // and that confirmation is used up
    assert!(!restore(&v, &file, &again.state).unwrap());
}

#[test]
fn a_confirmation_does_not_outlive_the_open_vault() {
    let file = path("reopen");
    let open = || Vault::open(file.clone(), vec![7; 32]).unwrap();
    let v = open();
    v.create_tag("Urlaub".into(), String::new()).unwrap();
    drop(v);
    let v = open();
    let shown = v.restore_preview().unwrap().state;
    drop(v);
    assert!(!restore(&open(), &backup(), &shown).unwrap());
}

#[test]
fn a_wrong_password_loses_nothing_after_a_confirmation() {
    let v = fresh("wrong-password");
    v.create_tag("Urlaub".into(), String::new()).unwrap();
    let state = v.restore_preview().unwrap().state;
    let res = v.restore_confirmed_backup(backup(), "falsches Passwort".into(), state.clone());
    assert!(res.is_err());
    // the vault is unchanged, so the confirmation still holds for the next try
    assert_eq!(v.restore_preview().unwrap().state, state);
    assert_eq!(v.list_tags().unwrap().len(), 1);
    // also when the data has changed meanwhile, the password is what is wrong
    v.create_tag("Arbeit".into(), String::new()).unwrap();
    let res = v.restore_confirmed_backup(backup(), "falsches Passwort".into(), state);
    assert!(matches!(res, Err(CoreError::InvalidInput { .. })));
}

/// A new table that stands on its own must be counted or named here as not the user's.
#[test]
fn every_table_without_a_parent_is_classified() {
    const COUNTED: [&str; 1] = ["tags"];
    const NOT_COUNTED: [&str; 7] = [
        "asset_price_fetch",
        "crypto_prices",
        "document_tombstones",
        "mandate_deletions",
        "merchant_logo_cache",
        "sqlite_sequence",
        "sync_log",
    ];
    let v = open("tables");
    let db = v.db().unwrap();
    let mut alone: Vec<String> = db
        .prepare(
            "SELECT name FROM sqlite_master m WHERE type = 'table' AND name NOT LIKE 'sqlite_stat%'
               AND NOT EXISTS (SELECT 1 FROM pragma_foreign_key_list(m.name))",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut known: Vec<String> = (OTHER.iter().map(|t| t.0))
        .chain(COUNTED)
        .chain(NOT_COUNTED)
        .map(Into::into)
        .collect();
    alone.sort();
    known.sort();
    assert_eq!(alone, known);
}
