use std::sync::Arc;

use super::*;
use crate::export::PrintReportDirection;
use crate::models::{AccountKind, BookingFilter, TransactionSplitInput};
use crate::offline::ManualBookingSetup;
use crate::test_support::TempDir;

/// Two cash accounts: "Giro" with salary, groceries and a grocery refund, "Kasse" with one
/// expense.
struct Fixture {
    _dir: TempDir,
    vault: Arc<Vault>,
    giro: i64,
    kasse: i64,
    salary: i64,
    groceries: i64,
    refund: i64,
    cash: i64,
    food: i64,
}

fn fixture() -> Fixture {
    let dir = TempDir::new("print-report");
    let vault = Vault::open(dir.join("v.db").display().to_string(), vec![7; 32]).unwrap();
    let giro = vault
        .create_offline_account("Giro".into(), AccountKind::Cash, "EUR".into(), 0)
        .unwrap();
    let kasse = vault
        .create_offline_account("Kasse".into(), AccountKind::Cash, "EUR".into(), 0)
        .unwrap();
    let food = vault
        .create_category("Lebensmittel".into(), None, String::new(), String::new())
        .unwrap();
    let save = |account, day: &str, counterparty: &str, amount_cents, category_id| {
        vault
            .save_manual_booking(
                account,
                None,
                ManualBookingSetup {
                    booking_date: day.into(),
                    amount_cents,
                    counterparty: counterparty.into(),
                    purpose: String::new(),
                    category_id,
                    note: String::new(),
                },
            )
            .unwrap()
    };
    let salary = save(giro, "2025-03-01", "Arbeitgeber", 250_000, None);
    let groceries = save(giro, "2025-03-02", "Supermarkt", -4_599, Some(food));
    // a refund in a spending category lowers the expenses (ADR 0003), it is no income
    let refund = save(giro, "2025-03-03", "Supermarkt", 1_000, Some(food));
    let cash = save(kasse, "2025-03-04", "Bäcker", -350, None);
    Fixture {
        _dir: dir,
        vault,
        giro,
        kasse,
        salary,
        groceries,
        refund,
        cash,
        food,
    }
}

fn request(filter: BookingFilter, ids: Option<Vec<i64>>) -> BookingPrintRequest {
    BookingPrintRequest {
        filter,
        booking_ids: ids,
        title: "Übersicht".into(),
        period_label: "März 2025".into(),
        generated_date: "2025-04-01".into(),
        generated_time: "21:45".into(),
        ..Default::default()
    }
}

fn amount(text: &str) -> String {
    format!("<td class=\"amount\">{text}\u{a0}€</td>")
}

#[test]
fn prints_the_ticked_bookings_of_the_filter() {
    let f = fixture();
    let giro_only = BookingFilter {
        account_ids: vec![f.giro],
        ..Default::default()
    };
    // `cash` is ticked but outside the filter; `limit` of the list is ignored
    let mut filter = giro_only.clone();
    filter.limit = 1;
    let report = f
        .vault
        .print_booking_report(request(filter, Some(vec![f.salary, f.refund, f.cash])))
        .unwrap();
    assert_eq!(report.booking_count, 2);
    assert_eq!(report.account_ids, vec![f.giro]);
    assert_eq!(
        (report.first_day.as_str(), report.last_day.as_str()),
        ("2025-03-01", "2025-03-03")
    );
    assert_eq!(report.title, "Übersicht");
    assert_eq!(report.period_label, "März 2025");
    assert!(report.html.contains("<h1>Übersicht</h1>"));
    assert!(report.html.contains("März 2025 · 2 Buchungen"));
    assert!(report.html.contains("Erstellt am 01.04.2025 um 21:45 Uhr"));
    assert!(report.html.contains("Arbeitgeber"));
    assert!(!report.html.contains("Bäcker"));

    // None prints everything the filter matches
    let all = f
        .vault
        .print_booking_report(request(giro_only, None))
        .unwrap();
    assert_eq!(all.booking_count, 3);
}

#[test]
fn an_empty_selection_prints_no_bookings() {
    let f = fixture();
    let report = f
        .vault
        .print_booking_report(request(BookingFilter::default(), Some(Vec::new())))
        .unwrap();
    assert_eq!(report.booking_count, 0);
    assert!(report.account_ids.is_empty());
    assert_eq!(
        (report.first_day.as_str(), report.last_day.as_str()),
        ("", "")
    );
    assert!(report.html.contains("Keine Buchungen ausgewählt."));
}

