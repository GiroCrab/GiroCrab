//! The distributions behind the reinvestments of an FNZ depot.
//!
//! The portal lists a distribution without its amount and never books it on the cash account; the
//! money shows only as "Wiederanlage Fondsertrag", a purchase (#420). That purchase stays, and
//! [`derive`] puts one `dividend` row with the reinvested amount beside it. It reads the stored
//! rows, so those of an earlier version count without a new fetch.

use std::collections::BTreeSet;

use rusqlite::{Connection, params};

use crate::error::CoreResult;
use crate::models::{SecurityDirection, SecurityTransaction};
use crate::security_transactions::{NET_ONLY_SUFFIX, list, upsert, withdraw};

/// Added to the `external_id` of a reinvestment for the distribution behind it.
const ID_SUFFIX: &str = ":ertrag";
/// Days between a distribution stated with its amount and its reinvestment.
const SAME_PAYMENT_DAYS: i64 = 14;

/// By the portal's type name, the start of the stored text.
fn is_reinvestment(t: &SecurityTransaction) -> bool {
    let text = t.booking_text.to_lowercase();
    t.direction == SecurityDirection::Buy
        && t.value_cents > 0
        && text.contains("wiederanlage")
        && (text.contains("fondsertrag") || text.contains("ausschüttung"))
}

/// The portal states this distribution itself, with its amount: that row is the payment.
fn is_stated(t: &SecurityTransaction, rows: &[SecurityTransaction]) -> bool {
    let day = |t: &SecurityTransaction| crate::dates::parse_iso(&t.booking_date);
    rows.iter().any(|d| {
        d.direction == SecurityDirection::Dividend
            && !d.external_id.ends_with(ID_SUFFIX)
            && d.value_cents > 0
            && d.isin == t.isin
            && day(d)
                .zip(day(t))
                .is_some_and(|(a, b)| crate::dates::days_between(a, b).abs() <= SAME_PAYMENT_DAYS)
    })
}

/// In the currency the portal states, never converted. Units and price are those of the purchase;
/// gross amount and tax are not in the journal.
fn distribution(t: &SecurityTransaction) -> SecurityTransaction {
    SecurityTransaction {
        external_id: format!("{}{ID_SUFFIX}", t.external_id),
        booking_date: t.booking_date.clone(),
        isin: t.isin.clone(),
        wkn: t.wkn.clone(),
        name: t.name.clone(),
        direction: SecurityDirection::Dividend,
        currency: t.currency.clone(),
        value_cents: t.value_cents,
        booking_text: format!("{}{NET_ONLY_SUFFIX}", t.booking_text),
        ..Default::default()
    }
}

/// Brings the derived distributions of a login in line with its stored reinvestments. Running it
/// again changes nothing.
pub(in crate::connectors) fn derive(conn: &Connection, connection_id: i64) -> CoreResult<()> {
    let depots: Vec<i64> = conn
        .prepare(
            "SELECT id FROM accounts
              WHERE connection_id = ?1 AND kind = 'brokerage' AND deleted_ms IS NULL",
        )?
        .query_map(params![connection_id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for depot in depots {
        let rows = list(conn, depot)?;
        let mut derived = BTreeSet::new();
        for t in rows
            .iter()
            .filter(|t| is_reinvestment(t) && !is_stated(t, &rows))
        {
            let d = distribution(t);
            upsert(conn, depot, &d)?;
            derived.insert(d.external_id);
        }
        for old in rows
            .iter()
            .filter(|t| t.external_id.ends_with(ID_SUFFIX) && !derived.contains(&t.external_id))
        {
            withdraw(conn, depot, &old.external_id)?;
        }
    }
    Ok(())
}
