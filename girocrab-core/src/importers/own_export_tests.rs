//! GiroCrab's own CSV export read back in ([`super::own_export`], #4444).

use std::sync::Arc;

use crate::export::{BookingCsvRequest, ExportCsvColumns};
use crate::importers::moneymoney_import::parse_csv_export;
use crate::models::{AccountKind, BookingFilter};
use crate::vault::Vault;

const IBAN: &str = "DE02120300000000202051";

fn vault() -> (crate::test_support::TempDir, Arc<Vault>, i64) {
    let dir = crate::test_support::TempDir::new("own-export");
    let path = dir.join("v.db").to_string_lossy().into_owned();
    let v = Vault::open(path, vec![5u8; 32]).unwrap();
    let id = v
        .create_offline_account("Haushalt".into(), AccountKind::Checking, "EUR".into(), 0)
        .unwrap();
    (dir, v, id)
}

fn add(v: &Vault, account: i64, texts: [&str; 3], date: &str, cents: i64) -> i64 {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency,
                                  counterparty, counterparty_iban, purpose)
         VALUES (?1, 'x' || (SELECT count(*) FROM transactions), ?2, ?3, 'EUR', ?4, ?5, ?6)",
        rusqlite::params![account, date, cents, texts[0], texts[1], texts[2]],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn export(v: &Vault, account: i64, iban: bool) -> Vec<u8> {
    let request = BookingCsvRequest {
        filter: BookingFilter {
            account_ids: vec![account],
            ..Default::default()
        },
        columns: ExportCsvColumns {
            category: true,
            note: true,
            iban,
            bank: iban,
            value_date: iban,
            tags: iban,
            running_balance: iban,
            daily_balance: iban,
        },
        current_balance: iban,
        ..Default::default()
    };
    v.export_booking_csv(request).unwrap().text.into_bytes()
}

/// Everything an import could change on the bookings.
fn content(v: &Vault) -> Vec<String> {
    let db = v.db().unwrap();
    let mut q = db
        .prepare(
            "SELECT t.id || '|' || t.counterparty || '|' || t.counterparty_iban || '|' || t.purpose
                    || '|' || t.amount_cents || '|' || t.note || '|' || IFNULL(c.name, '')
               FROM transactions t LEFT JOIN categories c ON c.id = t.category_id ORDER BY t.id",
        )
        .unwrap();
    let rows = q.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

#[test]
fn an_unchanged_export_finds_every_booking_again() {
    let (_dir, v, id) = vault();
    let shop = add(
        &v,
        id,
        ["REWE SAGT DANKE 1234", "", "Karte 1\nZeile 2"],
        "2026-01-02",
        -1_500,
    );
    add(
        &v,
        id,
        ["REWE SAGT DANKE 1234", "", "Karte 1\nZeile 2"],
        "2026-01-02",
        -1_500,
    );
    add(
        &v,
        id,
        ["Erika Beispiel", IBAN, "Miete Januar"],
        "2026-01-03",
        -70_000,
    );
    add(&v, id, ["", "", "+Zinsen\nzweite Zeile"], "2026-01-04", 12);
    add(&v, id, ["=Laden", "", "Einkauf"], "2026-01-05", -900);
    {
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO categories(name) VALUES ('Apps/Spiele: neu')",
            [],
        )
        .unwrap();
        db.execute(
            "UPDATE transactions SET category_id = last_insert_rowid(), category_source = 'manual',
                    note = '-10 % Rabatt' WHERE id = ?1",
            [shop],
        )
        .unwrap();
    }
    let before = content(&v);
    for iban in [false, true] {
        let data = export(&v, id, iban);
        let p = v
            .preview_moneymoney_import(data.clone(), "export.csv".into(), Some(id))
            .unwrap();
        assert_eq!(
            (p.total_rows, p.new_bookings),
            (5, 0),
            "IBAN column: {iban}"
        );
        assert_eq!(p.detected_categories, ["Apps/Spiele: neu"]);
        let r = v
            .import_moneymoney_data(data, "export.csv".into(), Some(id), true, true)
            .unwrap();
        assert_eq!((r.imported, r.categories_created), (0, 0));
        assert_eq!(content(&v), before, "IBAN column: {iban}");
    }
}

#[test]
fn the_lines_of_a_split_booking_are_one_booking() {
    let (_dir, v, id) = vault();
    let split = add(&v, id, ["Markt", "", "Einkauf"], "2026-01-02", -3_000);
    add(&v, id, ["Markt", "", "Einkauf"], "2026-01-02", -1_000);
    {
        let db = v.db().unwrap();
        for (at, cents) in [-1_000, -2_000].into_iter().enumerate() {
            db.execute(
                "INSERT INTO transaction_splits(uuid, transaction_id, position, amount_cents, note)
                 VALUES (?1, ?2, ?3, ?4, '')",
                rusqlite::params![format!("part-{at}"), split, at as i64, cents],
            )
            .unwrap();
        }
    }
    let data = export(&v, id, false);
    let r = v
        .import_moneymoney_data(data, "export.csv".into(), Some(id), true, true)
        .unwrap();
    assert_eq!((r.total_rows, r.imported), (2, 0));
}

#[test]
fn a_booking_that_is_not_here_is_imported_with_its_own_texts() {
    let (_dir, v, id) = vault();
    add(
        &v,
        id,
        ["Erika Beispiel", IBAN, "Miete Januar"],
        "2026-01-03",
        -70_000,
    );
    let data = export(&v, id, true);
    let (_dir2, other, target) = vault();
    // same day and amount, another payee: no twin
    add(
        &other,
        target,
        ["Max Muster", "", "Miete"],
        "2026-01-03",
        -70_000,
    );
    let r = other
        .import_moneymoney_data(data, "export.csv".into(), Some(target), true, true)
        .unwrap();
    assert_eq!(r.imported, 1);
    let stored = content(&other);
    assert!(
        stored[1].contains(&format!("|Erika Beispiel|{IBAN}|Miete Januar|")),
        "{stored:?}"
    );
}

#[test]
fn other_exports_keep_their_columns() {
    let rows = parse_csv_export(
        "Datum;Wertstellung;Kategorie;Name;Verwendungszweck;Konto;Bank;Betrag;Währung\n\
         02.01.2026;02.01.2026;Haus/Garten;Markt;Einkauf;DE02120300000000202051;BYLADEM1001;-1,00;EUR\n",
    )
    .unwrap();
    assert_eq!(rows[0].iban, IBAN);
    assert_eq!(rows[0].bic, "BYLADEM1001");
    assert_eq!(rows[0].category_path(), ["Haus", "Garten"]);
}
