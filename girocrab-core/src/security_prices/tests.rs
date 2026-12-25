use std::sync::Arc;

use super::PriceCoverage;
use super::csv::{PriceImportPreview, PriceImportResult};
use crate::error::CoreResult;
use crate::test_support::TempDir;
use crate::vault::Vault;

/// Philip Morris (public test security).
const PM: &str = "US7181721090";

fn open(dir: &TempDir, file: &str) -> Arc<Vault> {
    Vault::open(dir.join(file).to_string_lossy().into(), vec![9; 32]).unwrap()
}

fn vault(label: &str) -> (TempDir, Arc<Vault>) {
    let dir = TempDir::new(label);
    let v = open(&dir, "a.girocrab");
    (dir, v)
}

fn sql(v: &Vault, sql: &str) {
    let db = v.db().unwrap();
    db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    db.execute_batch(sql).unwrap();
}

fn put(v: &Vault, day: &str, micros: i64, currency: &str, source: &str, ms: i64) {
    sql(
        v,
        &format!(
            "INSERT OR REPLACE INTO security_prices
             VALUES ('{PM}', '{day}', {micros}, '{currency}', '{source}', '', {ms})"
        ),
    );
}

fn preview(v: &Vault, file: impl Into<Vec<u8>>, currency: Option<&str>) -> PriceImportPreview {
    v.preview_price_import(PM.into(), file.into(), currency.map(Into::into))
        .unwrap()
}

fn refused(v: &Vault, file: impl Into<Vec<u8>>, currency: Option<&str>) -> String {
    v.preview_price_import(PM.into(), file.into(), currency.map(Into::into))
        .unwrap_err()
        .to_string()
}

/// (new, overwritten, unchanged, rejected)
fn import(v: &Vault, file: impl Into<Vec<u8>>) -> (u32, u32, u32, u32) {
    let r = v
        .import_price_data(PM.into(), file.into(), None, None)
        .unwrap();
    (r.imported, r.overwritten, r.unchanged, r.rejected)
}

/// Replaces the series after the user confirmed what the preview names.
fn replace(v: &Vault, file: &str) -> CoreResult<PriceImportResult> {
    let days = preview(v, file, None).not_in_file;
    v.import_price_data(PM.into(), file.into(), None, Some(days))
}

/// Day, price in millionths, currency and source of every shown price.
fn shown(v: &Vault) -> Vec<(String, i64, String, String)> {
    v.security_price_series(PM.to_lowercase())
        .unwrap()
        .into_iter()
        .map(|p| (p.date, p.price_micros, p.currency, p.source))
        .collect()
}

fn row(day: &str, micros: i64, currency: &str, source: &str) -> (String, i64, String, String) {
    (day.into(), micros, currency.into(), source.into())
}

fn day_file(price: &str) -> String {
    format!("Datum;Kurs;Währung\n2026-01-02;{price};USD\n")
}

#[test]
fn own_format_imports_after_a_dry_run_and_is_idempotent() {
    let (_dir, v) = vault("prices-own");
    let file = "Datum;Kurs;Währung\n05.01.2026;119,10;USD\n\n02.01.2026;1.118,45;USD\n";
    let p = preview(&v, file, None);
    assert_eq!((p.new_prices, p.rejected, p.needs_currency), (2, 0, false));
    assert_eq!(p.date_from.as_deref(), Some("2026-01-02"));
    assert_eq!(p.date_to.as_deref(), Some("2026-01-05"));
    assert!(shown(&v).is_empty(), "a preview stores nothing");

    assert_eq!(import(&v, file), (2, 0, 0, 0));
    let want = [
        row("2026-01-02", 1_118_450_000, "USD", "import"),
        row("2026-01-05", 119_100_000, "USD", "import"),
    ];
    assert_eq!(shown(&v), want);
    assert_eq!(import(&v, file), (0, 0, 2, 0));
    assert_eq!(shown(&v), want);

    let c = v.security_price_coverage(PM.into()).unwrap();
    assert_eq!((c.days, c.date_from), (2, Some("2026-01-02".into())));
    assert_eq!(c.currencies, ["USD"]);
}

#[test]
fn portal_history_takes_close_and_never_guesses_the_currency() {
    let (_dir, v) = vault("prices-portal");
    let file = "Date,Open,High,Low,Close,Adj Close,Volume\n\
                2026-01-02,1,1,1,118.45,99.00,10\n2026-01-05,1,1,1,null,1,10\n";
    assert!(preview(&v, file, None).needs_currency);
    assert!(
        v.import_price_data(PM.into(), file.into(), None, None)
            .is_err(),
        "nothing is imported without a currency"
    );
    let p = preview(&v, file, Some("USD"));
    assert_eq!((p.new_prices, p.rejected), (1, 1));
    assert_eq!(p.issues[0].line, 3);
    assert_eq!(p.samples[0].price_micros, 118_450_000);
}

#[test]
fn unusable_input_is_refused_as_a_whole() {
    let (_dir, v) = vault("prices-refused");
    let file = "Date,Close\n2026-01-02,1\n";
    for isin in ["US7181721091", "", "PM"] {
        assert!(
            v.preview_price_import(isin.into(), file.into(), Some("USD".into()))
                .is_err()
        );
    }
    // pence are not pounds: a subunit is no currency of a CSV
    for currency in ["usd1", "GBp", "GBX"] {
        refused(&v, file, Some(currency));
    }
    for bad in ["", "\n\n", "Foo;Bar\n1;2\n", "Datum\n2026-01-02\n"] {
        refused(&v, bad, Some("USD"));
    }
    assert!(refused(&v, vec![b'x'; 5 * 1024 * 1024 + 1], None).contains("5 MB"));
}

