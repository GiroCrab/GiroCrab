use std::sync::Arc;

use rusqlite::params;

use super::*;
use crate::models::{AccountKind, BookingDirection, BookingScope, CategoryRole};
use crate::models::{BookingCursor, BookingFilter, TransactionSplitInput};
use crate::test_support::{TempDir, insert_account, open};

const BY: [BookingGroupBy; 3] = [
    BookingGroupBy::Counterparty,
    BookingGroupBy::Category,
    BookingGroupBy::Account,
];
const SIDES: [FlowSide; 2] = [FlowSide::Expenses, FlowSide::Income];

fn book(
    v: &Vault,
    account: i64,
    date: &str,
    cents: i64,
    party: &str,
    category: Option<i64>,
) -> i64 {
    let db = v.db().unwrap();
    let currency: String = db
        .query_row(
            "SELECT currency FROM accounts WHERE id = ?1",
            [account],
            |r| r.get(0),
        )
        .unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, currency, counterparty, category_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![account, uuid::Uuid::new_v4().to_string(), date, cents, currency, party, category],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn category(v: &Vault, name: &str, parent: Option<i64>, role: Option<CategoryRole>) -> i64 {
    let id = v
        .create_category(name.into(), parent, "tag".into(), "#808080".into())
        .unwrap();
    if role.is_some() {
        v.set_category_role(id, role).unwrap();
    }
    id
}

fn part(category_id: i64, amount_cents: i64) -> TransactionSplitInput {
    TransactionSplitInput {
        uuid: None,
        category_id: Some(category_id),
        amount_cents,
        note: String::new(),
    }
}

struct Small {
    v: Arc<Vault>,
    _dir: TempDir,
    giro: i64,
    dollar: i64,
    mobility: i64,
    fuel: i64,
    parking: i64,
}

/// Two accounts, "Mobilität" with two subcategories, a refund, a split booking, a transfer.
fn small() -> Small {
    let (dir, v) = open("grouping");
    let giro = insert_account(&v, "Giro", AccountKind::Checking, "EUR", 0, "", None);
    let dollar = insert_account(&v, "Dollar", AccountKind::Cash, "USD", 0, "", None);
    let spending = Some(CategoryRole::Consumption);
    let mobility = category(&v, "Fahren", None, spending);
    let fuel = category(&v, "Tanken", Some(mobility), None);
    let parking = category(&v, "Parken", Some(mobility), None);
    let own = category(&v, "Umbuchung", None, Some(CategoryRole::Neutral));
    let pay = category(&v, "Lohn", None, Some(CategoryRole::Income));
    book(&v, giro, "2026-01-05", -50_00, "Tankhof Nord", Some(fuel));
    book(&v, giro, "2026-02-05", -30_00, "Tankhof Nord", Some(fuel));
    book(&v, giro, "2026-02-07", 10_00, "Tankhof Nord", Some(fuel)); // refund
    book(
        &v,
        giro,
        "2026-02-08",
        -7_00,
        "Garage Mitte",
        Some(mobility),
    );
    book(&v, giro, "2026-03-01", -500_00, "Sparbuch", Some(own));
    book(&v, giro, "2026-03-02", 2_000_00, "Arbeit AG", Some(pay));
    book(&v, dollar, "2026-03-03", -99_00, "Diner", Some(fuel));
    let both = book(&v, giro, "2026-03-04", -20_00, "Garage Mitte", None);
    v.set_transaction_splits(both, vec![part(fuel, -12_00), part(parking, -8_00)])
        .unwrap();
    book(&v, giro, "2026-03-05", -3_00, "Kiosk", None);
    Small {
        v,
        _dir: dir,
        giro,
        dollar,
        mobility,
        fuel,
        parking,
    }
}

fn under(category_id: i64) -> BookingFilter {
    BookingFilter {
        category_id: Some(category_id),
        include_subcategories: true,
        ..Default::default()
    }
}

/// `(name, bookings, cents)` of every group, in order.
fn rows(g: &BookingGroups) -> Vec<(&str, u32, i64)> {
    g.groups
        .iter()
        .map(|g| (g.name.as_str(), g.booking_count, g.sum_cents))
        .collect()
}

#[test]
fn refunds_reduce_the_recipient_they_came_from() {
    let s = small();
    let g =
        s.v.group_bookings(BookingFilter::default(), BY[0], SIDES[0])
            .unwrap();
    assert_eq!(
        rows(&g),
        [
            ("Tankhof Nord", 3, 70_00),
            ("Garage Mitte", 2, 27_00),
            ("Kiosk", 1, 3_00)
        ]
    );
    assert_eq!(g.total_cents, 100_00);
    // the transfer and the dollars are named, not silently missing
    assert_eq!((g.neutral_count, g.other_currency_count), (1, 1));
    let income =
        s.v.group_bookings(BookingFilter::default(), BY[0], SIDES[1])
            .unwrap();
    assert_eq!(rows(&income), [("Arbeit", 1, 2_000_00)]);
}

#[test]
fn categories_group_one_level_and_split_bookings_by_part() {
    let s = small();
    let top =
        s.v.group_bookings(BookingFilter::default(), BY[1], SIDES[0])
            .unwrap();
    // the split booking has two parts in "Fahren" and counts once
    assert_eq!(rows(&top), [("Fahren", 5, 97_00), ("", 1, 3_00)]);
    assert_eq!(top.groups[1].key, BookingGroupKey::Uncategorized);
    let inside =
        s.v.group_bookings(under(s.mobility), BY[1], SIDES[0])
            .unwrap();
    assert_eq!(
        rows(&inside),
        [
            ("Tanken", 4, 82_00),
            ("Parken", 1, 8_00),
            ("Fahren", 1, 7_00)
        ]
    );
    let key = |category_id, direct| BookingGroupKey::Category {
        category_id,
        direct,
    };
    let keys: Vec<_> = inside.groups.iter().map(|g| g.key.clone()).collect();
    assert_eq!(
        keys,
        [
            key(s.fuel, false),
            key(s.parking, false),
            key(s.mobility, true)
        ]
    );
}

#[test]
fn a_single_account_counts_in_its_own_currency() {
    let s = small();
    let filter = BookingFilter {
        account_ids: vec![s.dollar],
        ..Default::default()
    };
    let g = s.v.group_bookings(filter, BY[2], SIDES[0]).unwrap();
    assert_eq!(rows(&g), [("Dollar", 1, 99_00)]);
    assert_eq!(g.other_currency_count, 0);
}

#[test]
fn other_currencies_of_a_single_account_are_named_not_added() {
    let s = small();
    let euros = book(&s.v, s.dollar, "2026-03-06", -10_00, "Diner", Some(s.fuel));
    let unnamed = book(&s.v, s.dollar, "2026-03-07", -1_00, "Diner", Some(s.fuel));
    let set = |id: i64, currency: &str| {
        let db = s.v.db().unwrap();
        db.execute(
            "UPDATE transactions SET currency = ?2 WHERE id = ?1",
            params![id, currency],
        )
        .unwrap();
    };
    set(euros, "EUR");
    set(unnamed, "");
    // the same account twice is one account
    for account_ids in [vec![s.dollar], vec![s.dollar, s.dollar]] {
        let filter = BookingFilter {
            account_ids,
            ..Default::default()
        };
        let g = s.v.group_bookings(filter, BY[2], SIDES[0]).unwrap();
        assert_eq!(rows(&g), [("Dollar", 2, 100_00)]);
        assert_eq!((g.total_cents, g.other_currency_count), (100_00, 1));
    }
}

#[test]
fn a_refund_larger_than_the_expenses_stays_as_a_negative_group() {
    let s = small();
    book(&s.v, s.giro, "2026-04-01", 5_00, "Kiosk", Some(s.fuel));
    let g =
        s.v.group_bookings(BookingFilter::default(), BY[0], SIDES[0])
            .unwrap();
    assert_eq!(rows(&g).last(), Some(&("Kiosk", 2, -2_00)));
    assert_eq!(g.total_cents, 95_00);
}

#[test]
fn the_side_filter_keeps_refunds_and_drops_transfers() {
    let s = small();
    let amounts = |filter: BookingFilter| -> Vec<i64> {
        let page = s.v.list_transactions(filter.clone()).unwrap();
        assert_eq!(s.v.count_transactions(filter).unwrap(), page.total_count);
        page.transactions.iter().map(|t| t.amount_cents).collect()
    };
    let party = |side| BookingFilter {
        account_ids: vec![s.giro],
        side,
        ..Default::default()
    };
    let expenses = amounts(party(Some(FlowSide::Expenses)));
    assert_eq!(
        expenses,
        [-3_00, -20_00, -7_00, 10_00, -30_00, -50_00],
        "the refund is in, transfer and salary are out"
    );
    assert_eq!(amounts(party(Some(FlowSide::Income))), [2_000_00]);
    assert_eq!(amounts(party(None)).len(), 8);
    // marking what the list shows touches nothing else
    let changed =
        s.v.set_checked_for_filter(party(Some(FlowSide::Expenses)), true)
            .unwrap();
    assert_eq!(changed.len(), expenses.len());
}

#[test]
fn an_opened_group_names_the_bookings_its_list_leaves_out() {
    let (_dir, v) = open("grouping-neutral");
    let account = insert_account(&v, "Giro", AccountKind::Checking, "EUR", 0, "", None);
    let own = category(&v, "Umbuchung", None, Some(CategoryRole::Neutral));
    let food = category(&v, "Essen", None, Some(CategoryRole::Consumption));
    book(&v, account, "2026-01-05", -3_00, "Kiosk", Some(food));
    // paid from another own account
    book(&v, account, "2026-01-06", -5_00, "Kiosk", Some(own));
    // one part counts, the other does not, in both orders
    for (first, second) in [(food, own), (own, food)] {
        let id = book(&v, account, "2026-01-07", -10_00, "Kiosk", None);
        v.set_transaction_splits(id, vec![part(first, -4_00), part(second, -6_00)])
            .unwrap();
    }
    let all = BookingFilter::default();
    let top = v.group_bookings(all.clone(), BY[0], SIDES[0]).unwrap();
    assert_eq!((top.groups.len(), top.neutral_count), (1, 1));
    let opened = open_booking_group(all.clone(), SIDES[0], top.groups[0].key.clone());
    let inside = v.group_bookings(opened.clone(), BY[0], SIDES[0]).unwrap();
    assert_eq!((inside.total_cents, inside.neutral_count), (13_00, 1));
    let listed = v.list_transactions(opened).unwrap().transactions.len();
    let every = v.list_transactions(all).unwrap().transactions.len();
    assert_eq!(listed + inside.neutral_count as usize, every);
}

/// What an opened group's list adds up to on `side`.
fn listed(v: &Vault, filter: BookingFilter, side: FlowSide) -> i64 {
    let page = v.list_transactions(filter).unwrap();
    match side {
        FlowSide::Expenses => -page.expense_cents,
        FlowSide::Income => page.income_cents,
    }
}

/// Every group of `filter` opens a list with its sum and its bookings.
fn assert_groups_open_as_shown(v: &Vault, filter: &BookingFilter) {
    for by in BY {
        for side in SIDES {
            for g in v.group_bookings(filter.clone(), by, side).unwrap().groups {
                let opened = open_booking_group(filter.clone(), side, g.key.clone());
                assert_eq!(listed(v, opened, side), g.sum_cents, "{g:?} of {filter:?}");
            }
        }
    }
}

#[test]
fn an_opened_account_nets_a_refund_paid_to_another_account() {
    let s = small();
    let other = insert_account(&s.v, "Karte", AccountKind::Checking, "EUR", 0, "", None);
    let bought = book(&s.v, s.giro, "2026-04-01", -100_00, "Laden", Some(s.fuel));
    let back = book(&s.v, other, "2026-04-03", 30_00, "Laden", Some(s.fuel));
    s.v.link_refund(back, String::new(), bought, String::new())
        .unwrap();
    s.v.set_net_refunds_in_stats(true).unwrap();
    let filter = BookingFilter {
        date_from: Some("2026-04-01".into()),
        ..Default::default()
    };
    let g = s.v.group_bookings(filter.clone(), BY[2], SIDES[0]).unwrap();
    assert_eq!(rows(&g)[0], ("Giro", 1, 70_00), "{g:?}");
    assert_groups_open_as_shown(&s.v, &filter);
}

#[test]
fn an_opened_group_of_one_account_keeps_other_currencies_apart() {
    let s = small();
    let dollars = book(&s.v, s.giro, "2026-04-01", -20_00, "Diner", Some(s.fuel));
    s.v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET currency = 'USD' WHERE id = ?1",
            [dollars],
        )
        .unwrap();
    for account_ids in [vec![], vec![s.giro], vec![s.giro, s.giro]] {
        let filter = BookingFilter {
            account_ids,
            ..Default::default()
        };
        assert_groups_open_as_shown(&s.v, &filter);
        let key = BookingGroupKey::Category {
            category_id: s.fuel,
            direct: false,
        };
        let opened = open_booking_group(filter, SIDES[0], key);
        let other = s.v.flow_other_currencies(opened.clone()).unwrap();
        assert_eq!(
            (other.len(), other[0].currency.as_str()),
            (1, "USD"),
            "named beside the sum"
        );
        // the whole vault has the ones of the dollar account, too
        let apart = if opened.account_ids.is_empty() {
            -119_00
        } else {
            -20_00
        };
        // the tag choice adds the same bookings up
        let tags = s.v.tag_totals(opened.clone()).unwrap();
        assert_eq!(
            tags.iter().map(|t| t.sum_cents).sum::<i64>(),
            -listed(&s.v, opened, SIDES[0])
        );
        // both sums of a tag keep the dollars apart, also for the one account
        for t in &tags {
            assert_eq!(t.sum_cents, t.net_cents);
            assert_eq!(t.other_currencies, t.net_other_currencies);
        }
        let others = tags.iter().flat_map(|t| &t.net_other_currencies);
        assert_eq!(
            others
                .map(|c| (c.currency.as_str(), c.cents))
                .collect::<Vec<_>>(),
            [("USD", apart)]
        );
    }
}

