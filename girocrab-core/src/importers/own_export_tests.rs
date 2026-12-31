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
    export_with(v, account, iban, Default::default())
}

fn export_with(v: &Vault, account: i64, iban: bool, order: BookingCsvRequest) -> Vec<u8> {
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
        ..order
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
                        || '|' || t.category_source || '|' || IFNULL(t.rule_id, '')
               FROM transactions t LEFT JOIN categories c ON c.id = t.category_id ORDER BY t.id",
        )
        .unwrap();
    let rows = q.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

#[test]
fn an_unchanged_export_finds_every_booking_again() {
    let (_dir, v, id) = vault();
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
    let shop = add(&v, id, ["=Laden", "", "Einkauf"], "2026-01-05", -900);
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
    split_into(&v, split, &[-1_000, -2_000]);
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
    // the columns of the own export, but with German dates: „Konto“ is the counterparty's
    let rows = parse_csv_export(&format!(
        "Datum;Konto;Name;Verwendungszweck;Betrag;Währung\n02.01.2026;{IBAN};Markt;Einkauf;-1,00;EUR\n"
    ))
    .unwrap();
    assert_eq!(rows[0].iban, IBAN);
}

/// A category from a rule, and a note.
fn categorise(v: &Vault, booking: i64, name: &str) {
    let db = v.db().unwrap();
    db.execute("INSERT INTO categories(name) VALUES (?1)", [name])
        .unwrap();
    let category = db.last_insert_rowid();
    db.execute(
        "INSERT INTO rules(name, category_id, pattern) VALUES (?1, ?2, 'x')",
        rusqlite::params![name, category],
    )
    .unwrap();
    db.execute(
        "UPDATE transactions SET category_id = ?2, category_source = 'rule', rule_id = ?3, note = ?4
          WHERE id = ?1",
        rusqlite::params![booking, category, db.last_insert_rowid(), name],
    )
    .unwrap();
}

fn import(v: &Vault, account: i64, data: Vec<u8>) -> u32 {
    v.import_moneymoney_data(data, "export.csv".into(), Some(account), true, true)
        .unwrap()
        .imported
}

/// Lines of the export's shape, all of one day.
fn file(lines: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut text = String::from("Datum;Konto;Name;Verwendungszweck;Kategorie;Betrag;Währung\r\n");
    for (name, purpose, amount) in lines {
        text.push_str(&format!(
            "2026-01-02;Haushalt;{name};{purpose};;{amount};EUR\r\n"
        ));
    }
    text.into_bytes()
}

#[test]
fn another_purpose_is_another_booking() {
    for only_new in [false, true] {
        let (_dir, v, id) = vault();
        add(&v, id, ["Max", "", "Essen"], "2026-01-02", -5_000);
        let mut lines = vec![("Max", "Kino", "-50,00")];
        if !only_new {
            lines.push(("Max", "Essen", "-50,00"));
        }
        assert_eq!(import(&v, id, file(&lines)), 1);
        let stored = content(&v);
        assert_eq!(stored.len(), 2);
        assert!(
            stored[0].contains("|Essen|") && stored[1].contains("|Kino|"),
            "{stored:?}"
        );
    }
}

#[test]
fn a_first_line_does_not_take_the_booking_of_a_whole_purpose() {
    let (_dir, v, id) = vault();
    add(&v, id, ["Max", "", "Essen\nmit Anna"], "2026-01-02", -5_000);
    let lines = [
        ("Max", "Essen", "-50,00"),
        ("Max", "Essen mit Anna", "-50,00"),
    ];
    assert_eq!(import(&v, id, file(&lines)), 1);
    let stored = content(&v);
    assert!(stored[1].contains("|Essen|"), "{stored:?}");
}

#[test]
fn bookings_exported_alike_never_swap_their_category() {
    for (newest_first, first_line_only) in [(false, true), (true, true), (true, false)] {
        let (_dir, v, id) = vault();
        for (n, text) in ["Einkauf\nBeleg 1", "Einkauf\nBeleg 2"]
            .into_iter()
            .enumerate()
        {
            let booking = add(&v, id, ["Markt", "", text], "2026-01-02", -1_000);
            categorise(&v, booking, &format!("Kategorie {n}"));
        }
        let before = content(&v);
        let order = BookingCsvRequest {
            newest_first,
            first_line_only,
            ..Default::default()
        };
        assert_eq!(import(&v, id, export_with(&v, id, false, order)), 0);
        assert_eq!(content(&v), before, "newest first: {newest_first}");
    }
}