#[test]
fn rejected_rows_name_line_and_reason_without_file_content() {
    let (_dir, v) = vault("prices-reject");
    let file = format!(
        "Datum;ISIN;Kurs;Währung\n\
         2026-01-02;DE0007164600;1,00;USD\n\
         2026-01-02;{PM};1,00;GBX\n\
         2026-01-02;{PM};-1,00;USD\n\
         2026-01-02;{PM};0;USD\n\
         31.02.2026;{PM};1,00;USD\n\
         2999-01-01;{PM};1,00;USD\n\
         2026-01-02x;{PM};1,00;USD\n\
         2026-01-03;{PM}\n\
         2026-01-03;{PM};1,00;USD\n\
         2026-01-03;{PM};2,00;USD\n"
    );
    let p = preview(&v, file, None);
    assert_eq!((p.rejected, p.new_prices, p.duplicates_in_file), (8, 1, 1));
    let lines: Vec<u32> = p.issues.iter().map(|i| i.line).collect();
    assert_eq!(lines, [2, 3, 4, 5, 6, 7, 8, 9]);
    for content in ["DE000", "GBX", "2999", PM] {
        assert!(p.issues.iter().all(|i| !i.reason.contains(content)));
    }
    assert_eq!(p.samples[0].price_micros, 2_000_000, "the later row wins");
}

#[test]
fn slash_dates_follow_the_order_the_file_proves() {
    let (_dir, v) = vault("prices-slash");
    for (days, span) in [
        (
            ["01/02/2026", "01/31/2026"],
            Some(("2026-01-02", "2026-01-31")),
        ),
        (
            ["01/02/2026", "31/01/2026"],
            Some(("2026-01-31", "2026-02-01")),
        ),
        (["01/02/2026", "02/01/2026"], None),
        (["31/01/2026", "01/31/2026"], None),
        // 99 is neither a day nor a month and proves no order
        (["99/01/2026", "01/02/2026"], None),
    ] {
        let file = format!("Date,Close\n{},1.5\n{},2.5\n", days[0], days[1]);
        let p = preview(&v, file, Some("USD"));
        assert_eq!(
            p.date_from.as_deref().zip(p.date_to.as_deref()),
            span,
            "{days:?}"
        );
    }
}

/// The prices read from a file with these values, `None` = rejected.
fn prices(v: &Vault, values: &[&str]) -> Vec<Option<i64>> {
    let mut file = "Datum;Kurs\n".to_string();
    for (i, x) in values.iter().enumerate() {
        file += &format!("2026-01-{:02};{x}\n", i + 1);
    }
    let samples = preview(v, file, Some("EUR")).samples;
    (1..=values.len())
        .map(|d| {
            let day = format!("2026-01-{d:02}");
            samples
                .iter()
                .find(|s| s.date == day)
                .map(|s| s.price_micros)
        })
        .collect()
}

#[test]
fn number_formats() {
    let (_dir, v) = vault("prices-num");
    for (raw, micros) in [
        ("118,45", Some(118_450_000)),
        ("1,234.56", Some(1_234_560_000)),
        ("1.234,56", Some(1_234_560_000)),
        ("1'234.56", Some(1_234_560_000)),
        ("1 234,56", Some(1_234_560_000)),
        ("1,234,567", Some(1_234_567_000_000)),
        ("0.0123456789", Some(12_346)),
        ("0.0000001", None),
        (",5", Some(500_000)),
        ("7", Some(7_000_000)),
        ("1.2.3", None),
        ("1.23,45.6", None),
        ("12.34,5", None),
        ("1e5", None),
        ("+1", None),
        (".", None),
        ("9999999999999", None),
        ("922337203685.4775803", None), // at the end of the number range
        ("٣", None),
    ] {
        assert_eq!(prices(&v, &[raw]), [micros], "{raw}");
    }
}

#[test]
fn a_thousands_separator_is_told_from_the_other_prices_of_the_file() {
    let (_dir, v) = vault("prices-thousands");
    // nothing in the file tells 1234 from 1.234: refused, not guessed (`n.a.` is no hint)
    for file in [
        "1.234",
        "1,234\n2026-01-03;5,678\n2026-01-04;7",
        "1.234\n2026-01-03;n.a.",
    ] {
        let why = refused(&v, format!("Datum;Kurs\n2026-01-02;{file}\n"), Some("EUR"));
        assert!(why.contains("Komma"), "{why}");
    }
    assert_eq!(
        prices(&v, &["1.234", "0.5"]),
        [Some(1_234_000), Some(500_000)]
    );
    assert_eq!(
        prices(&v, &["998,50", "1.234"]),
        [Some(998_500_000), Some(1_234_000_000)]
    );
    assert_eq!(
        prices(&v, &["998.50", "1,234"]),
        [Some(998_500_000), Some(1_234_000_000)]
    );
    // rows that are invalid themselves are no hint
    for row in [
        "31.02.2026;12,50;EUR",
        "02.01.2026;12,50;GBX",
        "02.01.2026;0,00;EUR",
    ] {
        let file = format!("Datum;Kurs;Währung\n{row}\n05.01.2026;1.234;EUR\n");
        assert!(refused(&v, file, None).contains("Komma"), "{row}");
    }
    // the file contradicts itself: only the ambiguous price is rejected
    assert_eq!(
        prices(&v, &["1,5", "1.5", "1.234"]),
        [Some(1_500_000), Some(1_500_000), None]
    );
}