/// The list of a tag: of a split booking only the part with the tag is in a group, and the choice of
/// further tags counts what the opened group lists.
#[test]
fn the_bookings_of_a_tag_are_grouped_by_the_parts_that_carry_it() {
    let s = small();
    let trip = s.v.create_tag("Reise".into(), String::new()).unwrap().id;
    let tax = s.v.create_tag("Steuer".into(), String::new()).unwrap().id;
    let split = book(&s.v, s.giro, "2026-04-02", -9_00, "Garage Mitte", None);
    s.v.set_transaction_splits(split, vec![part(s.fuel, -4_00), part(s.parking, -5_00)])
        .unwrap();
    let parts = s.v.list_transaction_splits(split).unwrap();
    let parking = parts.iter().find(|p| p.amount_cents == -5_00).unwrap();
    s.v.set_part_tags(split, parking.uuid.clone(), vec![trip])
        .unwrap();
    let whole = book(&s.v, s.giro, "2026-04-03", -6_00, "Kiosk", Some(s.fuel));
    s.v.set_booking_tags(whole, vec![trip, tax]).unwrap();
    let dollars = book(&s.v, s.dollar, "2026-04-04", -8_00, "Diner", Some(s.fuel));
    s.v.set_booking_tags(dollars, vec![trip]).unwrap();

    let tagged = BookingFilter {
        tag_ids: vec![trip],
        category_id: Some(s.mobility),
        include_subcategories: true,
        ..Default::default()
    };
    let g = s.v.group_bookings(tagged.clone(), BY[1], SIDES[0]).unwrap();
    assert_eq!(rows(&g), [("Tanken", 1, 6_00), ("Parken", 1, 5_00)]);
    assert_eq!((g.total_cents, g.other_currency_count), (11_00, 1));
    assert_groups_open_as_shown(&s.v, &tagged);

    let fuel = open_booking_group(tagged, SIDES[0], g.groups[0].key.clone());
    let page = s.v.list_transactions(fuel.clone()).unwrap();
    assert_eq!((page.total_count, page.net_cents), (2, -6_00));
    let choice = s.v.tag_totals_within(fuel, trip).unwrap();
    let choice: Vec<_> = choice
        .iter()
        .map(|t| (t.tag_id, t.booking_count, t.net_cents, t.sum_cents))
        .collect();
    assert_eq!(
        choice,
        [(Some(trip), 2, -6_00, -6_00), (Some(tax), 1, -6_00, -6_00)]
    );
}