#[test]
fn bookings_that_differ_only_in_their_reference_are_both_found() {
    let (_dir, v, id) = vault();
    for reference in ["REF-A", "REF-B"] {
        // the purpose still names the reference of an older import
        let booking = add(
            &v,
            id,
            ["Max", IBAN, "Rate EREF: ALT-1"],
            "2026-01-02",
            -1_000,
        );
        v.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET end_to_end_id = ?2 WHERE id = ?1",
                rusqlite::params![booking, reference],
            )
            .unwrap();
    }
    for iban in [false, true] {
        assert_eq!(import(&v, id, export(&v, id, iban)), 0);
    }
}

/// The first lines are equal, one is the whole purpose of the other booking.
#[test]
fn a_shortened_purpose_never_brings_the_category_of_another_booking() {
    for newest_first in [false, true] {
        let (_dir, v, id) = vault();
        for (n, text) in ["Einkauf\nBeleg 2", "Einkauf"].into_iter().enumerate() {
            let booking = add(&v, id, ["Markt", "", text], "2026-01-02", -1_000);
            categorise(&v, booking, &format!("Kategorie {n}"));
        }
        let before = content(&v);
        let order = BookingCsvRequest {
            newest_first,
            ..Default::default()
        };
        assert_eq!(import(&v, id, export_with(&v, id, false, order)), 0);
        assert_eq!(content(&v), before, "newest first: {newest_first}");
    }
}

/// The stored import key can come from other texts than the booking has now.
#[test]
fn an_older_import_key_does_not_decide_which_booking_it_is() {
    let (_dir, v, id) = vault();
    for (n, text) in ["Rate A MREF: M-1", "Rate B MREF: M-2"]
        .into_iter()
        .enumerate()
    {
        let booking = add(&v, id, ["Max", IBAN, text], "2026-01-02", -1_000);
        categorise(&v, booking, &format!("Kategorie {n}"));
        v.db()
            .unwrap()
            .execute(
                "UPDATE transactions SET import_fp = ?2 WHERE id = ?1",
                rusqlite::params![booking, format!("key-{n}")],
            )
            .unwrap();
    }
    let before = content(&v);
    for (newest_first, iban) in [(false, false), (true, false), (true, true)] {
        let order = BookingCsvRequest {
            newest_first,
            ..Default::default()
        };
        assert_eq!(import(&v, id, export_with(&v, id, iban, order)), 0);
        assert_eq!(content(&v), before, "newest first: {newest_first}");
    }
}

/// The list and the export name a purchase after the security, not after the bank's text.
#[test]
fn a_security_purchase_is_found_by_the_name_of_the_security() {
    let (_dir, v, id) = vault();
    let text = "Muster Welt ETF (Dist) 1.5 Stk";
    let booking = add(&v, id, ["Depotbank", "", text], "2026-01-02", -10_000);
    v.db()
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO categories(name) VALUES ('Sparen & Anlegen');
             INSERT INTO categories(name, parent_id) VALUES ('Wertpapieranlage', last_insert_rowid());
             UPDATE transactions SET category_id = last_insert_rowid(), category_source = 'rule'
              WHERE id = {booking};"
        ))
        .unwrap();
    // the role such a category gets from schema step 86 or an import
    Vault::seed_investment_roles(&v.db().unwrap()).unwrap();
    let before = content(&v);
    let data = export(&v, id, false);
    let csv = String::from_utf8(data.clone()).unwrap();
    assert!(csv.contains(";Muster Welt ETF (Dist);"), "{csv}");
    assert_eq!(import(&v, id, data), 0);
    assert_eq!(content(&v), before);
}

/// The file fills an empty category, it never replaces one or takes it from its rule.
#[test]
fn a_booking_found_again_keeps_the_category_it_has_now() {
    let (_dir, v, id) = vault();
    let booking = add(&v, id, ["Markt", "", "Einkauf"], "2026-01-02", -1_000);
    categorise(&v, booking, "Früher");
    let data = export(&v, id, false);
    categorise(&v, booking, "Heute");
    let now = content(&v);
    assert_eq!(import(&v, id, data.clone()), 0);
    assert_eq!(content(&v), now);

    let (_dir2, other, target) = vault();
    add(
        &other,
        target,
        ["Markt", "", "Einkauf"],
        "2026-01-02",
        -1_000,
    );
    assert_eq!(import(&other, target, data), 0);
    assert!(
        content(&other)[0].contains("|Früher|"),
        "{:?}",
        content(&other)
    );
}