#[test]
fn latin1_bom_and_quotes_are_read_and_broken_bytes_do_not_panic() {
    let (_dir, v) = vault("prices-enc");
    let latin1 = b"Datum;Kurs;W\xE4hrung\n2026-01-02;1,5;USD\n";
    assert_eq!(preview(&v, &latin1[..], None).new_prices, 1);
    let bom = b"\xEF\xBB\xBF\"Date\",\"Close\"\r\n\"2026-01-02\",\"1,234.5\"\r\n";
    let p = preview(&v, &bom[..], Some("USD"));
    assert_eq!(p.samples[0].price_micros, 1_234_500_000);
    // a decimal comma in a file separated by commas, too few fields, faulty quotes
    let fields = "Date,Close\n2026-01-02,1,23\n2026-01-05\n2026-01-06,\"1\"2\n2026-01-07,1\"\n\"2026-01-08\" , \"9.5\"\n";
    let p = preview(&v, fields, Some("USD"));
    assert_eq!((p.new_prices, p.rejected), (1, 4));
    assert_eq!(p.samples[0].price_micros, 9_500_000);
    let broken = "Datum;Kurs\näöüäö;ß\n2026-01-0ä;1\n\"2026-01-02;1\n\u{0};\u{0}\n";
    let p = preview(&v, broken, Some("USD"));
    assert_eq!((p.new_prices, p.rejected), (0, 4));
}

#[test]
fn a_new_import_corrects_the_day_and_leaves_other_sources_alone() {
    let (_dir, v) = vault("prices-correct");
    import(&v, day_file("1,00"));
    let p = preview(&v, day_file("2,00"), None);
    assert_eq!((p.new_prices, p.overwritten), (0, 1));
    assert_eq!(import(&v, day_file("2,00")), (0, 1, 0, 0));
    assert_eq!(shown(&v), [row("2026-01-02", 2_000_000, "USD", "import")]);

    // a typed-in price wins over the file, also over a later import
    put(&v, "2026-01-02", 5_000_000, "USD", "manual", 1);
    import(&v, day_file("3,00"));
    assert_eq!(shown(&v), [row("2026-01-02", 5_000_000, "USD", "manual")]);
    // without it the imported one shows again
    put(&v, "2026-01-02", 0, "USD", "manual", 2);
    assert_eq!(shown(&v), [row("2026-01-02", 3_000_000, "USD", "import")]);
}

#[test]
fn the_strongest_source_of_a_day_is_shown() {
    let (_dir, v) = vault("prices-precedence");
    // from the weakest to the strongest; `zz` stands for a source of a newer version
    for (i, source) in ["zz", "bank", "service", "import", "manual"]
        .into_iter()
        .enumerate()
    {
        put(&v, "2026-01-02", i as i64 + 1, "EUR", source, 9 - i as i64);
        assert_eq!(shown(&v), [row("2026-01-02", i as i64 + 1, "EUR", source)]);
    }
    assert_eq!(v.security_price_coverage(PM.into()).unwrap().days, 1);
}

#[test]
fn a_correction_wins_the_merge_in_both_directions() {
    let dir = TempDir::new("prices-merge");
    let (a, b) = (open(&dir, "a.girocrab"), open(&dir, "b.girocrab"));
    let merge = |to: &Vault, from: &Vault| to.merge_peer_snapshot(from.file_path()).unwrap();
    import(&a, day_file("1,00"));
    merge(&b, &a);
    assert_eq!(shown(&b), shown(&a));

    // b corrects the price although its clock is behind the stored import
    sql(&a, "UPDATE security_prices SET imported_ms = 9000000000000");
    merge(&b, &a);
    import(&b, day_file("2,00"));
    put(&b, "2026-01-05", 7, "USD", "manual", 1);
    merge(&b, &a);
    merge(&a, &b);
    let want = [
        row("2026-01-02", 2_000_000, "USD", "import"),
        row("2026-01-05", 7, "USD", "manual"),
    ];
    assert_eq!((shown(&a), shown(&b)), (want.to_vec(), want.to_vec()));
    assert_eq!(merge(&a, &b).changes, 0, "a repeated merge changes nothing");

    // a removed price stays removed, until a later import brings it back
    put(&a, "2026-01-02", 0, "USD", "import", 9_000_000_000_005);
    merge(&a, &b);
    merge(&b, &a);
    assert_eq!((shown(&a), shown(&b)), (want[1..].into(), want[1..].into()));
    assert_eq!(import(&b, day_file("2,00")), (1, 0, 0, 0));
    merge(&a, &b);
    assert_eq!(shown(&a), want);
}

#[test]
fn imports_of_the_same_moment_end_up_equal_on_both_devices() {
    let dir = TempDir::new("prices-merge-tie");
    let (a, b) = (open(&dir, "a.girocrab"), open(&dir, "b.girocrab"));
    put(&a, "2026-01-02", 5, "EUR", "import", 10);
    put(&b, "2026-01-02", 5, "USD", "import", 10);
    put(&a, "2026-01-05", 9, "EUR", "import", 10);
    put(&b, "2026-01-05", 8, "USD", "import", 10);
    a.merge_peer_snapshot(b.file_path()).unwrap();
    b.merge_peer_snapshot(a.file_path()).unwrap();
    let want = [
        row("2026-01-02", 5, "USD", "import"),
        row("2026-01-05", 9, "EUR", "import"),
    ];
    assert_eq!((shown(&a), shown(&b)), (want.to_vec(), want.to_vec()));
}

#[test]
fn prices_in_another_currency_than_the_position_are_pointed_out() {
    let (_dir, v) = vault("prices-holding");
    let own = |v: &Vault| v.security_holding_currency(PM.into()).unwrap();
    let differs = |v: &Vault| preview(v, day_file("1"), None).differs_from_holding;
    assert_eq!((own(&v), differs(&v)), (None, None));
    sql(
        &v,
        "INSERT INTO accounts(id, group_id, external_ref, name, kind)
         VALUES (901, 1, 'a', 'Depot A', 'depot'), (902, 1, 'b', 'Depot B', 'depot')",
    );
    sql(
        &v,
        &format!(
            "INSERT INTO security_transactions(account_id, external_id, booking_date, isin, currency)
             VALUES (901, 'a', '2026-02-01', '{PM}', 'GBP'),
                    (902, 'b', '2026-02-02', '{PM}', 'CHF')"
        ),
    );
    assert_eq!(differs(&v).as_deref(), Some("CHF"));
    // a deleted account keeps its rows, but they no longer count
    let delete = |v: &Vault, id: i64| {
        sql(
            v,
            &format!("UPDATE accounts SET deleted_ms = 1 WHERE id = {id}"),
        )
    };
    delete(&v, 902);
    assert_eq!(differs(&v).as_deref(), Some("GBP"));
    // what the depot reports counts more than a trade, the newest report most
    sql(
        &v,
        &format!(
            "INSERT INTO depot_observations(account_id, kind, position, currency, source, value_date, observed_ms, value_cents)
             VALUES (901, 'position', '{PM}', 'USD', 'fetch', '2026-01-02', 1, 100),
                    (901, 'position', '{PM}', 'EUR', 'fetch', '2026-01-01', 2, 100),
                    (902, 'position', '{PM}', 'CHF', 'fetch', '2026-01-03', 3, 100)"
        ),
    );
    assert_eq!((own(&v).as_deref(), differs(&v)), (Some("USD"), None));
    delete(&v, 901);
    assert_eq!(own(&v), None);
}