/// No booking of the vault is in dollars, so nothing but the account names the currency of the sums.
#[test]
fn euros_of_a_dollar_account_are_named_beside_its_sums() {
    let (_dir, v) = open("grouping-euros");
    let dollar = insert_account(&v, "Dollar", AccountKind::Cash, "USD", 0, "", None);
    let giro = insert_account(&v, "Giro", AccountKind::Checking, "EUR", 0, "", None);
    let food = category(&v, "Essen", None, Some(CategoryRole::Consumption));
    let euros = book(&v, dollar, "2026-01-05", -40_00, "Diner", Some(food));
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET currency = 'EUR' WHERE id = ?1",
            [euros],
        )
        .unwrap();
    let expenses = |account: i64| BookingFilter {
        account_ids: vec![account],
        side: Some(FlowSide::Expenses),
        ..Default::default()
    };
    let named = |filter: BookingFilter| -> Vec<(String, i64)> {
        v.flow_other_currencies(filter)
            .unwrap()
            .into_iter()
            .map(|f| (f.currency, f.consumption_cents))
            .collect()
    };
    let page = v.list_transactions(expenses(dollar)).unwrap();
    assert_eq!((page.total_count, page.expense_cents), (1, 0));
    assert_eq!(named(expenses(dollar)), [("EUR".to_string(), 40_00)]);
    let whole = BookingFilter {
        side: None,
        ..expenses(dollar)
    };
    assert_eq!(named(whole), [("EUR".to_string(), 40_00)], "without a side");
    // the dollars are the sum itself, and another account's bookings change nothing
    book(&v, dollar, "2026-01-06", -7_00, "Diner", Some(food));
    book(&v, giro, "2026-01-07", -3_00, "Kiosk", Some(food));
    assert_eq!(named(expenses(dollar)), [("EUR".to_string(), 40_00)]);
    assert!(v.flow_other_currencies(expenses(giro)).unwrap().is_empty());
}