/// The first line of one booking can be the whole purpose of another one.
#[test]
fn shortened_purposes_that_look_like_whole_ones_find_their_bookings() {
    for first_line_only in [false, true] {
        let (_dir, v, id) = vault();
        for text in ["Essen\nmit Anna", "Essen mit Anna\nmit Bob"] {
            add(&v, id, ["Max", "", text], "2026-01-02", -5_000);
        }
        let order = BookingCsvRequest {
            first_line_only,
            ..Default::default()
        };
        assert_eq!(import(&v, id, export_with(&v, id, false, order)), 0);
    }
}

/// The guard against formulas goes, an apostrophe of the text stays.
#[test]
fn texts_that_look_like_formulas_come_back_as_they_were() {
    let (_dir, v, id) = vault();
    for (n, text) in ["=1+1", "'=1+1", "''-x", "'normal"].into_iter().enumerate() {
        let booking = add(
            &v,
            id,
            ["Max", "", "Zweck"],
            &format!("2026-01-0{}", n + 1),
            -100,
        );
        categorise(&v, booking, text);
    }
    let data = export(&v, id, false);
    assert_eq!(import(&v, id, data.clone()), 0);
    let (_dir2, other, target) = vault();
    assert_eq!(import(&other, target, data), 4);
    let texts = |v: &Vault| -> Vec<String> {
        let db = v.db().unwrap();
        let mut q = db
            .prepare(
                "SELECT c.name || '|' || t.note FROM transactions t JOIN categories c
                     ON c.id = t.category_id ORDER BY t.booking_date",
            )
            .unwrap();
        let rows = q.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    };
    assert_eq!(texts(&other), texts(&v));
}

/// Next to a split booking a line of the same text and amount can be one of its parts.
#[test]
fn a_booking_never_takes_the_category_of_a_part() {
    for newest_first in [false, true] {
        let (_dir, v, id) = vault();
        add(&v, id, ["Markt", "", "Einkauf"], "2026-01-02", -1_000);
        let split = add(&v, id, ["Markt", "", "Einkauf"], "2026-01-02", -2_000);
        split_into(&v, split, &[-1_000, -1_000]);
        v.db()
            .unwrap()
            .execute_batch(
                "INSERT INTO categories(name) VALUES ('Garten');
                 UPDATE transaction_splits
                    SET category_id = last_insert_rowid(), note = 'Teil ' || position;",
            )
            .unwrap();
        let before = content(&v);
        let order = BookingCsvRequest {
            newest_first,
            ..Default::default()
        };
        let data = export_with(&v, id, false, order);
        let p = v
            .preview_moneymoney_import(data.clone(), "export.csv".into(), Some(id))
            .unwrap();
        // the preview names the categories of the file, also those no booking takes
        assert_eq!(
            (p.new_bookings, p.detected_categories),
            (0, vec!["Garten".into()])
        );
        assert_eq!(import(&v, id, data), 0);
        assert_eq!(content(&v), before, "newest first: {newest_first}");
    }
}

/// Two lines are one split booking only in the same currency.
#[test]
fn a_line_in_another_currency_is_no_part_of_a_split_booking() {
    let (_dir, v, id) = vault();
    let split = add(&v, id, ["Markt", "", "Einkauf"], "2026-01-02", -3_000);
    split_into(&v, split, &[-1_000, -2_000]);
    let text = "Datum;Konto;Name;Verwendungszweck;Betrag;Währung\r\n\
                2026-01-02;Haushalt;Markt;Einkauf;-10,00;EUR\r\n\
                2026-01-02;Haushalt;Markt;Einkauf;-20,00;USD\r\n";
    assert_eq!(import(&v, id, text.as_bytes().to_vec()), 2);
}

/// An export filtered by a category can hold one part of a split booking. Nothing tells it from
/// a payment of its own, so it stays a visible new booking.
#[test]
fn a_single_part_of_a_split_booking_is_not_swallowed() {
    let (_dir, v, id) = vault();
    let split = add(&v, id, ["Markt", "", "Einkauf"], "2026-01-02", -3_000);
    split_into(&v, split, &[-1_000, -2_000]);
    assert_eq!(import(&v, id, file(&[("Markt", "Einkauf", "-10,00")])), 1);
}

fn split_into(v: &Vault, booking: i64, parts: &[i64]) {
    let db = v.db().unwrap();
    for (at, cents) in parts.iter().enumerate() {
        db.execute(
            "INSERT INTO transaction_splits(uuid, transaction_id, position, amount_cents, note)
             VALUES (?1, ?2, ?3, ?4, '')",
            rusqlite::params![format!("part-{at}"), booking, at as i64, cents],
        )
        .unwrap();
    }
}
