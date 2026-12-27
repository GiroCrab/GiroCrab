//! Distributions of the demo depots, over the whole time a security is held: the distributing ETF
//! each quarter, the German shares once a year, the US shares each quarter in US dollars. The
//! quantity is what the depot held on the day (from its buys and sales), the amounts per share are
//! fixed demo values. Accumulating ETFs, the bond, the gold ETC and crypto pay nothing.

use jiff::civil::Date;
use rusqlite::Connection;

use super::depots::{self, Trade};
use crate::error::CoreResult;
use crate::models::{SecurityDirection, SecurityTransaction};

/// German withholding on shares (25 % plus solidarity surcharge), in basis points.
const SHARE_TAX_BP: i64 = 2_638;
/// The same on an equity fund after its 30 % partial exemption.
const FUND_TAX_BP: i64 = 1_846;

struct Payer {
    isin: &'static str,
    tax_bp: i64,
    currency: &'static str,
    /// (month, day) of each payment in a year.
    days: &'static [(i8, i8)],
    /// Cents per share by year (from 2022 on) and payment within the year; a year after the last
    /// one pays what the last one did.
    per_share: &'static [&'static [i64]],
}

const FIRST_YEAR: i16 = 2022;
/// The fund's payments up to this year are known only net, as from a bank whose credit names no
/// gross amount and no tax.
const NET_ONLY_UNTIL: i16 = 2023;
const US_DAYS: &[(i8, i8)] = &[(2, 15), (5, 16), (8, 14), (11, 13)];

const PAYERS: &[Payer] = &[
    Payer {
        isin: "IE00B3RBWM25",
        tax_bp: FUND_TAX_BP,
        currency: "EUR",
        days: &[(3, 27), (6, 26), (9, 25), (12, 23)],
        per_share: &[
            &[34, 56, 38, 40],
            &[36, 60, 40, 42],
            &[38, 64, 43, 45],
            &[40, 68, 45, 48],
            &[42, 70, 47, 49],
        ],
    },
    Payer {
        isin: "DE0007236101",
        tax_bp: SHARE_TAX_BP,
        currency: "EUR",
        days: &[(2, 14)],
        per_share: &[&[400], &[425], &[470], &[520], &[535]],
    },
    Payer {
        isin: "DE0007164600",
        tax_bp: SHARE_TAX_BP,
        currency: "EUR",
        days: &[(5, 16)],
        per_share: &[&[195], &[205], &[220], &[235], &[250]],
    },
    Payer {
        isin: "DE0008404005",
        tax_bp: SHARE_TAX_BP,
        currency: "EUR",
        days: &[(5, 9)],
        per_share: &[&[1_080], &[1_140], &[1_380], &[1_540], &[1_710]],
    },
    Payer {
        isin: "US5949181045",
        tax_bp: SHARE_TAX_BP,
        currency: "USD",
        days: &[(3, 13), (6, 12), (9, 11), (12, 11)],
        per_share: &[
            &[62, 62, 62, 68],
            &[68, 68, 68, 75],
            &[75, 75, 75, 83],
            &[83, 83, 83, 91],
            &[91, 91, 91, 91],
        ],
    },
    Payer {
        isin: "US0378331005",
        tax_bp: SHARE_TAX_BP,
        currency: "USD",
        days: US_DAYS,
        per_share: &[
            &[22, 23, 23, 23],
            &[23, 24, 24, 24],
            &[24, 25, 25, 25],
            &[25, 26, 26, 26],
            &[26, 27, 27, 27],
        ],
    },
];

/// Writes every payment up to `today` of a security the depot held on the day.
pub(super) fn seed(
    conn: &Connection,
    acc_ids: &std::collections::HashMap<&'static str, i64>,
    today: Date,
    trades: &[Trade],
) -> CoreResult<()> {
    let held = depots::held(trades);
    for payer in PAYERS {
        let Some(pos) = depots::POSITIONS.iter().position(|p| p.isin == payer.isin) else {
            continue;
        };
        let security = &depots::POSITIONS[pos];
        for year in FIRST_YEAR..=today.year() {
            let age = usize::try_from(year - FIRST_YEAR).unwrap_or(0);
            let rates = payer.per_share[age.min(payer.per_share.len() - 1)];
            for (i, &(month, day)) in payer.days.iter().enumerate() {
                let Ok(mut date) = Date::new(year, month, day) else {
                    continue;
                };
                // paid on a trading day: a payment is booked and valued on one
                while !depots::is_trading_day(date) {
                    date += crate::dates::days(1);
                }
                let ago = crate::dates::days_between(date, today);
                let shares = usize::try_from(ago)
                    .ok()
                    .and_then(|ago| held[pos].get(ago))
                    .copied()
                    .unwrap_or(0.0);
                if shares < 1e-6 {
                    continue;
                }
                let quantity = (shares * 10_000.0).round() / 10_000.0;
                let per_share = rates[i.min(rates.len() - 1)];
                let gross = (quantity * per_share as f64).round() as i64;
                let tax = (gross * payer.tax_bp + 5_000) / 10_000;
                let fund = payer.tax_bp == FUND_TAX_BP;
                let net_only = fund && year <= NET_ONLY_UNTIL;
                crate::security_transactions::upsert(
                    conn,
                    acc_ids[security.account],
                    &SecurityTransaction {
                        external_id: format!("demo-div-{}-{}", payer.isin, crate::dates::iso(date)),
                        booking_date: crate::dates::iso(date),
                        isin: security.isin.into(),
                        wkn: security.wkn.into(),
                        name: security.name.into(),
                        direction: SecurityDirection::Dividend,
                        quantity,
                        price_cents: if net_only { 0 } else { per_share },
                        currency: payer.currency.into(),
                        value_cents: if net_only { gross - tax } else { gross },
                        taxes_cents: if net_only { 0 } else { tax },
                        fx_rate: (payer.currency == "USD").then_some(1.08),
                        booking_text: match (fund, net_only) {
                            (true, true) => {
                                format!(
                                    "Ausschüttung{}",
                                    crate::security_transactions::NET_ONLY_SUFFIX
                                )
                            }
                            (true, false) => "Ausschüttung".into(),
                            _ => "Dividende".into(),
                        },
                        ..Default::default()
                    },
                )?;
            }
        }
    }
    Ok(())
}
