//! Payments of a loan account per month (#3376): what was due by its stored terms and what the
//! linked bookings paid. Computed on each call, nothing is stored, no balance changes.

use super::conditions::{require_loan, stored};
use super::plan::payment_from_rate;
use super::*;

/// One calendar month of a loan's payments.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LoanPaymentMonth {
    /// `YYYY-MM`.
    pub month: String,
    /// Monthly payment of the stored terms; `None` when they give none.
    pub expected_cents: Option<i64>,
    /// Sum of the linked payments of the month (positive = paid; a refund reduces it).
    pub paid_cents: i64,
    /// `paid_cents` minus `expected_cents` (negative = paid too little); `None` for the current
    /// month while less than `expected_cents` is paid, as the payment may still come.
    pub difference_cents: Option<i64>,
    /// Linked bookings of the month.
    pub payment_count: u32,
}

/// `bookings` are (booking_date, amount_cents) as seen from the paying account. The months run
/// from the first booking to `today`, or to a later booking.
fn by_month(
    bookings: &[(String, i64)],
    expected: Option<i64>,
    today: Date,
) -> Vec<LoanPaymentMonth> {
    let index = |d: Date| i32::from(d.year()) * 12 + i32::from(d.month()) - 1;
    let mut paid: HashMap<i32, (i64, u32)> = HashMap::new();
    for (date, amount) in bookings {
        if let Some(d) = parse_iso(date) {
            let m = paid.entry(index(d)).or_default();
            m.0 -= amount;
            m.1 += 1;
        }
    }
    let Some(&first) = paid.keys().min() else {
        return Vec::new();
    };
    let last = paid.keys().max().map_or(first, |&m| m.max(index(today)));
    (first..=last)
        .map(|i| {
            let (paid_cents, payment_count) = paid.get(&i).copied().unwrap_or_default();
            LoanPaymentMonth {
                month: format!("{:04}-{:02}", i.div_euclid(12), i.rem_euclid(12) + 1),
                expected_cents: expected,
                paid_cents,
                difference_cents: expected
                    .map(|e| paid_cents - e)
                    .filter(|&d| i != index(today) || d >= 0),
                payment_count,
            }
        })
        .collect()
}

#[uniffi::export]
impl Vault {
    /// Due and paid amounts of a loan account per month, oldest first; empty without a linked
    /// payment. Every month is compared with the terms as stored now (no history of terms).
    /// A repayment rate gives a monthly payment only when the loan amount is known.
    pub fn loan_payment_history(
        &self,
        account_id: i64,
    ) -> Result<Vec<LoanPaymentMonth>, CoreError> {
        let db = self.db()?;
        require_loan(&db, account_id)?;
        let terms = stored(&db, account_id)?.map(|s| s.0).unwrap_or_default();
        let expected = match (terms.payment_cents, terms.repayment_rate_ppm) {
            (None, Some(repayment)) => {
                let (interest, original) = match load_setup(&db, account_id)? {
                    Some(s) => (s.interest_rate_ppm, s.original_cents),
                    None => {
                        let initial: Option<i64> = db.query_row(
                            "SELECT initial_balance_cents FROM accounts WHERE id = ?1",
                            [account_id],
                            |r| r.get(0),
                        )?;
                        (terms.interest_rate_ppm, initial.map(i64::abs))
                    }
                };
                original
                    .filter(|o| *o > 0)
                    .map(|o| payment_from_rate(o.into(), interest.unwrap_or(0), repayment))
            }
            (payment, _) => payment,
        };
        let bookings = linked_bookings(&db, account_id)?;
        Ok(by_month(&bookings, expected, crate::dates::today()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loans::tests::{balance, seed, temp_vault};

    fn month(m: &LoanPaymentMonth) -> (&str, i64, Option<i64>, u32) {
        (&m.month, m.paid_cents, m.difference_cents, m.payment_count)
    }

    #[test]
    fn months_run_from_the_first_payment_to_today_with_gaps() {
        let bookings = [
            ("2025-11-28".to_string(), -300_00),
            ("2026-01-02".to_string(), -300_00),
            ("2026-01-30".to_string(), -310_00),
        ];
        let today = parse_iso("2026-02-10").unwrap();
        let months = by_month(&bookings, Some(300_00), today);
        assert_eq!(
            months.iter().map(month).collect::<Vec<_>>(),
            [
                ("2025-11", 300_00, Some(0), 1),
                ("2025-12", 0, Some(-300_00), 0),
                ("2026-01", 610_00, Some(310_00), 2),
                ("2026-02", 0, None, 0),
            ]
        );
        assert!(by_month(&[], Some(300_00), today).is_empty());
        let open = by_month(&bookings[..1], None, parse_iso("2025-11-30").unwrap());
        assert_eq!(month(&open[0]), ("2025-11", 300_00, None, 1));
    }

    #[test]
    fn the_current_month_shows_no_shortfall_yet() {
        let today = parse_iso("2026-02-10").unwrap();
        let current = |amount: i64| {
            let bookings = [("2026-02-02".to_string(), amount)];
            by_month(&bookings, Some(300_00), today)[0].difference_cents
        };
        assert_eq!(current(-299_99), None);
        assert_eq!(current(-300_00), Some(0));
        assert_eq!(current(-350_00), Some(50_00));
    }

    #[test]
    fn a_bank_loan_compares_its_linked_payments_with_the_stored_terms() {
        let (v, _dir) = temp_vault();
        let (_, rates, _) = seed(&v);
        let loan = v
            .create_offline_loan("Darlehen".into(), "EUR".into(), 12_000_00, 8_000_00)
            .unwrap();
        assert!(v.loan_payment_history(loan).unwrap().is_empty());
        v.set_booking_loan(rates[0], Some(loan)).unwrap();
        let before = balance(&v, loan);
        let due = |c: LoanConditions| {
            v.set_loan_conditions(loan, c).unwrap();
            let first = v.loan_payment_history(loan).unwrap().remove(0);
            assert_eq!(
                (first.month.as_str(), first.paid_cents),
                ("2026-08", 300_00)
            );
            first.expected_cents
        };
        assert_eq!(due(LoanConditions::default()), None);
        let payment = LoanConditions {
            payment_cents: Some(250_00),
            ..Default::default()
        };
        assert_eq!(due(payment), Some(250_00));
        // 12,000.00 at 3 % interest and 2 % repayment
        let rate = LoanConditions {
            interest_rate_ppm: Some(30_000),
            repayment_rate_ppm: Some(20_000),
            ..Default::default()
        };
        assert_eq!(due(rate), Some(50_00));
        assert_eq!(balance(&v, loan), before);
        assert!(v.loan_payment_history(rates[0] + 9999).is_err());
    }
}
