//! Whole-view aggregates from the core and local breakdowns for text/document matches.

use crate::daily::Row;

use crate::{
    amount_filter::AmountFilter,
    daily::{Filter, StatusFilter},
    nav::{self, Target},
};
use girocrab_core::{BookingDirection, BookingFilter, Category, CategoryRole, Vault};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Page {
    pub totals: (i64, i64),
    pub truncated: bool,
    pub partial_month: bool,
    pub tags: Vec<girocrab_core::tags::BookingTag>,
    pub filtered: HashMap<i64, (i64, i64)>,
}

impl Page {
    pub fn kpi(&self, r: &Row) -> (i64, i64) {
        self.filtered
            .get(&r.id)
            .copied()
            .unwrap_or((r.kpi_income_cents, r.kpi_expense_cents))
    }
}

#[derive(Default, Clone)]
pub struct Report {
    pub income: i64,
    pub expenses: i64,
    pub spending: Vec<Slice>,
    pub earnings: Vec<Slice>,
    pub by_tag: Vec<Slice>,
    pub currency: String,
    pub local: bool,
}

impl Report {
    /// Search and document presence are Windows-only predicates on the held rows.
    pub fn visible(
        rows: &[&Row],
        currency: String,
        page: &Page,
        category: Option<&Category>,
    ) -> Self {
        let mut report = Self {
            currency,
            local: true,
            ..Default::default()
        };
        let mut spending = vec![];
        let mut earnings = vec![];
        let mut by_tag = vec![];
        for r in rows.iter().filter(|r| r.currency == report.currency) {
            let (inc, exp) = page.kpi(r);
            report.income += inc;
            report.expenses -= exp;
            // Keep the scope of the filtered shares. Without a category filter the
            // core cannot break a local selection down by part, so show a separate group.
            let (name, color) = if r.split_count > 0 {
                category.map_or(("Aufteilungen", ""), |c| {
                    (c.path.as_str(), c.color_hex.as_str())
                })
            } else if r.category_name.is_empty() {
                ("Ohne Kategorie", "")
            } else {
                (r.category_name.as_str(), r.category_color_hex.as_str())
            };
            if inc != 0 {
                add(&mut earnings, name, color, inc);
            }
            if exp != 0 {
                add(&mut spending, name, color, -exp);
            }
            let amount = r.shown_cents.unwrap_or(r.amount_cents);
            for t in &r.tags {
                add(&mut by_tag, &t.name, &t.color_hex, amount);
            }
        }
        spending.retain(|s| s.cents > 0);
        earnings.retain(|s| s.cents > 0);
        report.spending = finish(spending, 6);
        report.earnings = finish(earnings, 6);
        report.by_tag = finish_tags(by_tag, 8);
        report
    }
}

/// Merge the sidebar, amount dialog and filter bar. Contradictory choices mean zero hits.
pub fn query(target: Target, amount: AmountFilter, bar: &Filter) -> Option<BookingFilter> {
    let mut f = nav::booking_filter(target);
    amount.apply(&mut f);
    f.date_from = (!bar.from_date.is_empty()).then(|| bar.from_date.clone());
    f.tag_ids.extend(bar.tag);
    f.uncategorized_only |= bar.uncategorized_only;
    if f.uncategorized_only && f.category_id.is_some() {
        return None;
    }
    match bar.status {
        StatusFilter::Checked | StatusFilter::Unchecked => {
            let checked = bar.status == StatusFilter::Checked;
            if f.checked.is_some_and(|c| c != checked) {
                return None;
            }
            f.checked = Some(checked);
        }
        StatusFilter::Income | StatusFilter::Expenses => {
            let d = if bar.status == StatusFilter::Income {
                BookingDirection::Income
            } else {
                BookingDirection::Expense
            };
            if f.direction != BookingDirection::All && f.direction != d {
                return None;
            }
            f.direction = d;
        }
        StatusFilter::All => {}
    }
    Some(f)
}

