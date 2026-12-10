//! Inline analytics over the filtered booking rows: category breakdown and tag evaluation.

use crate::daily::Row;

/// One bar of a breakdown: name, summed cents, booking count, share of the total (0..=1).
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

/// Top categories of expenses (`expenses`) or income by the core's classification (ADR 0003):
/// what each booking adds to the KPI tiles; transfers add nothing. Signed: a refund lowers
/// its category's slice, a category that nets to nothing or a gain is left out.
pub fn categories(rows: &[&Row], expenses: bool, n: usize) -> Vec<Slice> {
    let mut v = Vec::new();
    for r in rows {
        let cents = if expenses {
            -r.kpi_expense_cents
        } else {
            r.kpi_income_cents
        };
        if cents == 0 {
            continue;
        }
        let name = if r.category_name.is_empty() {
            "Ohne Kategorie"
        } else {
            &r.category_name
        };
        add(&mut v, name, &r.category_color_hex, cents);
    }
    v.retain(|s| s.cents > 0);
    finish(v, n)
}

/// Net sum (income − expenses, in cents) per tag; share is relative to the sum of absolute values.
pub fn tags(rows: &[&Row], n: usize) -> Vec<Slice> {
    let mut v = Vec::new();
    for r in rows.iter().filter(|r| !r.transfer) {
        for t in &r.tags {
            add(&mut v, &t.name, &t.color_hex, r.amount_cents);
        }
    }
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

/// (income, expenses, net) cents of the rows by the core's classification (ADR 0003), the
/// same figures as the KPI tiles; transfers add nothing.
pub fn totals(rows: &[&Row]) -> (i64, i64, i64) {
    let inc: i64 = rows.iter().map(|r| r.kpi_income_cents).sum();
    let exp: i64 = rows.iter().map(|r| -r.kpi_expense_cents).sum();
    (inc, exp, inc - exp)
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
        let c = categories(&refs, true, 5);
        assert_eq!((c.len(), c[0].name.as_str(), c[0].cents), (1, "A", 70));
        assert!(categories(&refs, false, 5).is_empty());
        assert_eq!(totals(&refs), (-700, 70, -770));
    }

    #[test]
    fn breakdown_and_tags() {
        let rows = [
            row(-300, "A", &["x"]),
            row(-100, "B", &["x", "y"]),
            row(500, "A", &[]),
        ];
        let refs: Vec<&Row> = rows.iter().collect();
        let c = categories(&refs, true, 5);
        assert_eq!(c[0].name, "A");
        assert!((c[0].share - 0.75).abs() < 1e-6);
        let t = tags(&refs, 5);
        assert_eq!(t[0].name, "x");
        assert_eq!(t[0].count, 2);
        assert_eq!(t[0].cents, -400);
        assert_eq!(totals(&refs), (500, 400, 100));
    }
}