/// A loan lists instalments booked on other accounts. Its whole list adds them up whatever their
/// currency; one side of it is in the loan's own and names the others.
#[test]
fn one_side_of_a_dollar_loan_names_its_euro_instalments() {
    let (_dir, v) = open("grouping-dollar-loan");
    let iban = "DE02120300000000202051";
    let loan = v
        .create_offline_loan("Darlehen USA".into(), "USD".into(), 100_000_00, 90_000_00)
        .unwrap();
    v.set_account_iban(loan, iban.into()).unwrap();
    let giro = insert_account(&v, "Giro", AccountKind::Checking, "EUR", 0, "", None);
    let rate = book(&v, giro, "2026-01-05", -700_07, "Bank", None);
    v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET purpose = ?2 WHERE id = ?1",
            rusqlite::params![rate, format!("Rate {iban}")],
        )
        .unwrap();
    let whole = BookingFilter {
        account_ids: vec![loan],
        ..Default::default()
    };
    let page = v.list_transactions(whole.clone()).unwrap();
    assert_eq!((page.total_count, page.expense_cents), (1, -700_07));
    assert!(v.flow_other_currencies(whole.clone()).unwrap().is_empty());
    let side = BookingFilter {
        side: Some(FlowSide::Expenses),
        ..whole
    };
    let page = v.list_transactions(side.clone()).unwrap();
    assert_eq!((page.total_count, page.expense_cents), (1, 0));
    let others = v.flow_other_currencies(side).unwrap();
    assert_eq!(others.len(), 1);
    assert_eq!(others[0].currency, "EUR");
    assert_eq!(
        others[0].consumption_cents + others[0].invested_cents,
        700_07
    );
}