/// Use the category's own sum. Its subtree total would repeat every child in the list.
/// The core reports subtree counts, so remove the direct children's counts once.
fn breakdown(
    vault: &Vault,
    cats: &[Category],
    f: &BookingFilter,
    expenses: bool,
    n: usize,
    uncategorized: (i64, i64),
) -> Result<Vec<Slice>, String> {
    let mut children = HashMap::<i64, u32>::new();
    for c in cats {
        if let Some(parent) = c.parent_id {
            *children.entry(parent).or_default() += c.transaction_count;
        }
    }
    // The core returns parents before children. Restrict a category view to its subtree by id.
    let mut scope = HashSet::new();
    let mut bars = vec![];
    let other = if expenses {
        uncategorized.1
    } else {
        uncategorized.0
    };
    if other > 0 {
        bars.push(Slice {
            name: "Ohne Kategorie".into(),
            cents: other,
            count: 0,
            share: 0.0,
            color_hex: String::new(),
        });
    }
    for c in cats {
        if let Some(root) = f.category_id {
            if c.id != root
                && !(f.include_subcategories && c.parent_id.is_some_and(|p| scope.contains(&p)))
            {
                continue;
            }
            scope.insert(c.id);
        }
        let income = matches!(
            c.effective_role,
            CategoryRole::Salary | CategoryRole::Income
        );
        if income == expenses || c.effective_role == CategoryRole::Neutral {
            continue;
        }
        let count = c
            .transaction_count
            .saturating_sub(children.get(&c.id).copied().unwrap_or_default());
        if count == 0 {
            continue;
        }
        // Investment sales and loan payouts are neutral, even in a mixed-sign split.
        // Only these roles need the core's per-entry expense KPI rather than a net sum.
        let cents = if matches!(
            c.effective_role,
            CategoryRole::Investment | CategoryRole::Loan
        ) {
            aggregate(
                vault,
                &BookingFilter {
                    category_id: Some(c.id),
                    include_subcategories: false,
                    ..f.clone()
                },
            )?
            .1
        } else if expenses {
            -c.own_total_cents
        } else {
            c.own_total_cents
        };
        if cents <= 0 {
            continue;
        }
        bars.push(Slice {
            name: c.path.clone(),
            color_hex: c.color_hex.clone(),
            cents,
            count: count as usize,
            share: 0.0,
        });
    }
    Ok(finish(bars, n))
}

/// The same core pass as selection_flow, with the expense KPI that excludes sales and
/// includes loan instalments. Skip every row: a zero limit would enrich the entire vault.
fn aggregate(vault: &Vault, f: &BookingFilter) -> Result<(i64, i64), String> {
    let page = vault
        .list_transactions(BookingFilter {
            offset: u32::MAX,
            limit: 1,
            ..f.clone()
        })
        .map_err(|e| e.to_string())?;
    Ok((page.flow.income_cents, -page.expense_cents))
}

fn uncategorized(
    vault: &Vault,
    f: &BookingFilter,
    totals: Option<(i64, i64)>,
) -> Result<(i64, i64), String> {
    if f.category_id.is_some() {
        return Ok((0, 0));
    }
    if f.uncategorized_only
        && let Some(sums) = totals
    {
        return Ok(sums);
    }
    aggregate(
        vault,
        &BookingFilter {
            uncategorized_only: true,
            ..f.clone()
        },
    )
}

fn sums(vault: &Vault, f: &BookingFilter) -> Result<Vec<Category>, String> {
    if f.uncategorized_only {
        return Ok(vec![]);
    }
    vault
        .list_categories_filtered_amount(
            f.date_from.clone(),
            f.date_to.clone(),
            f.account_ids.clone(),
            f.checked,
            f.direction,
            f.amount_min_cents,
            f.amount_max_cents,
            f.tag_ids.clone(),
            f.untagged_only,
        )
        .map_err(|e| e.to_string())
}

pub fn top_spending(
    vault: &Vault,
    target: Target,
    amount: AmountFilter,
    year: i32,
    month: u32,
) -> Result<Vec<crate::cockpit::Budget>, String> {
    let mut f = nav::booking_filter(target);
    amount.apply(&mut f);
    f.date_from = Some(format!("{year:04}-{month:02}-01"));
    let first = jiff::civil::Date::new(year as i16, month as i8, 1).map_err(|e| e.to_string())?;
    f.date_to = Some(first.last_of_month().to_string());
    let other = uncategorized(vault, &f, None)?;
    let bars = breakdown(vault, &sums(vault, &f)?, &f, true, 4, other)?;
    let largest = bars.first().map_or(1, |b| b.cents);
    Ok(bars
        .into_iter()
        .map(|b| crate::cockpit::Budget {
            name: b.name,
            spent_cents: b.cents,
            limit_cents: None,
            progress: b.cents as f32 / largest as f32,
            color_hex: b.color_hex,
        })
        .collect())
}