#[test]
fn the_count_follows_the_direction_of_the_printout() {
    let f = fixture();
    let mut req = request(BookingFilter::default(), None);
    req.options.direction = PrintReportDirection::Expenses;
    let report = f.vault.print_booking_report(req).unwrap();
    assert_eq!(report.booking_count, 2);
    assert!(report.html.contains("Nur Ausgaben · 2 Buchungen"));
    // the filename still covers every selected booking (as the Swift export does)
    assert_eq!(report.account_ids, vec![f.giro, f.kasse]);
    assert_eq!(report.last_day, "2025-03-04");
}

#[test]
fn totals_count_each_booking_by_the_role_of_its_category() {
    let f = fixture();
    let report = f
        .vault
        .print_booking_report(request(
            BookingFilter {
                account_ids: vec![f.giro],
                ..Default::default()
            },
            None,
        ))
        .unwrap();
    let h = &report.html;
    assert!(h.contains(&format!("<td>Einnahmen</td>{}", amount("2.500,00"))));
    // −45,99 € groceries + 10,00 € refund
    assert!(h.contains(&format!("<td>Ausgaben</td>{}", amount("\u{2212}35,99"))));
    // merchant name, else counterparty; the category path
    assert!(h.contains("<td class=\"category\">Lebensmittel</td>"));
}

#[test]
fn a_split_booking_under_a_category_filter_prints_its_share() {
    let f = fixture();
    let home = f
        .vault
        .create_category("Haushalt".into(), None, String::new(), String::new())
        .unwrap();
    let split = |category_id, amount_cents| TransactionSplitInput {
        uuid: None,
        category_id: Some(category_id),
        amount_cents,
        note: String::new(),
    };
    f.vault
        .set_transaction_splits(
            f.groceries,
            vec![split(f.food, -1_599), split(home, -3_000)],
        )
        .unwrap();
    let report = f
        .vault
        .print_booking_report(request(
            BookingFilter {
                category_id: Some(f.food),
                include_subcategories: true,
                ..Default::default()
            },
            None,
        ))
        .unwrap();
    let h = &report.html;
    assert_eq!(report.booking_count, 2, "groceries and the refund");
    // the narrowed share stands for the booking, without its part lines
    assert!(!h.contains("<tr class=\"split-booking\">"));
    assert!(h.contains("\u{2212}15,99\u{a0}€"));
    assert!(h.contains("<div class=\"split-of\">von \u{2212}45,99\u{a0}€</div>"));
    // −15,99 € share + 10,00 € refund
    assert!(h.contains(&format!("<td>Ausgaben</td>{}", amount("\u{2212}5,99"))));

    // without the filter the whole booking prints with its parts
    let whole = f
        .vault
        .print_booking_report(request(BookingFilter::default(), Some(vec![f.groceries])))
        .unwrap();
    assert!(whole.html.contains("<tr class=\"split-booking\">"));
    assert!(whole.html.contains("<td class=\"category\">Haushalt</td>"));
    assert!(!whole.html.contains("<div class=\"split-of\">"));
}

#[test]
fn daily_balances_cover_each_printed_account_and_all_of_them() {
    let f = fixture();
    let mut req = request(BookingFilter::default(), None);
    let plain = f.vault.print_booking_report(req.clone()).unwrap();
    assert!(!plain.html.contains("Tagessaldo"));

    req.options.show_daily_balance = true;
    let report = f.vault.print_booking_report(req).unwrap();
    assert!(report.html.contains("Tagessaldo (alle Konten)"));
    assert!(report.html.contains("<td class=\"amount balance\">"));

    let rows: Vec<PrintReportRow> = [(f.giro, "2025-03-01"), (f.kasse, "2025-03-04")]
        .into_iter()
        .map(|(account_id, date)| PrintReportRow {
            account_id,
            date: date.into(),
            ..Default::default()
        })
        .collect();
    let balances = daily_balances(&f.vault.db().unwrap(), &rows).unwrap();
    let mut keys: Vec<i64> = balances.keys().copied().collect();
    keys.sort_unstable();
    assert_eq!(keys, vec![0, f.giro, f.kasse]);
    let on = |key: i64, day: &str| balances[&key].get(day).copied();
    assert_eq!(on(f.giro, "2025-03-04"), Some(250_000 - 4_599 + 1_000));
    assert_eq!(on(f.kasse, "2025-03-04"), Some(-350));
    assert_eq!(on(0, "2025-03-04"), Some(250_000 - 4_599 + 1_000 - 350));
    assert_eq!(on(f.giro, "2025-03-01"), Some(250_000));
    assert_eq!(
        on(0, "2025-02-28"),
        None,
        "from the earliest printed day on"
    );
    assert!(balances[&0].contains_key(&crate::dates::today_iso()));
}