/// `group_bookings` ignores the page of its filter, so the opened group must not start in the middle.
#[test]
fn an_opened_group_starts_at_its_first_booking() {
    let s = small();
    let newest = book(&s.v, s.giro, "2026-05-02", -200_00, "Laden", Some(s.fuel));
    book(&s.v, s.giro, "2026-05-01", -100_00, "Laden", Some(s.fuel));
    let after = BookingCursor {
        booking_date: "2026-05-02".into(),
        id: newest,
    };
    for (offset, cursor) in [(0, Some(after)), (1, None)] {
        let filter = BookingFilter {
            date_from: Some("2026-05-01".into()),
            offset,
            cursor,
            ..Default::default()
        };
        let g = s.v.group_bookings(filter.clone(), BY[0], SIDES[0]).unwrap();
        assert_eq!(rows(&g), [("Laden", 2, 300_00)]);
        let opened = open_booking_group(filter, SIDES[0], g.groups[0].key.clone());
        let page = s.v.list_transactions(opened).unwrap();
        assert_eq!((page.expense_cents, page.transactions.len()), (-300_00, 2));
    }
}

#[test]
fn an_account_opened_in_a_loan_lists_only_its_payments() {
    let s = small();
    let loan = insert_account(&s.v, "Darlehen", AccountKind::Loan, "EUR", 0, "", None);
    s.v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET account_number = '7700112233' WHERE id = ?1",
            [loan],
        )
        .unwrap();
    let rate = book(&s.v, s.giro, "2026-04-01", -900_00, "Bank", Some(s.fuel));
    s.v.db()
        .unwrap()
        .execute(
            "UPDATE transactions SET purpose = 'Rate 7700112233' WHERE id = ?1",
            [rate],
        )
        .unwrap();
    let filter = BookingFilter {
        account_ids: vec![loan],
        ..Default::default()
    };
    let g = s.v.group_bookings(filter.clone(), BY[2], SIDES[0]).unwrap();
    assert_eq!(rows(&g), [("Giro", 1, 900_00)]);
    assert_groups_open_as_shown(&s.v, &filter);
}

/// With several categories chosen, an opened one shows only what the choice holds of it: not the
/// other chosen ones, and no subcategories the choice left out.
#[test]
fn a_category_opened_among_several_stays_within_them() {
    let s = small();
    let food = category(&s.v, "Essen", None, Some(CategoryRole::Consumption));
    book(&s.v, s.giro, "2026-03-06", -4_00, "Laden", Some(food));
    let side = FlowSide::Expenses;
    // 50 + 30 - 10 for fuel and 12 of the split booking; 8 for parking; 7 in "Fahren" itself
    for (chosen, subcategories, sums) in [
        (vec![s.mobility, food], true, [97_00, 4_00]),
        (vec![s.mobility, food], false, [7_00, 4_00]),
        (vec![s.fuel, food], false, [82_00, 4_00]),
    ] {
        let filter = BookingFilter {
            category_ids: chosen,
            include_subcategories: subcategories,
            ..Default::default()
        };
        let groups =
            s.v.group_bookings(filter.clone(), BookingGroupBy::Category, side)
                .unwrap();
        let shown: Vec<_> = groups.groups.iter().map(|g| g.sum_cents).collect();
        assert_eq!(shown, sums, "{filter:?}");
        assert_groups_open_as_shown(&s.v, &filter);
        // one step deeper: still nothing the choice leaves out
        let opened = open_booking_group(filter, side, groups.groups[0].key.clone());
        assert_groups_open_as_shown(&s.v, &opened);
        let page = s.v.list_transactions(opened.clone()).unwrap();
        let ids: Vec<i64> = page.transactions.iter().map(|t| t.id).collect();
        let shares = s.v.booking_kpi_shares_for_filter(ids, opened).unwrap();
        let shares: i64 = shares
            .iter()
            .filter(|s| s.currency == "EUR")
            .map(|s| s.expense_cents)
            .sum();
        assert_eq!(-shares, sums[0], "the figures of a multiple selection");
    }
    // both fields filled, one category below the other: a single group, not two that overlap
    let both = BookingFilter {
        category_id: Some(s.fuel),
        category_ids: vec![s.mobility],
        ..Default::default()
    };
    let groups =
        s.v.group_bookings(both.clone(), BookingGroupBy::Category, side)
            .unwrap();
    let shown: Vec<_> = groups.groups.iter().map(|g| g.sum_cents).collect();
    assert_eq!(shown, [89_00]);
    assert_groups_open_as_shown(&s.v, &both);
}