/// 2026-01-02, -05 and -06, 14:30 UTC (09:30 in New York).
const DAYS: &str = "1767364200,1767623400,1767709800";

fn chart(meta: &str, stamps: &str, closes: &str) -> String {
    format!(
        r#"{{"chart":{{"result":[{{"meta":{{{meta}}},"timestamp":[{stamps}],
        "events":{{"dividends":{{"1767364200":{{"amount":1.0}}}}}},
        "indicators":{{"quote":[{{"close":[{closes}]}}],"adjclose":[{{"adjclose":[9,9,9]}}]}}}}],"error":null}}}}"#
    )
}

const NEW_YORK: &str = r#""currency":"USD","symbol":"pm","dataGranularity":"1d","regularMarketTime":1767733200,"gmtoffset":-18000,"exchangeTimezoneName":"America/New_York""#;

#[test]
fn chart_json_reads_closes_and_rejects_days_without_one() {
    let (_dir, v) = vault("prices-json");
    let file = chart(NEW_YORK, DAYS, "118.45,null,119.1");
    let p = preview(&v, file.clone(), None);
    assert!(p.is_json && !p.needs_currency);
    assert_eq!((p.new_prices, p.issues[0].line), (2, 2));
    assert_eq!(p.file_symbol.as_deref(), Some("PM"));
    assert_eq!(import(&v, file), (2, 0, 0, 1));
    assert_eq!(
        shown(&v),
        [
            row("2026-01-02", 118_450_000, "USD", "import"),
            row("2026-01-06", 119_100_000, "USD", "import")
        ],
        "close, not the dividend-adjusted one"
    );
    let units: String = v
        .db()
        .unwrap()
        .query_row("SELECT MAX(units_date) FROM security_prices", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        units, "2026-01-06",
        "the units of the day the file was made"
    );
}