/// Reuse the page's full sums as long as the committed filter still matches.
pub fn load(
    vault: &Vault,
    f: BookingFilter,
    currency: String,
    page: Option<(i64, i64)>,
) -> Result<Report, String> {
    let (income, expenses) = match page {
        Some(totals) => totals,
        None => aggregate(vault, &f)?,
    };
    let cats = sums(vault, &f)?;
    let other = uncategorized(vault, &f, Some((income, expenses)))?;
    let spending = breakdown(vault, &cats, &f, true, 6, other)?;
    let earnings = breakdown(vault, &cats, &f, false, 6, other)?;
    let labels: HashMap<_, _> = vault
        .list_tags()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|t| (t.id, t))
        .collect();
    // tag_totals deliberately ignores its tag selector. With an active tag only its own
    // total belongs to this view, never the independent totals of other tags.
    let mut by_tag = vec![];
    for t in vault.tag_totals(f.clone()).map_err(|e| e.to_string())? {
        let Some(id) = t.tag_id else { continue };
        if !f.tag_ids.is_empty() && !f.tag_ids.contains(&id) {
            continue;
        }
        if let Some(tag) = labels.get(&id) {
            by_tag.push(Slice {
                name: tag.name.clone(),
                color_hex: tag.color_hex.clone(),
                cents: t.sum_cents,
                count: t.booking_count as usize,
                share: 0.0,
            });
        }
    }
    Ok(Report {
        income,
        expenses,
        spending,
        earnings,
        by_tag: finish_tags(by_tag, 8),
        currency,
        local: false,
    })
}

#[cfg(test)]
mod aggregate_tests {
    use super::*;
    #[test]
    fn contradictory_filters_never_widen_the_query() {
        let bar = Filter {
            status: StatusFilter::Checked,
            ..Default::default()
        };
        assert!(query(Target::NewBookings, Default::default(), &bar).is_none());
        let bar = Filter {
            status: StatusFilter::Expenses,
            ..Default::default()
        };
        assert!(
            query(
                Target::AllAccounts,
                AmountFilter::parse("", "", 1).unwrap(),
                &bar,
            )
            .is_none()
        );
        let bar = Filter {
            uncategorized_only: true,
            ..Default::default()
        };
        assert!(query(Target::Category(1), Default::default(), &bar).is_none());
    }