/// `opened_in` narrows by itself, and naming no category in it lists nothing.
#[test]
fn the_categories_a_group_was_opened_in_narrow_on_their_own() {
    let s = small();
    let expenses = |category_id, category_ids: &[i64], include_subcategories| {
        let filter = BookingFilter {
            category_id,
            opened_in: Some(CategorySelection {
                category_ids: category_ids.to_vec(),
                include_subcategories,
            }),
            ..Default::default()
        };
        let sum = listed(&s.v, filter.clone(), FlowSide::Expenses);
        let page = s.v.list_transactions(filter).unwrap();
        (sum, page.transactions.is_empty())
    };
    assert_eq!(expenses(None, &[s.fuel], false), (82_00, false));
    for subcategories in [true, false] {
        for category in [None, Some(s.fuel)] {
            assert_eq!(expenses(category, &[], subcategories), (0, true));
        }
    }
}

#[test]
fn an_opened_account_outside_the_chosen_ones_is_empty() {
    let s = small();
    let filter = BookingFilter {
        account_ids: vec![s.dollar],
        ..Default::default()
    };
    let key = BookingGroupKey::Account { account_id: s.giro };
    let opened = open_booking_group(filter, SIDES[0], key);
    assert_eq!(s.v.count_transactions(opened).unwrap(), 0);
}

#[test]
fn groups_add_up_to_the_sums_of_the_booking_list() {
    let (_dir, v) = open("grouping-demo");
    v.seed_demo_data().unwrap();
    let all = v.list_transactions(BookingFilter::default()).unwrap();
    let cats = v.list_categories(None, None).unwrap();
    let neutral = cats
        .iter()
        .find(|c| c.effective_role == CategoryRole::Neutral)
        .unwrap()
        .id;
    // every 9th payment split between its category and a neutral one
    let mut split = 0;
    for b in all
        .transactions
        .iter()
        .filter(|b| b.amount_cents < -200)
        .step_by(9)
    {
        let (Some(c), half) = (b.category_id, b.amount_cents / 2) else {
            continue;
        };
        split += v
            .set_transaction_splits(
                b.id,
                vec![part(c, half), part(neutral, b.amount_cents - half)],
            )
            .is_ok() as u32;
    }
    assert!(split > 5, "{split}");
    let parents: Vec<i64> = cats.iter().filter_map(|c| c.parent_id).collect();
    let year = Some(crate::test_support::day_ago(200));
    let filters = [
        BookingFilter::default(),
        BookingFilter {
            date_from: year.clone(),
            ..Default::default()
        },
        BookingFilter {
            scope: BookingScope::Everyday,
            ..Default::default()
        },
        BookingFilter {
            scope: BookingScope::Investments,
            ..Default::default()
        },
        BookingFilter {
            direction: BookingDirection::Expense,
            ..Default::default()
        },
        BookingFilter {
            search: Some("rewe".into()),
            ..Default::default()
        },
        BookingFilter {
            respect_in_total: true,
            date_from: year,
            ..Default::default()
        },
        BookingFilter {
            account_ids: vec![all.transactions[0].account_id],
            ..Default::default()
        },
    ]
    .into_iter()
    .chain(parents.iter().map(|p| under(*p)));
    let (mut groups, mut nonzero) = (0, 0);
    for net_refunds in [false, true] {
        v.set_net_refunds_in_stats(net_refunds).unwrap();
        for filter in filters.clone() {
            for by in BY {
                for side in SIDES {
                    let sum = |f: BookingFilter| {
                        let page = v
                            .list_transactions(BookingFilter { limit: 1, ..f })
                            .unwrap();
                        match side {
                            FlowSide::Expenses => -page.expense_cents,
                            FlowSide::Income => page.income_cents,
                        }
                    };
                    let got = v.group_bookings(filter.clone(), by, side).unwrap();
                    assert_eq!(
                        got.total_cents,
                        sum(filter.clone()),
                        "{by:?} {side:?} {filter:?}"
                    );
                    // opening a group shows the amount that was clicked
                    for g in &got.groups {
                        let f = open_booking_group(filter.clone(), side, g.key.clone());
                        let page = v
                            .list_transactions(BookingFilter {
                                limit: 1,
                                ..f.clone()
                            })
                            .unwrap();
                        assert_eq!(g.sum_cents, sum(f), "{:?} {side:?} {filter:?}", g.key);
                        // with the totals set the list also shows accounts no sum counts
                        if !filter.respect_in_total {
                            assert_eq!(
                                g.booking_count, page.total_count,
                                "{:?} {side:?} {filter:?}",
                                g.key
                            );
                        }
                        groups += 1;
                        nonzero += (g.sum_cents != 0) as u32;
                    }
                }
            }
        }
    }
    assert!(
        groups > 300 && nonzero > 300,
        "{groups} groups, {nonzero} with money"
    );
}

