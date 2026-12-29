//! Terms of a loan account (#2247): rate, initial repayment rate or monthly payment, end of the
//! fixed-rate period. Kept in their own table, not in `loan_terms`: a row there makes an account a
//! manual loan whose balance GiroCrab computes (`is_manual_loan`), which a bank loan must not be.
//! When vaults are merged, the row of an account with the newer `updated_ms` wins (`merge_attached`).

use rusqlite::{Connection, OptionalExtension, params};

use std::collections::HashMap;

use super::{MAX_RATE_PPM, is_manual_loan, load_setup};
use crate::dates::{next_version_stamp, parse_iso};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::schema::has_table;
use crate::vault::Vault;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS loan_conditions (
    account_id            INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    interest_rate_ppm     INTEGER,            -- nominal rate p.a. in millionths; NULL for a manual loan (see loan_terms)
    repayment_rate_ppm    INTEGER,            -- initial repayment rate p.a. in millionths
    payment_cents         INTEGER,            -- monthly payment in the account's currency
    fixed_until           TEXT,               -- end of the fixed-rate period, YYYY-MM-DD
    updated_ms            INTEGER NOT NULL DEFAULT 0
);";

/// What the user knows about a loan's terms. Names and units follow the schedule calculator:
/// millionths (4.99 % = 49_900), cents in the account's currency, `YYYY-MM-DD`.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LoanConditions {
    /// Nominal interest rate p.a.; of a manual loan always the one of its setup.
    pub interest_rate_ppm: Option<i64>,
    /// Initial repayment rate p.a. (alternative to `payment_cents`).
    pub repayment_rate_ppm: Option<i64>,
    /// Monthly payment (alternative to `repayment_rate_ppm`).
    pub payment_cents: Option<i64>,
    /// End of the fixed-rate period, `YYYY-MM-DD`.
    pub fixed_until: Option<String>,
}

pub(super) fn stored(
    conn: &Connection,
    account_id: i64,
) -> CoreResult<Option<(LoanConditions, i64)>> {
    Ok(conn
        .query_row(
            "SELECT interest_rate_ppm, repayment_rate_ppm, payment_cents, fixed_until, updated_ms
               FROM loan_conditions WHERE account_id = ?1",
            [account_id],
            |r| {
                Ok((
                    LoanConditions {
                        interest_rate_ppm: r.get(0)?,
                        repayment_rate_ppm: r.get(1)?,
                        payment_cents: r.get(2)?,
                        fixed_until: r.get(3)?,
                    },
                    r.get(4)?,
                ))
            },
        )
        .optional()?)
}