#[test]
fn chart_json_days_are_those_at_the_exchange() {
    let (_dir, v) = vault("prices-json-day");
    let day = |meta: &str, stamp: &str| {
        let file = chart(&format!(r#""currency":"EUR",{meta}"#), stamp, "1");
        preview(&v, file, None).date_from
    };
    // 2026-01-03 23:00 UTC is the 4th in Sydney (+11 h)
    let sydney = day(
        r#""dataGranularity":"1d","exchangeTimezoneName":"Australia/Sydney""#,
        "1767481200",
    );
    assert_eq!(sydney.as_deref(), Some("2026-01-04"));
    // midnight in Berlin on 2026-07-01, in a file saved in winter (+1 h)
    let berlin = day(
        r#""dataGranularity":"1d","gmtoffset":3600,"exchangeTimezoneName":"Europe/Berlin""#,
        "1782856800",
    );
    assert_eq!(berlin.as_deref(), Some("2026-07-01"));
    // the offset of today is no substitute: it is wrong for half of the year
    for zone in [
        "",
        r#","gmtoffset":3600"#,
        r#","exchangeTimezoneName":"Nowhere""#,
    ] {
        let meta = format!(r#""dataGranularity":"1d"{zone}"#);
        assert!(refused(&v, chart(&meta, DAYS, "1,1,1"), Some("EUR")).contains("Zeitzone"));
    }
}

#[test]
fn chart_json_has_to_state_daily_prices() {
    let (_dir, v) = vault("prices-json-weekly");
    for meta in [
        NEW_YORK.replace("1d", "1wk"),
        NEW_YORK.replace("dataGranularity", "x"),
    ] {
        assert!(refused(&v, chart(&meta, DAYS, "1,1,1"), None).contains("Tageskurse"));
    }
}

#[test]
fn chart_json_pence_become_pounds_and_another_chosen_currency_is_refused() {
    let (_dir, v) = vault("prices-json-pence");
    let file = chart(
        r#""currency":"GBp","dataGranularity":"1d","exchangeTimezoneName":"Europe/London""#,
        DAYS,
        "1234.5,1,0",
    );
    let p = preview(&v, file.clone(), Some("GBP"));
    assert_eq!(p.samples[0].price_micros, 12_345_000);
    assert_eq!((p.currencies, p.rejected), (vec!["GBP".to_string()], 1));
    assert!(p.note.contains("GBP"));
    refused(&v, file, Some("EUR"));
    let unnamed = chart(
        r#""dataGranularity":"1d","exchangeTimezoneName":"Europe/London""#,
        DAYS,
        "1,1,1",
    );
    assert!(preview(&v, unnamed.clone(), None).needs_currency);
    assert_eq!(preview(&v, unnamed, Some("EUR")).new_prices, 3);
}

#[test]
fn chart_json_errors_and_broken_answers_say_so() {
    let (_dir, v) = vault("prices-json-err");
    let error = r#"{"chart":{"result":null,"error":{"code":"Not Found","description":"No data"}}}"#;
    assert!(refused(&v, error, None).contains("Kursdienst"));
    for bad in [
        r#"{"chart":{"result":[],"error":null}}"#,
        "{not json",
        r#"{"x":1}"#,
        r#"{"chart":7}"#,
        &chart(NEW_YORK, DAYS, "1,2"),
        &"{\"chart\":".repeat(100_000),
    ] {
        refused(&v, bad, None);
    }
    let odd = chart(NEW_YORK, r#""x",-9e99,9223372036854775807"#, "1,1,1");
    assert_eq!(preview(&v, odd, None).rejected, 3);
    let odd = chart(NEW_YORK, DAYS, r#"-1,1e300,"1""#);
    assert_eq!(preview(&v, odd, None).rejected, 3);
}

#[test]
fn the_symbol_of_a_file_is_shown_but_never_stored() {
    let (_dir, v) = vault("prices-symbol");
    let file = chart(NEW_YORK, DAYS, "1,2,3");
    assert_eq!(
        preview(&v, file.clone(), None).file_symbol.as_deref(),
        Some("PM")
    );
    import(&v, file);
    // a row here would win over the symbol of another device in the merge
    let db = v.db().unwrap();
    let rows: i64 = db
        .query_row("SELECT COUNT(*) FROM security_symbols", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn known_units_are_kept_and_added_to_an_unchanged_price() {
    let (_dir, v) = vault("prices-units-date");
    let units = |v: &Vault| -> String {
        v.db()
            .unwrap()
            .query_row("SELECT units_date FROM security_prices", [], |r| r.get(0))
            .unwrap()
    };
    let json = chart(NEW_YORK, "1767364200", "1.5");
    let made_earlier = json.replace("1767733200", "1767646800");
    assert_eq!(import(&v, day_file("1,5")), (1, 0, 0, 0));
    assert_eq!(units(&v), "");
    assert_eq!(import(&v, json), (0, 0, 1, 0));
    assert_eq!(units(&v), "2026-01-06");
    // the same price from a CSV or an older file says nothing new
    import(&v, day_file("1,5"));
    import(&v, made_earlier);
    assert_eq!(units(&v), "2026-01-06");
}

fn csv(rows: &[(&str, &str)]) -> String {
    rows.iter()
        .fold("Datum;Kurs;Währung\n".into(), |file, (day, price)| {
            file + &format!("2026-01-{day};{price};USD\n")
        })
}

#[test]
fn a_file_in_other_units_only_replaces_the_whole_series() {
    let dir = TempDir::new("prices-units");
    let (v, other) = (open(&dir, "a.girocrab"), open(&dir, "b.girocrab"));
    import(&v, csv(&[("02", "400"), ("05", "404"), ("06", "408")]));
    put(&v, "2026-01-07", 7_000_000, "USD", "manual", 1);
    other.merge_peer_snapshot(v.file_path()).unwrap();
    let before = shown(&v);
    // a reverse split 1:10, and 4:1 in a file that spans all days but leaves out the 5th
    let reverse = csv(&[("05", "4040"), ("06", "4080")]);
    let split = csv(&[("02", "100"), ("06", "102"), ("08", "103")]);
    for file in [&reverse, &split] {
        let p = preview(&v, file.as_str(), None);
        assert_eq!(
            (p.other_units, p.not_in_file.len()),
            (true, 1),
            "one day would be removed"
        );
        assert!(
            v.import_price_data(PM.into(), file.as_str().into(), None, None)
                .is_err()
        );
        assert_eq!(shown(&v), before, "nothing is stored");
    }
    let r = replace(&v, &split).unwrap();
    assert_eq!((r.imported, r.overwritten, r.removed), (1, 2, 1));
    let want = [
        row("2026-01-02", 100_000_000, "USD", "import"),
        row("2026-01-06", 102_000_000, "USD", "import"),
        row("2026-01-07", 7_000_000, "USD", "manual"),
        row("2026-01-08", 103_000_000, "USD", "import"),
    ];
    assert_eq!(shown(&v), want);
    // the other device does not bring the removed day back
    v.merge_peer_snapshot(other.file_path()).unwrap();
    other.merge_peer_snapshot(v.file_path()).unwrap();
    assert_eq!((shown(&v), shown(&other)), (want.to_vec(), want.to_vec()));
    // a file without any price replaces nothing
    let r = replace(&v, &csv(&[("05", "null")])).unwrap();
    assert_eq!((r.removed, shown(&v)), (0, want.to_vec()));
}

#[test]
fn a_file_with_faulty_rows_does_not_replace_the_series() {
    let (_dir, v) = vault("prices-replace-faulty");
    let stored = csv(&[("02", "400"), ("05", "404"), ("06", "408")]);
    import(&v, stored);
    let before = shown(&v);
    // the 5th is in the file: it must not be removed as missing
    let faulty_json = chart(NEW_YORK, DAYS, r#"100,"x",102"#);
    for file in [
        csv(&[("02", "100"), ("05", "1O1"), ("06", "102")]),
        csv(&[("02", "100"), ("05", "0"), ("06", "102")]),
        csv(&[("02", "100"), ("05", "101;"), ("06", "102")]),
        faulty_json,
        // an ISIN with a wrong check digit or none may well mean this security
        format!(
            "Datum;ISIN;Kurs;Währung\n2026-01-02;{PM};100;USD\n2026-01-05;US7181721091;101;USD\n"
        ),
        format!("Datum;ISIN;Kurs;Währung\n2026-01-02;{PM};100;USD\n2026-01-05;;101;USD\n"),
        // without a price, but the day is unreadable
        csv(&[("02", "100"), ("0x", ""), ("06", "102")]),
    ] {
        assert!(replace(&v, &file).is_err());
        assert_eq!(shown(&v), before);
    }
    // a day without a price is normal and counts as missing
    for file in [
        csv(&[("02", "100"), ("05", ""), ("06", "102")]),
        csv(&[("02", "100"), ("05", "null"), ("06", "102")]),
        chart(NEW_YORK, DAYS, "100,null,102"),
        // such a row needs no currency either
        csv(&[("02", "100"), ("06", "102")]) + "2026-01-05;null;\n",
        // another security is none of our business
        format!(
            "Datum;ISIN;Kurs;Währung\n2026-01-02;{PM};100;USD\n2026-01-05;DE0007164600;9;EUR\n2026-01-06;{PM};102;USD\n"
        ),
    ] {
        let r = replace(&v, &file).unwrap();
        assert_eq!((r.rejected, shown(&v).len()), (1, 2));
        put(&v, "2026-01-05", 404_000_000, "USD", "import", 1);
    }
}

#[test]
fn a_price_typed_in_wins_until_its_day_is_deleted() {
    let (_dir, v) = vault("prices-edit");
    let file = "Datum;Kurs;Währung\n2026-01-02;100,5;USD\n2026-01-05;101,5;USD\n";
    import(&v, file);
    let set = |day: &str, micros, currency: &str| {
        v.set_security_price(PM.to_lowercase(), day.into(), micros, currency.into())
    };
    set("2026-01-02", 99_000_000, "USD").unwrap();
    set("2026-01-02", 98_000_000, "USD").unwrap();
    let monday = row("2026-01-05", 101_500_000, "USD", "import");
    let corrected = [
        row("2026-01-02", 98_000_000, "USD", "manual"),
        monday.clone(),
    ];
    assert_eq!(shown(&v), corrected);
    // neither the same file nor a replacement of the series takes the correction back
    import(&v, file);
    replace(&v, file).unwrap();
    assert_eq!(shown(&v), corrected);

    v.delete_security_price(PM.into(), "2026-01-02".into())
        .unwrap();
    assert_eq!(shown(&v), [monday], "imported and typed in are gone");
    assert_eq!(
        import(&v, file),
        (1, 0, 1, 0),
        "an import brings the day back"
    );
    assert_eq!(shown(&v)[0].3, "import");

    for (day, micros, currency) in [
        ("2026-02-30", 1, "USD"),
        ("2999-01-01", 1, "USD"),
        ("2026-01-02", 0, "USD"),
        ("2026-01-02", 1, "GBX"),
    ] {
        assert!(
            set(day, micros, currency).is_err(),
            "{day} {micros} {currency}"
        );
    }
    assert!(
        v.set_security_price("name:btc".into(), "2026-01-02".into(), 1, "EUR".into())
            .is_err()
    );
}

#[test]
fn the_preview_tells_faulty_rows_from_days_without_a_price() {
    let (_dir, v) = vault("prices-faulty");
    let faulty = |last: &str| {
        let file = format!("Datum;Kurs;Währung\n2026-01-02;100,5;USD\n2026-01-05;{last};USD\n");
        preview(&v, file, None).faulty
    };
    assert!(faulty("x"));
    assert!(!faulty("null"));
}

#[test]
fn corrections_and_later_days_need_no_replacement() {
    let (_dir, v) = vault("prices-corrections");
    import(&v, csv(&[("05", "100"), ("06", "10"), ("07", "99")]));
    // one day, whatever the difference; days without a common factor; no common day
    assert_eq!(import(&v, csv(&[("06", "101")])), (0, 1, 0, 0));
    assert_eq!(import(&v, csv(&[("06", "102"), ("07", "9")])), (0, 2, 0, 0));
    assert_eq!(import(&v, csv(&[("08", "50")])), (1, 0, 0, 0));
}

/// Two live depots (901, 903) and a deleted one (902).
fn depots(v: &Vault) {
    sql(
        v,
        "INSERT INTO accounts(id, group_id, external_ref, name, kind, deleted_ms)
         VALUES (901, 1, 'a', 'Depot A', 'depot', NULL), (902, 1, 'b', 'Depot B', 'depot', 1),
                (903, 1, 'c', 'Depot C', 'depot', NULL)",
    );
}

/// A position value of a depot: `quantity` is NULL where the source states none.
#[allow(clippy::too_many_arguments)]
fn observe(
    v: &Vault,
    account: i64,
    position: &str,
    source: &str,
    day: &str,
    ms: i64,
    currency: &str,
    (cents, quantity): (i64, &str),
) {
    sql(
        v,
        &format!(
            "INSERT INTO depot_observations(account_id, kind, position, currency, source, value_date,
                                            observed_ms, value_cents, quantity)
             VALUES ({account}, 'position', '{position}', '{currency}', '{source}', '{day}', {ms}, {cents}, {quantity})"
        ),
    );
}

#[test]
fn the_banks_price_fills_only_days_without_a_stored_price_of_its_currency() {
    let (_dir, v) = vault("series-bank");
    depots(&v);
    put(&v, "2026-01-02", 100_000_000, "EUR", "import", 1);
    put(&v, "2026-01-05", 110_000_000, "USD", "import", 1);
    put(&v, "2026-01-06", 0, "EUR", "import", 1); // removed: no longer known
    for day in ["2026-01-02", "2026-01-05", "2026-01-06"] {
        observe(&v, 901, PM, "fetch", day, 1, "EUR", (30_300, "3"));
    }
    let want = [
        row("2026-01-02", 100_000_000, "EUR", "import"),
        row("2026-01-05", 101_000_000, "EUR", "bank"),
        row("2026-01-05", 110_000_000, "USD", "import"),
        row("2026-01-06", 101_000_000, "EUR", "bank"),
    ];
    assert_eq!(shown(&v), want);
    let c = v.security_price_coverage(PM.into()).unwrap();
    assert_eq!(c.days, 2, "only stored prices count as covered");
}

#[test]
fn bank_prices_stay_out_of_the_span_of_an_imported_series() {
    let (_dir, v) = vault("series-span");
    depots(&v);
    // restated after a 4:1 split, the bank still reported the old units
    put(&v, "2026-01-02", 100_000_000, "USD", "import", 1);
    put(&v, "2026-01-09", 102_000_000, "USD", "import", 1);
    put(&v, "2026-01-06", 101_000_000, "USD", "manual", 1);
    // a typed-in price is no series: it only takes its own day
    put(&v, "2026-01-20", 105_000_000, "USD", "manual", 1);
    for day in ["01", "04", "06", "10", "20", "21"] {
        let day = format!("2026-01-{day}");
        observe(&v, 901, PM, "fetch", &day, 1, "USD", (40_000, "1"));
    }
    // another currency is another line
    observe(&v, 903, PM, "fetch", "2026-01-04", 1, "EUR", (35_000, "1"));
    let want = [
        row("2026-01-01", 400_000_000, "USD", "bank"),
        row("2026-01-02", 100_000_000, "USD", "import"),
        row("2026-01-04", 350_000_000, "EUR", "bank"),
        row("2026-01-06", 101_000_000, "USD", "manual"),
        row("2026-01-09", 102_000_000, "USD", "import"),
        row("2026-01-10", 400_000_000, "USD", "bank"),
        row("2026-01-20", 105_000_000, "USD", "manual"),
        row("2026-01-21", 400_000_000, "USD", "bank"),
    ];
    assert_eq!(shown(&v), want);
}

#[test]
fn a_bank_price_needs_a_fetch_with_quantity_of_a_live_account() {
    let (_dir, v) = vault("series-fetch");
    depots(&v);
    observe(&v, 901, PM, "fetch", "2026-01-02", 1, "EUR", (100, "NULL"));
    observe(&v, 901, PM, "fetch", "2026-01-03", 1, "EUR", (0, "0"));
    observe(&v, 901, PM, "import", "2026-01-04", 1, "EUR", (100, "1"));
    observe(&v, 902, PM, "fetch", "2026-01-05", 1, "EUR", (100, "1"));
    assert_eq!(shown(&v), []);
    // the latest fetch of the day counts, in whichever depot; fractions keep their precision
    observe(&v, 901, PM, "fetch", "2026-01-06", 1, "EUR", (1000, "3"));
    observe(&v, 903, PM, "fetch", "2026-01-06", 2, "EUR", (700, "0.5"));
    observe(&v, 901, PM, "fetch", "2026-01-07", 3, "EUR", (1000, "3"));
    let want = [
        row("2026-01-06", 14_000_000, "EUR", "bank"),
        row("2026-01-07", 3_333_333, "EUR", "bank"),
    ];
    assert_eq!(shown(&v), want);
}

#[test]
fn a_position_without_an_isin_has_the_banks_prices() {
    let (_dir, v) = vault("series-name");
    depots(&v);
    observe(
        &v,
        901,
        "name:foo",
        "fetch",
        "2026-01-02",
        1,
        "EUR",
        (500, "2"),
    );
    let series = v.security_price_series("name:foo".into()).unwrap();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].price_micros, 2_500_000);
}

#[test]
fn trades_are_marks_per_day_direction_and_currency_and_no_part_of_the_series() {
    let (_dir, v) = vault("series-trades");
    depots(&v);
    let trade = |n: i64,
                 account: i64,
                 day: &str,
                 kind: &str,
                 cents: i64,
                 quantity: f64,
                 more: &str| {
        let (currency, deleted) = more.split_once(' ').unwrap();
        sql(
            &v,
            &format!(
                "INSERT INTO security_transactions(account_id, external_id, booking_date, isin,
                     direction, value_cents, quantity, currency, deleted_ms)
                 VALUES ({account}, 't{n}', '{day}', '{PM}', '{kind}', {cents}, {quantity}, '{currency}', {deleted})"
            ),
        );
    };
    // two executions of one day at 10 and 13: 11 on average
    trade(1, 901, "2026-01-02", "buy", 2000, 2.0, "EUR NULL");
    trade(2, 903, "2026-01-02", "buy", 1300, 1.0, "EUR NULL");
    trade(3, 901, "2026-01-02", "buy", 1200, 1.0, "USD NULL");
    trade(4, 901, "2026-01-05", "sell", 1500, 1.0, "EUR NULL");
    // none of these is a trade that counts
    trade(5, 901, "2026-01-06", "dividend", 100, 1.0, "EUR NULL");
    trade(6, 901, "2026-01-06", "buy", 100, 0.0, "EUR NULL");
    trade(7, 901, "2026-01-06", "buy", 100, 1.0, "EUR 5");
    trade(8, 902, "2026-01-06", "buy", 100, 1.0, "EUR NULL");
    let marks: Vec<(String, i64, String, bool)> = v
        .security_trade_marks(PM.to_lowercase())
        .unwrap()
        .into_iter()
        .map(|m| (m.date, m.price_micros, m.currency, m.buy))
        .collect();
    let want = [
        ("2026-01-02".into(), 11_000_000, "EUR".into(), true),
        ("2026-01-02".into(), 12_000_000, "USD".into(), true),
        ("2026-01-05".into(), 15_000_000, "EUR".into(), false),
    ];
    assert_eq!(marks, want);
    assert_eq!(shown(&v), []);
}

#[test]
fn history_start_is_the_first_observation_or_trade_of_any_depot() {
    let (_dir, v) = vault("prices-start");
    let start = |key: &str| v.security_history_start(key.into()).unwrap();
    assert_eq!(start(PM), None);
    sql(
        &v,
        &format!(
            "INSERT INTO accounts(id, group_id, external_ref, name, kind, deleted_ms)
               VALUES (901, 1, 'a', 'A', 'depot', NULL), (902, 1, 'b', 'B', 'depot', NULL), (903, 1, 'c', 'C', 'depot', 1);
             INSERT INTO depot_observations(account_id, kind, position, currency, source, value_date, observed_ms, value_cents)
               VALUES (901, 'position', '{PM}', 'EUR', 'import', '2024-05-03', 1, 100),
                      (901, 'position', '{PM}', 'EUR', 'import', '2023-12-01', 1, 0),
                      (903, 'position', '{PM}', 'EUR', 'import', '2020-01-01', 1, 100);"
        ),
    );
    // the 0 observation and the deleted account are no holding
    assert_eq!(start(PM).as_deref(), Some("2024-05-03"));
    sql(
        &v,
        &format!(
            "INSERT INTO security_transactions(account_id, external_id, booking_date, isin, direction, quantity, deleted_ms)
               VALUES (902, 'a', '2024-01-15', '{PM}', 'buy', 1, NULL),
                      (902, 'b', '2022-01-01', '{PM}', 'buy', 1, 1),
                      (902, 'c', '2019-01-01', '{PM}', 'fee', 0, NULL),
                      (902, 'd', '2019-02-01', '{PM}', 'tax', 0, NULL),
                      (902, 'e', '2019-03-01', '{PM}', 'dividend', 1, NULL),
                      (902, 'f', '2019-04-01', '{PM}', 'sell', 1, NULL);"
        ),
    );
    assert_eq!(start(&PM.to_lowercase()).as_deref(), Some("2024-01-15"));
}

#[test]
fn all_imported_prices_of_one_security_can_be_deleted() {
    let dir = TempDir::new("prices-delete-imported");
    let (a, b) = (open(&dir, "a.girocrab"), open(&dir, "b.girocrab"));
    let merge = |to: &Vault, from: &Vault| to.merge_peer_snapshot(from.file_path()).unwrap();
    let other = "DE0007164600";
    let file = "Datum;Kurs;Währung\n2026-01-02;100,5;USD\n2026-01-05;101,5;USD\n";
    import(&a, file);
    a.import_price_data(other.into(), file.into(), None, None)
        .unwrap();
    a.set_security_price(PM.into(), "2026-01-02".into(), 99_000_000, "USD".into())
        .unwrap();
    merge(&b, &a);

    let stored = |v: &Vault, isin: &str| v.imported_price_coverage(isin.into()).unwrap();
    let days = |v: &Vault, isin: &str| stored(v, isin).days;
    let delete = |v: &Vault| {
        let confirmed = v.imported_price_days(PM.into()).unwrap();
        v.delete_imported_prices(PM.to_lowercase(), confirmed)
    };
    let both = PriceCoverage {
        days: 2,
        date_from: Some("2026-01-02".into()),
        date_to: Some("2026-01-05".into()),
        currencies: vec!["USD".into()],
    };
    assert_eq!(
        stored(&a, PM),
        both,
        "also the day under the typed-in price"
    );
    assert_eq!(delete(&a).unwrap(), 2);
    let typed_in = [row("2026-01-02", 99_000_000, "USD", "manual")];
    assert_eq!(shown(&a), typed_in);
    assert_eq!((days(&a, PM), days(&a, other)), (0, 2));
    assert_eq!(delete(&a).unwrap(), 0);

    // another device does not bring them back, it loses them too
    merge(&a, &b);
    assert_eq!(shown(&a), typed_in);
    merge(&b, &a);
    assert_eq!(shown(&b), typed_in);
    assert_eq!(days(&b, other), 2);

    assert_eq!(import(&a, file), (2, 0, 0, 0));
    assert_eq!(days(&a, PM), 2);
    assert_eq!(shown(&a)[0], typed_in[0]);
}

#[test]
fn a_deletion_of_other_days_than_the_confirmed_ones_writes_nothing() {
    let (_dir, v) = vault("prices-confirmed");
    let two = csv(&[("02", "100"), ("05", "101")]);
    import(&v, two.as_str());
    let replace_as = |file: &str, days: &[&str]| {
        let days = days.iter().map(|d| d.to_string()).collect();
        v.import_price_data(PM.into(), file.into(), None, Some(days))
    };
    let days = || v.imported_price_days(PM.into()).unwrap();
    let confirmed = days();
    assert_eq!(preview(&v, two.as_str(), None).not_in_file.len(), 0);
    let one = csv(&[("02", "100")]);
    assert_eq!(preview(&v, one.as_str(), None).not_in_file, ["2026-01-05"]);

    // meanwhile another device's day arrives
    put(&v, "2026-01-06", 102_000_000, "USD", "import", 1);
    let before = shown(&v);
    // nothing was to be removed, one day, and as many days as now but others
    assert!(replace_as(&two, &[]).is_err());
    assert!(replace_as(&one, &["2026-01-05"]).is_err());
    assert!(replace_as(&one, &["2026-01-05", "2026-01-07"]).is_err());
    assert!(v.delete_imported_prices(PM.into(), confirmed).is_err());
    assert_eq!(shown(&v), before);

    let r = replace_as(&one, &["2026-01-05", "2026-01-06"]).unwrap();
    assert_eq!((r.removed, shown(&v).len()), (2, 1));
    assert_eq!(v.delete_imported_prices(PM.into(), days()).unwrap(), 1);
    assert_eq!(shown(&v), []);
}

#[test]
fn deleting_all_imported_prices_compares_the_days_not_their_number() {
    let (_dir, v) = vault("prices-exchanged-day");
    import(&v, csv(&[("02", "100"), ("05", "101"), ("08", "102")]));
    let coverage = || v.imported_price_coverage(PM.into()).unwrap();
    let (confirmed, seen) = (v.imported_price_days(PM.into()).unwrap(), coverage());
    // a merge takes the 5th away and brings the 6th
    put(&v, "2026-01-05", 0, "USD", "import", 9);
    put(&v, "2026-01-06", 101_000_000, "USD", "import", 9);
    assert_eq!(coverage(), seen, "same number, span and currency");
    let before = shown(&v);
    assert!(v.delete_imported_prices(PM.into(), confirmed).is_err());
    assert_eq!(shown(&v), before);
}