/// Parts on both sides and a neutral one, dollars, no currency, an account outside the totals.
#[test]
fn every_entry_counts_on_its_side_and_every_booking_once() {
    let (_dir, v) = open("grouping-rules");
    let giro = insert_account(&v, "Giro", AccountKind::Checking, "EUR", 0, "", None);
    let dollar = insert_account(&v, "Dollar", AccountKind::Cash, "USD", 0, "", None);
    let outside = insert_account(&v, "Verein", AccountKind::Checking, "EUR", 0, "", None);
    v.set_account_include_in_total(outside, false).unwrap();
    let food = category(&v, "Essen", None, Some(CategoryRole::Consumption));
    let own = category(&v, "Umbuchung", None, Some(CategoryRole::Neutral));
    let pay = category(&v, "Lohn", None, Some(CategoryRole::Income));
    let split = |account, cents, party, parts: &[(i64, i64)]| {
        let id = book(&v, account, "2026-01-05", cents, party, None);
        let parts = parts.iter().map(|(c, cents)| part(*c, *cents)).collect();
        v.set_transaction_splits(id, parts).unwrap();
    };
    let in_currency = |account, cents, party, category, currency: &str| {
        let id = book(&v, account, "2026-01-06", cents, party, Some(category));
        let db = v.db().unwrap();
        db.execute(
            "UPDATE transactions SET currency = ?2 WHERE id = ?1",
            params![id, currency],
        )
        .unwrap();
    };
    let wages = [(pay, 120_00), (food, -10_00), (food, -5_00), (own, -5_00)];
    split(giro, 100_00, "Betrieb Nord", &wages);
    split(giro, -7_00, "Sparbuch", &[(own, -3_00), (own, -4_00)]);
    split(dollar, -3_00, "Diner", &[(food, -2_00), (own, -1_00)]);
    // like the list, a booking without a currency counts as one in the currency of the sums
    in_currency(dollar, -9_00, "Diner", food, "");
    in_currency(outside, -50_00, "Hofladen", food, "eur");
    in_currency(outside, -60_00, "Sparbuch", own, "EUR");
    in_currency(outside, -70_00, "Diner", food, "USD");

    let check = |respect_in_total, by, side, want: &[(&str, u32, i64)], apart: (u32, u32)| {
        let filter = BookingFilter {
            respect_in_total,
            ..Default::default()
        };
        let g = v.group_bookings(filter.clone(), by, side).unwrap();
        assert_eq!(rows(&g), want, "{by:?} {side:?}");
        assert_eq!(g.total_cents, want.iter().map(|w| w.2).sum::<i64>());
        assert_eq!((g.neutral_count, g.other_currency_count), apart);
        assert_groups_open_as_shown(&v, &filter);
    };
    let [party, category, account] = BY;
    let [expenses, income] = SIDES;
    let (nord, diner) = (("Betrieb Nord", 1, 15_00), ("Diner", 1, 9_00));
    let all = [("Hofladen", 1, 50_00), nord, diner];
    check(false, party, expenses, &all, (2, 2));
    check(true, party, expenses, &all[1..], (1, 1));
    check(true, category, expenses, &[("Essen", 2, 24_00)], (1, 1));
    let accounts = [("Giro", 1, 15_00), ("Dollar", 1, 9_00)];
    check(true, account, expenses, &accounts, (1, 1));
    check(true, party, income, &[("Betrieb Nord", 1, 120_00)], (1, 1));
}

