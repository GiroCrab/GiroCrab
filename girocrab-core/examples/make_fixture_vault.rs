//! Writes a fixture vault for the schema upgrade tests
//! (`girocrab-core/tests/schema_fixtures.rs`): demo data (connections,
//! accounts, categories, rules, bookings), user groups, a manual loan and own
//! merchants, so every table that matters has rows.
//!
//! Usage: cargo run -q -p girocrab-core --example make_fixture_vault
//!
//! The file is named after the schema version it ends up with
//! (`tests/fixtures/vault-v{N}.girocrab`, key = 32 × 0x47). Run it once after
//! every schema bump and commit the new file. Never regenerate or edit an
//! existing fixture: each one stands for vaults written by that version.
use girocrab_core::loans::LoanSetup;
use girocrab_core::models::AccountKind;
use girocrab_core::offline::ManualBookingSetup;
use girocrab_core::vault::Vault;
use rusqlite::Connection;

const KEY: [u8; 32] = [0x47; 32];

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::create_dir_all(&dir).unwrap();
    let tmp = dir.join("vault-new.girocrab");
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", tmp.display()));
    }
    let path = tmp.to_string_lossy().to_string();
    {
        let v = Vault::open(path.clone(), KEY.to_vec()).unwrap();
        assert!(v.seed_demo_data().unwrap() > 0, "demo data not seeded");
        v.set_asset_class_override(
            "isin:IE00B4L5Y983".into(),
            Some(girocrab_core::asset_classification::AssetClass::Equity),
        )
        .unwrap();
        let group = v
            .create_user_group("Fixture-Gruppe".into(), "folder".into())
            .unwrap();
        // the same subgroup name in two groups (#2627)
        let other = v
            .create_user_group("Fixture-Depots".into(), "folder".into())
            .unwrap();
        for parent in [group, other] {
            v.create_user_group_in("Aufgelöst".into(), "archivebox".into(), Some(parent))
                .unwrap();
        }
        v.create_manual_loan(LoanSetup {
            name: "Fixture-Kredit".into(),
            original_cents: Some(1_000_000),
            anchor_date: "2025-01-01".into(),
            anchor_balance_cents: 800_000,
            interest_rate_ppm: Some(39_900),
            match_expr: String::new(),
        })
        .unwrap();
        let offline = v
            .create_offline_loan(
                "Fixture-Offline-Darlehen".into(),
                "EUR".into(),
                100_000,
                50_000,
            )
            .unwrap();
        v.set_loan_conditions(
            offline,
            girocrab_core::loans::LoanConditions {
                interest_rate_ppm: Some(25_000),
                payment_cents: Some(1_500),
                fixed_until: Some("2030-01-31".into()),
                ..Default::default()
            },
        )
        .unwrap();
        v.set_loan_match_expr(offline, "Fixture-Bank".into())
            .unwrap();
        let cash = v
            .create_offline_account(
                "Fixture-Zahlungen".into(),
                AccountKind::Cash,
                "EUR".into(),
                0,
            )
            .unwrap();
        let source = v
            .save_manual_booking(
                cash,
                None,
                ManualBookingSetup {
                    booking_date: "2025-02-01".into(),
                    amount_cents: -1_000,
                    counterparty: "Fixture-Bank".into(),
                    purpose: String::new(),
                    category_id: None,
                    note: String::new(),
                },
            )
            .unwrap();
        v.mirror_offline_loan_payment(source, offline, 800).unwrap();
        // crypto holdings (#1836)
        let crypto = v.create_crypto_account("Fixture-Wallet".into()).unwrap();
        v.save_crypto_position(crypto, None, "BTC".into(), 0.5, Some(30_000.0))
            .unwrap();
        // merchant recognition (#1373): an own merchant and a copy that replaces its original
        v.save_custom_merchant(
            None,
            "Fixture-Händler".into(),
            vec!["fixture laden".into()],
            None,
        )
        .unwrap();
        v.save_custom_merchant(
            None,
            "Fixture-Supermarkt".into(),
            vec!["rewe fixture".into()],
            Some("rewe".into()),
        )
        .unwrap();
    }
    // Compact, leave WAL mode (no -wal/-shm files) and read the version.
    let conn = Connection::open(&tmp).unwrap();
    conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", hex::encode(KEY)))
        .unwrap();
    conn.execute_batch("PRAGMA journal_mode = DELETE; VACUUM;")
        .unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    drop(conn);
    let dest = dir.join(format!("vault-v{version}.girocrab"));
    if dest.exists() {
        let _ = std::fs::remove_file(&tmp);
        panic!("{} exists – fixtures are never regenerated", dest.display());
    }
    std::fs::rename(&tmp, &dest).unwrap();
    println!("{}", dest.display());
}