pub(super) fn require_loan(conn: &Connection, account_id: i64) -> CoreResult<()> {
    let is_loan = conn
        .query_row(
            "SELECT 1 FROM accounts WHERE id = ?1 AND kind = 'loan' AND deleted_ms IS NULL",
            [account_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if is_loan {
        return Ok(());
    }
    Err(CoreError::NotFound {
        what: trf("Darlehen {0}", &[&account_id]),
    })
}

/// Hands the terms of an imported account (a twin folded into its bank account) on to the bank
/// account, by the rule of the merge: the newer edit wins, the bank account's on a tie; an emptied
/// row counts like any other. The twin keeps no row. The kind is not checked, it travels
/// separately and `loan_conditions` shows the row for loans only.
pub(crate) fn pass_on(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO loan_conditions(account_id, interest_rate_ppm, repayment_rate_ppm,
                                     payment_cents, fixed_until, updated_ms)
         SELECT ?2, interest_rate_ppm, repayment_rate_ppm, payment_cents, fixed_until, updated_ms
           FROM loan_conditions WHERE account_id = ?1
         ON CONFLICT(account_id) DO UPDATE SET
             interest_rate_ppm = excluded.interest_rate_ppm,
             repayment_rate_ppm = excluded.repayment_rate_ppm,
             payment_cents = excluded.payment_cents,
             fixed_until = excluded.fixed_until,
             updated_ms = excluded.updated_ms
          WHERE excluded.updated_ms > loan_conditions.updated_ms",
        params![from, to],
    )?;
    conn.execute("DELETE FROM loan_conditions WHERE account_id = ?1", [from])?;
    Ok(())
}

/// Checks the values; 0 for a rate means "none". `manual_rate` is the rate of a manual loan.
fn validate(c: &LoanConditions, manual_rate: Option<Option<i64>>) -> CoreResult<LoanConditions> {
    let rate_ok = |r: i64| (0..=MAX_RATE_PPM).contains(&r);
    if c.interest_rate_ppm.is_some_and(|r| !rate_ok(r)) {
        return Err(CoreError::invalid(tr(
            "Der Zinssatz muss zwischen 0 und 30 % liegen.",
        )));
    }
    let interest = c.interest_rate_ppm.filter(|r| *r > 0);
    if let Some(own) = manual_rate
        && interest.is_some_and(|r| Some(r) != own)
    {
        return Err(CoreError::invalid(tr(
            "Der Zinssatz eines manuellen Darlehens steht in dessen Einstellungen.",
        )));
    }
    if c.repayment_rate_ppm.is_some_and(|r| !rate_ok(r)) {
        return Err(CoreError::invalid(tr(
            "Der Tilgungssatz darf höchstens 30 % betragen und nicht negativ sein.",
        )));
    }
    let repayment = c.repayment_rate_ppm.filter(|r| *r > 0);
    if c.payment_cents.is_some_and(|p| p <= 0) {
        return Err(CoreError::invalid(tr(
            "Die Monatsrate muss größer als 0 sein.",
        )));
    }
    if repayment.is_some() && c.payment_cents.is_some() {
        return Err(CoreError::invalid(tr(
            "Bitte Monatsrate oder Tilgungssatz angeben, nicht beides.",
        )));
    }
    if let Some(d) = &c.fixed_until
        && !parse_iso(d).is_some_and(|x| x.to_string() == *d)
    {
        return Err(CoreError::invalid(tr(
            "Das Ende der Zinsbindung muss ein Datum der Form JJJJ-MM-TT sein.",
        )));
    }
    Ok(LoanConditions {
        // A manual loan keeps its rate in `loan_terms` only.
        interest_rate_ppm: interest.filter(|_| manual_rate.is_none()),
        repayment_rate_ppm: repayment,
        payment_cents: c.payment_cents,
        fixed_until: c.fixed_until.clone(),
    })
}

#[uniffi::export]
impl Vault {
    /// The stored terms of a loan account (all `None` when nothing is stored). A manual loan's
    /// rate comes from its setup.
    pub fn loan_conditions(&self, account_id: i64) -> Result<LoanConditions, CoreError> {
        let db = self.db()?;
        require_loan(&db, account_id)?;
        let mut c = stored(&db, account_id)?.map(|s| s.0).unwrap_or_default();
        if is_manual_loan(&db, account_id)? {
            c.interest_rate_ppm = load_setup(&db, account_id)?.and_then(|s| s.interest_rate_ppm);
        }
        Ok(c)
    }

    /// Stores the terms of a loan account; all `None` clears them. Unchanged values write nothing.
    pub fn set_loan_conditions(
        &self,
        account_id: i64,
        conditions: LoanConditions,
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        require_loan(&tx, account_id)?;
        let manual_rate = if is_manual_loan(&tx, account_id)? {
            Some(load_setup(&tx, account_id)?.and_then(|s| s.interest_rate_ppm))
        } else {
            None
        };
        let c = validate(&conditions, manual_rate)?;
        let old = stored(&tx, account_id)?;
        if old
            .as_ref()
            .map_or(c == LoanConditions::default(), |o| o.0 == c)
        {
            return Ok(());
        }
        let stamp = next_version_stamp(old.map_or(0, |o| o.1));
        tx.execute(
            "INSERT INTO loan_conditions(account_id, interest_rate_ppm, repayment_rate_ppm, payment_cents, fixed_until, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(account_id) DO UPDATE SET interest_rate_ppm = ?2, repayment_rate_ppm = ?3,
                 payment_cents = ?4, fixed_until = ?5, updated_ms = ?6",
            params![
                account_id,
                c.interest_rate_ppm,
                c.repayment_rate_ppm,
                c.payment_cents,
                c.fixed_until,
                stamp
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// Takes over the terms of an attached vault (`other`): per account the row with the newer
/// `updated_ms` wins; equal stamps keep the own row. A cleared row (all `NULL`) travels too.
/// An account that is a folded twin here (deleted, its bank account live) hands the row to the
/// bank account, like the kind and owner do: on the twin it would be invisible.
pub(crate) fn merge_attached(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    if !has_table(conn, "other", "loan_conditions")? {
        return Ok(());
    }
    type Row = (
        i64,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<String>,
        i64,
    );
    let rows: Vec<Row> = conn
        .prepare(
            "SELECT account_id, interest_rate_ppm, repayment_rate_ppm, payment_cents, fixed_until, updated_ms
             FROM other.loan_conditions",
        )?
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    for (oid, rate, repay, payment, fixed, stamp) in rows {
        if let Some(&mapped) = acc_map.get(&oid) {
            let id = crate::sync_merge::twins::folded_into(conn, mapped)?.unwrap_or(mapped);
            conn.execute(
                "INSERT INTO loan_conditions(account_id, interest_rate_ppm, repayment_rate_ppm, payment_cents, fixed_until, updated_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(account_id) DO UPDATE SET interest_rate_ppm = excluded.interest_rate_ppm,
                     repayment_rate_ppm = excluded.repayment_rate_ppm, payment_cents = excluded.payment_cents,
                     fixed_until = excluded.fixed_until, updated_ms = excluded.updated_ms
                 WHERE excluded.updated_ms > loan_conditions.updated_ms",
                params![id, rate, repay, payment, fixed, stamp],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "conditions_tests.rs"]
mod tests;