    #[test]
    fn filtered_kpis_keep_purchases_separate_from_sales_and_count_refunds() {
        let path = crate::test_tmp::path("analysis-roles.sqlite");
        let v = Vault::open(path.display().to_string(), vec![7; 32]).unwrap();
        let account = v
            .create_offline_account(
                "Kasse".into(),
                girocrab_core::AccountKind::Cash,
                "EUR".into(),
                0,
            )
            .unwrap();
        let category = |name: &str, role| {
            let id = v
                .create_category(name.into(), None, "cart".into(), "#2F6FDB".into())
                .unwrap();
            v.set_category_role(id, Some(role)).unwrap();
            id
        };
        let investment = category("Anlage", CategoryRole::Investment);
        let shopping = category("Einkauf", CategoryRole::Consumption);
        let loan = category("Kreditrate", CategoryRole::Loan);
        for (cents, cat) in [
            (-10000, Some(investment)),
            (15000, Some(investment)),
            (-5000, Some(shopping)),
            (2000, Some(shopping)),
            (-4000, Some(loan)),
            (-700, None),
        ] {
            v.save_manual_booking(
                account,
                None,
                girocrab_core::offline::ManualBookingSetup {
                    booking_date: "2026-03-02".into(),
                    amount_cents: cents,
                    counterparty: "Beispiel".into(),
                    purpose: "Test".into(),
                    category_id: cat,
                    note: String::new(),
                },
            )
            .unwrap();
        }
        let target = Target::Account(account);
        let f = query(
            target,
            Default::default(),
            &Filter {
                from_date: "2026-03-01".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let all = v.list_transactions(f.clone()).unwrap();
        let report = load(&v, f, "EUR".into(), None).unwrap();
        assert_eq!(report.expenses, -all.expense_cents);
        assert_eq!(report.expenses, 17700);
        let amounts: Vec<_> = report.spending.iter().map(|b| b.cents).collect();
        assert_eq!(amounts, vec![10000, 4000, 3000, 700]);
        let top = top_spending(&v, target, Default::default(), 2026, 3).unwrap();
        assert_eq!(top[0].spent_cents, 10000);
        assert_eq!(top.last().unwrap().name, "Ohne Kategorie");
        let alone = top_spending(&v, Target::Uncategorized, Default::default(), 2026, 3).unwrap();
        assert_eq!(alone.len(), 1);
        assert_eq!(alone[0].spent_cents, 700);
    }

    #[test]
    fn split_category_and_tag_do_not_depend_on_page_size() {
        let path = crate::test_tmp::path("analysis-page.sqlite");
        let v = Vault::open(path.display().to_string(), vec![7; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let all = v.list_transactions(Default::default()).unwrap();
        let b = all
            .transactions
            .iter()
            .find(|r| r.amount_cents == -8240 && r.parts.len() == 2)
            .unwrap();
        let id = b.parts[0].category_id.unwrap();
        let tag = v
            .create_tag("Testaufteilung".into(), String::new())
            .unwrap();
        // a split booking's tags belong to its parts (#2773): the tag sits on the part in `id`
        v.set_part_tags(b.id, b.parts[0].uuid.clone(), vec![tag.id])
            .unwrap();
        let f = nav::booking_filter(Target::Category(id));
        let full = v.list_transactions(f.clone()).unwrap();
        let (_, _, page) =
            crate::load_rows(&v, Target::Category(id), 1, Default::default()).unwrap();
        assert_eq!(page.totals, (full.income_cents, -full.expense_cents));
        let report = load(&v, f.clone(), "EUR".into(), Some(page.totals)).unwrap();
        assert_eq!(
            report
                .by_tag
                .iter()
                .find(|s| s.name == tag.name)
                .unwrap()
                .cents,
            -5890
        );
        // A category-filtered day uses the visible part, even with no other rows.
        let (rows, _, _) = crate::load_rows(
            &v,
            Target::Category(id),
            crate::ROW_LIMIT,
            Default::default(),
        )
        .unwrap();
        let split = rows.iter().find(|r| r.id == b.id).unwrap();
        assert_eq!(crate::cockpit::group_by_day(&[split])[0].sum_cents, -5890);
        assert_eq!(
            crate::daily::selection_summary([split]).main.movement,
            -8240
        );
        assert!(
            !Filter {
                uncategorized_only: true,
                ..Default::default()
            }
            .matches(split)
        );
        let mut tagged = f;
        tagged.tag_ids = vec![tag.id];
        let report = load(&v, tagged.clone(), "EUR".into(), None).unwrap();
        assert_eq!(report.spending.len(), 1);
        assert!(report.spending[0].name.ends_with("Supermarkt"));
        assert_eq!((report.spending[0].cents, report.expenses), (5890, 5890));
        assert_eq!(report.income, 0);

        // Two parts in the same category are two category entries but one tagged booking.
        v.set_transaction_splits(
            b.id,
            [-5890, -2350]
                .into_iter()
                .map(|amount_cents| girocrab_core::TransactionSplitInput {
                    uuid: None,
                    category_id: Some(id),
                    amount_cents,
                    note: String::new(),
                })
                .collect(),
        )
        .unwrap();
        // the new parts carry no tag yet (#2773): tag both
        let page = v.list_transactions(Default::default()).unwrap();
        let row = page.transactions.iter().find(|r| r.id == b.id).unwrap();
        for part in &row.parts {
            v.set_part_tags(b.id, part.uuid.clone(), vec![tag.id])
                .unwrap();
        }
        let same = load(&v, tagged, "EUR".into(), None).unwrap();
        assert_eq!(same.spending.len(), 1);
        assert_eq!((same.spending[0].count, same.spending[0].cents), (2, 8240));
        assert_eq!(same.by_tag.len(), 1);
        assert_eq!((same.by_tag[0].count, same.by_tag[0].cents), (1, -8240));
        assert_eq!(same.expenses, 8240);
    }
}

/// One bar of a breakdown: name, summed cents, entry count, share of the total (0..=1).
#[derive(Clone)]
pub struct Slice {
    pub name: String,
    pub color_hex: String,
    pub cents: i64,
    pub count: usize,
    pub share: f32,
}

fn finish(mut v: Vec<Slice>, n: usize) -> Vec<Slice> {
    v.sort_by_key(|s| std::cmp::Reverse(s.cents));
    let total: i64 = v.iter().map(|s| s.cents).sum();
    v.truncate(n);
    for s in &mut v {
        s.share = if total > 0 {
            s.cents as f32 / total as f32
        } else {
            0.0
        };
    }
    v
}

fn add(v: &mut Vec<Slice>, name: &str, color: &str, cents: i64) {
    match v.iter_mut().find(|s| s.name == name) {
        Some(s) => {
            s.cents += cents;
            s.count += 1;
        }
        None => v.push(Slice {
            name: name.to_string(),
            color_hex: color.to_string(),
            cents,
            count: 1,
            share: 0.0,
        }),
    }
}

fn finish_tags(mut v: Vec<Slice>, n: usize) -> Vec<Slice> {
    let total: i64 = v.iter().map(|s| s.cents.abs()).sum();
    v.sort_by_key(|s| std::cmp::Reverse(s.cents.abs()));
    v.truncate(n);
    for s in &mut v {
        s.share = if total > 0 {
            s.cents.abs() as f32 / total as f32
        } else {
            0.0
        };
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cents: i64, cat: &str, tags: &[&str]) -> Row {
        let mut r = crate::cockpit::tests::row("2026-11-01", cents, cat);
        r.tags = tags
            .iter()
            .enumerate()
            .map(|(i, n)| girocrab_core::tags::BookingTag {
                id: i as i64,
                name: n.to_string(),
                color_hex: "#00ff00".into(),
            })
            .collect();
        r
    }

    /// ADR 0003: the core's KPI share decides, not the sign of the amount. A refund (+30
    /// next to -100) lowers its category's expense slice to 70 instead of raising it to 130;
    /// money out of an income category lowers the income.
    #[test]
    fn breakdown_follows_the_role_not_the_sign() {
        let rows = [
            row(-100, "A", &[]),
            Row {
                kpi_income_cents: 0,
                kpi_expense_cents: 30,
                ..row(30, "A", &[])
            },
            Row {
                kpi_income_cents: -700,
                kpi_expense_cents: 0,
                ..row(-700, "B", &[])
            },
        ];
        let refs: Vec<&Row> = rows.iter().collect();
        let report = Report::visible(&refs, "EUR".into(), &Page::default(), None);
        let c = report.spending;
        assert_eq!((c.len(), c[0].name.as_str(), c[0].cents), (1, "A", 70));
        assert!(report.earnings.is_empty());
        assert_eq!((report.income, report.expenses), (-700, 70));
    }

    #[test]
    fn local_search_honours_the_displayed_share_without_changing_the_selection() {
        let mut split = row(-8240, "Lebensmittel, Haushalt", &["Test"]);
        split.split_count = 2;
        let mut page = Page::default();
        page.filtered.insert(split.id, (0, -5890));
        split.shown_cents = Some(-5890);
        let report = Report::visible(&[&split], "EUR".into(), &page, None);
        assert!(report.local);
        assert_eq!(report.expenses, 5890);
        assert_eq!(report.spending[0].cents, 5890);
        assert_eq!(report.by_tag[0].cents, -5890);
        assert_eq!(split.kpi_expense_cents, -8240);
        let other = row(-110, "Supermarkt", &[]);
        for rows in [[&split, &other], [&other, &split]] {
            let days = crate::cockpit::group_by_day(&rows);
            assert_eq!(days.len(), 1);
            assert_eq!(days[0].sum_cents, -6000);
        }
        let selected = crate::daily::selection_summary([&split]);
        assert_eq!(
            (selected.main.movement, selected.main.expense),
            (-8240, -8240)
        );
    }

    #[test]
    fn breakdown_and_tags() {
        let rows = [
            row(-300, "A", &["x"]),
            row(-100, "B", &["x", "y"]),
            row(500, "A", &[]),
        ];
        let refs: Vec<&Row> = rows.iter().collect();
        let report = Report::visible(&refs, "EUR".into(), &Page::default(), None);
        let c = report.spending;
        assert_eq!(c[0].name, "A");
        assert!((c[0].share - 0.75).abs() < 1e-6);
        let t = report.by_tag;
        assert_eq!(t[0].name, "x");
        assert_eq!(t[0].count, 2);
        assert_eq!(t[0].cents, -400);
        assert_eq!((report.income, report.expenses), (500, 400));
    }
}