#[test]
fn a_linked_refund_moves_to_its_purchase_only_when_netted() {
    let s = small();
    let bought = book(&s.v, s.giro, "2026-04-01", -100_00, "Laden", Some(s.fuel));
    let back = book(&s.v, s.giro, "2026-04-03", 30_00, "Hofladen", Some(s.fuel));
    s.v.link_refund(back, String::new(), bought, String::new())
        .unwrap();
    let filter = BookingFilter {
        date_from: Some("2026-04-01".into()),
        ..Default::default()
    };
    for (net, sums) in [(false, [100_00, -30_00]), (true, [70_00, 0])] {
        s.v.set_net_refunds_in_stats(net).unwrap();
        let g = s.v.group_bookings(filter.clone(), BY[0], SIDES[0]).unwrap();
        assert_eq!(rows(&g), [("Laden", 1, sums[0]), ("Hofladen", 1, sums[1])]);
    }
}

#[test]
fn equal_sums_stand_by_name_and_the_newest_booking_names_a_counterparty() {
    let (_dir, v) = open("grouping-order");
    let account = |name| insert_account(&v, name, AccountKind::Checking, "EUR", 0, "", None);
    let (last, first, second) = (account("Haushalt"), account("Giro"), account("Giro"));
    let names = |account_ids: Vec<i64>| -> Vec<String> {
        let filter = BookingFilter {
            account_ids,
            ..BookingFilter::default()
        };
        let g = v.group_bookings(filter, BY[0], SIDES[0]);
        g.unwrap().groups.into_iter().map(|g| g.name).collect()
    };
    book(&v, second, "2026-01-02", -5_00, "Kiosk", None);
    book(&v, first, "2026-01-02", -3_00, "Imbiss-Stube", None);
    book(&v, first, "2026-01-01", -2_00, "Imbiss Stube", None);
    assert_eq!(names(vec![]), ["Imbiss-Stube", "Kiosk"]);
    // accounts by name although the last one has the lowest id, those of one name by key
    // at most nine accounts: keys compare as text, so 10 would come before 2
    let more: Vec<_> = (0..6).map(|_| account("Giro")).collect();
    for &a in more.iter().chain([&last]) {
        book(&v, a, "2026-01-02", -5_00, "Markt", None);
    }
    let g = v
        .group_bookings(BookingFilter::default(), BY[2], SIDES[0])
        .unwrap();
    let keys: Vec<_> = g.groups.into_iter().map(|g| g.key).collect();
    let key = |account_id| BookingGroupKey::Account { account_id };
    let order = [first, second].into_iter().chain(more).chain([last]);
    let expected: Vec<_> = order.map(key).collect();
    assert_eq!(keys, expected);
    // on the same day the later entry is the newer one, in whatever order the bookings are read
    book(&v, second, "2026-01-02", -1_00, "Kiosk", None);
    book(&v, first, "2026-01-02", -1_00, "Imbiss Stube", None);
    for accounts in [vec![], vec![first, second]] {
        let found = names(accounts);
        let found: Vec<_> = found.iter().filter(|n| n.as_str() != "Markt").collect();
        assert_eq!(found, ["Imbiss Stube", "Kiosk"]);
    }
}

/// Spending and investing at one recipient are one group, named by the newest of both; what it
/// paid in is the other side.
#[test]
fn a_recipient_of_spending_and_investments_is_one_group() {
    let (_dir, v) = open("grouping-newest");
    let giro = insert_account(&v, "Giro", AccountKind::Checking, "EUR", 0, "", None);
    let food = category(&v, "Essen", None, Some(CategoryRole::Consumption));
    let funds = category(&v, "Anlegen", None, Some(CategoryRole::Investment));
    let pay = category(&v, "Lohn", None, Some(CategoryRole::Income));
    // stored in the other order than dated: the later day is the newer one, not the later entry
    book(&v, giro, "2026-01-02", -30_00, "Imbiss-Stube", Some(funds));
    book(&v, giro, "2026-01-01", -2_00, "Imbiss Stube", Some(food));
    book(&v, giro, "2026-01-03", 5_00, "IMBISS STUBE", Some(pay));
    book(&v, giro, "2026-01-04", 7_00, "Arbeit AG", Some(pay));
    let all = BookingFilter::default;
    let g = v.group_bookings(all(), BY[0], SIDES[0]).unwrap();
    assert_eq!(rows(&g), [("Imbiss-Stube", 2, 32_00)]);
    let g = v.group_bookings(all(), BY[0], SIDES[1]).unwrap();
    let income: Vec<_> = rows(&g).iter().map(|r| (r.1, r.2)).collect();
    assert_eq!(income, [(1, 7_00), (1, 5_00)]);
    book(&v, giro, "2026-01-06", -1_00, "Imbiss Stube", Some(food));
    book(&v, giro, "2026-01-05", -4_00, "Imbiss-Stube", Some(funds));
    let g = v.group_bookings(all(), BY[0], SIDES[0]).unwrap();
    assert_eq!(rows(&g), [("Imbiss Stube", 4, 37_00)]);
}