#[test]
fn a_statement_titles_its_account_and_the_bookings_period() {
    let f = fixture();
    f.vault
        .set_account_owner(f.giro, "Erika Muster".into())
        .unwrap();
    let mut req = request(
        BookingFilter {
            account_ids: vec![f.giro],
            ..Default::default()
        },
        Some(vec![f.salary, f.groceries]),
    );
    req.options.statement_style = true;
    req.filter_notes = vec!["Konto Giro".into(), "Nur Ausgaben".into()];
    let report = f.vault.print_booking_report(req.clone()).unwrap();
    assert_eq!(report.title, "Giro");
    assert_eq!(report.period_label, "01.03.2025 – 02.03.2025");
    let h = &report.html;
    assert!(h.contains("<h1>Giro</h1>"));
    assert!(h.contains("<p class=\"owner\">Erika Muster</p>"));
    assert!(h.contains("01.03.2025 – 02.03.2025 · Nur Ausgaben · 2 Umsätze"));
    assert!(!h.contains("Konto Giro"));
    // opening and closing balance come from the daily balances
    assert!(h.contains("<div class=\"bal-amount\">0,00\u{a0}€</div>"));
    assert!(h.contains("<div class=\"bal-amount\">2.454,01\u{a0}€</div>"));

    // several accounts, one day
    req.filter = BookingFilter::default();
    req.booking_ids = Some(vec![f.cash]);
    let one_day = f.vault.print_booking_report(req.clone()).unwrap();
    assert_eq!(one_day.period_label, "04.03.2025");
    req.booking_ids = Some(vec![f.refund, f.cash]);
    let several = f.vault.print_booking_report(req.clone()).unwrap();
    assert_eq!(several.title, "Umsätze");
    let english = crate::i18n::with_language(crate::i18n::Lang::En, || {
        f.vault.print_booking_report(req.clone()).unwrap()
    });
    assert_eq!(english.title, "Transactions");
    assert_eq!(several.period_label, "03.03.2025 – 04.03.2025");
    assert!(several.html.contains("Konto Giro"));
}

#[test]
fn first_line_only_cuts_the_raw_purpose_before_cleaning_it() {
    let f = fixture();
    let id = f
        .vault
        .save_manual_booking(
            f.giro,
            None,
            ManualBookingSetup {
                booking_date: "2025-03-05".into(),
                amount_cents: 100,
                counterparty: "Arbeitgeber".into(),
                purpose: "   \nGehalt März\nPersonalnummer 42".into(),
                category_id: None,
                note: String::new(),
            },
        )
        .unwrap();
    let mut req = request(BookingFilter::default(), Some(vec![id]));
    req.options.first_line_only = true;
    let first = f.vault.print_booking_report(req.clone()).unwrap();
    assert!(
        first
            .html
            .contains("<div class=\"purpose\">Gehalt März</div>")
    );
    assert!(!first.html.contains("Personalnummer"));

    req.options.first_line_only = false;
    let whole = f.vault.print_booking_report(req).unwrap();
    assert!(whole.html.contains("Personalnummer 42"));
}

/// Ported from the Swift test `testCombinedPrintDailyBalancesKeepArchivedAccountBalances`:
/// a printout keeps the daily balances of an archived account, alone and combined.
#[test]
fn daily_balances_keep_an_archived_account() {
    let f = fixture();
    f.vault.set_account_archived(f.kasse, true).unwrap();
    let mut req = request(BookingFilter::default(), Some(vec![f.salary, f.cash]));
    req.options.show_daily_balance = true;
    let report = f.vault.print_booking_report(req).unwrap();
    assert!(report.html.contains("Tagessaldo (alle Konten)"));
    // newest first: the archived account's booking on 04.03. shows both accounts' balance
    assert!(
        report
            .html
            .contains("<td class=\"amount balance\">2.460,51\u{a0}€</td>")
    );

    let rows: Vec<PrintReportRow> = [f.giro, f.kasse]
        .into_iter()
        .map(|account_id| PrintReportRow {
            account_id,
            date: "2025-03-01".into(),
            ..Default::default()
        })
        .collect();
    let balances = daily_balances(&f.vault.db().unwrap(), &rows).unwrap();
    let today = crate::dates::today_iso();
    let balance = |id: i64| {
        f.vault
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap()
            .balance_cents
    };
    let archived_today = balances[&f.kasse][&today];
    assert_eq!(archived_today, balance(f.kasse));
    assert_ne!(archived_today, 0);
    assert_eq!(
        balances[&0][&today],
        balances[&f.giro][&today] + archived_today
    );
}
