//! Repayment plan calculator (GiroCrab/GiroCrab#2247, nothing is stored).
//!
//! Payments fall due on the start day each month (the last day of a shorter
//! month). Interest is [`interest`] (actual/365), added at each step like in
//! `compute_status`. The last payment is the remainder; after `MAX_MONTHS`
//! payments the plan stops without a payoff date. Years sum the months.

use super::*;
use crate::dates::{clamped_ymd, iso};

/// Input of the calculator; tied to no account, so any loan can use it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LoanScheduleInput {
    pub start_date: String,
    pub balance_cents: i64,
    pub interest_rate_ppm: Option<i64>,
    /// 0 or less = no plan.
    pub payment_cents: i64,
}

/// One month (`2027-03`) or one year (`2027`) of the plan.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LoanSchedulePeriod {
    pub period: String,
    pub payment_cents: i64,
    pub interest_cents: i64,
    pub principal_cents: i64,
    pub balance_cents: i64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LoanSchedule {
    pub start_date: String,
    pub start_balance_cents: i64,
    pub months: Vec<LoanSchedulePeriod>,
    pub years: Vec<LoanSchedulePeriod>,
    pub payoff_date: Option<String>,
    pub total_interest_cents: i64,
}

/// `YYYY-MM-DD` exactly: ten characters, a real day, no trailing text
/// (`parse_iso` alone reads only the first ten characters).
pub(super) fn strict_date(s: &str) -> CoreResult<Date> {
    parse_iso(s)
        .filter(|d| iso(*d) == s)
        .ok_or_else(|| CoreError::invalid(tr("Ungültiges Stichtagsdatum.")))
}

/// Pure calculation, no database and no clock.
pub(super) fn compute_schedule(input: &LoanScheduleInput) -> CoreResult<LoanSchedule> {
    let start = strict_date(&input.start_date)?;
    let ppm = input.interest_rate_ppm.unwrap_or(0);
    if !(0..=MAX_RATE_PPM).contains(&ppm) {
        return Err(CoreError::invalid(tr(
            "Der Zinssatz muss zwischen 0 und 30 % liegen.",
        )));
    }
    let mut plan = LoanSchedule {
        start_date: input.start_date.clone(),
        start_balance_cents: input.balance_cents,
        months: vec![],
        years: vec![],
        payoff_date: None,
        total_interest_cents: 0,
    };
    let (mut balance, payment) = (input.balance_cents, input.payment_cents);
    if balance <= 0 || payment <= 0 {
        return Ok(plan);
    }
    let (mut last, mut month_index) = (start, start.year() as i32 * 12 + start.month() as i32 - 1);
    for _ in 0..MAX_MONTHS {
        month_index += 1;
        let Some(due) = clamped_ymd(
            month_index.div_euclid(12),
            month_index.rem_euclid(12) as u32 + 1,
            start.day() as u32,
        ) else {
            break;
        };
        let int = interest(balance, ppm, crate::dates::days_between(last, due));
        balance = balance.saturating_add(int);
        let paid = payment.min(balance);
        balance -= paid;
        last = due;
        plan.total_interest_cents = plan.total_interest_cents.saturating_add(int);
        plan.months.push(LoanSchedulePeriod {
            period: iso(due)[..7].to_string(),
            payment_cents: paid,
            interest_cents: int,
            principal_cents: paid - int,
            balance_cents: balance,
        });
        if balance == 0 {
            plan.payoff_date = Some(iso(due));
            break;
        }
    }
    for m in &plan.months {
        let year = &m.period[..4];
        match plan.years.last_mut().filter(|y| y.period == year) {
            Some(y) => {
                y.payment_cents += m.payment_cents;
                y.interest_cents = y.interest_cents.saturating_add(m.interest_cents);
                y.principal_cents += m.principal_cents;
                y.balance_cents = m.balance_cents;
            }
            None => plan.years.push(LoanSchedulePeriod {
                period: year.to_string(),
                ..m.clone()
            }),
        }
    }
    Ok(plan)
}

#[uniffi::export]
pub fn loan_schedule_for(input: LoanScheduleInput) -> Result<LoanSchedule, CoreError> {
    compute_schedule(&input)
}

#[uniffi::export]
impl Vault {
    /// Plan of a manual loan from its Stand with the last counted payment (none
    /// = empty plan). Other accounts: `NotFound` (rate and payment not stored).
    pub fn loan_schedule(&self, account_id: i64) -> Result<LoanSchedule, CoreError> {
        let db = self.db()?;
        let setup = require_setup(&db, account_id)?;
        let st = compute_status(&setup, &linked_bookings(&db, account_id)?);
        compute_schedule(&LoanScheduleInput {
            start_date: st.as_of_date,
            balance_cents: st.remaining_cents,
            interest_rate_ppm: setup.interest_rate_ppm,
            payment_cents: st.last_payment_cents.unwrap_or(0),
        })
    }
}
