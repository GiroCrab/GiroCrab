//! Distributions a bank only reports as a credit on the settlement account: the credit stays the
//! cash booking it is, and the depot that holds the security gets one `dividend` row beside it.
//!
//! The rules are per bank and read nothing but the wording that bank is known to use
//! ([`DistributionRule`]); everything else (which depot, one row per payment, reversals) is shared.
//! A bank gets rules only with real, anonymised bookings of its own.
//!
//! [`derive`] looks at all stored bookings of a login at every fetch, not only at the fetched
//! ones, so bookings stored by an earlier version are recognised too. A payment is identified by
//! its content ([`Credit::external_id`]), never by the id of the booking: REST, FinTS, a file
//! import and another device name the same booking differently.
//!
//! When in doubt there is no row: a missing distribution is visible, a wrong one is not.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{Connection, params};

use crate::error::CoreResult;
use crate::models::{ConnectorKind, SecurityDirection, SecurityTransaction};
use crate::money::parse_cents;
use crate::security_transactions::NET_ONLY_SUFFIX;

/// `external_id` prefix of the rows this module owns. No other code writes or removes them.
const ID_PREFIX: &str = "ertrag:";

/// How one bank words its distributions.
struct DistributionRule {
    /// Text every such booking contains (`LIKE`, case-insensitive): keeps the scan cheap.
    marker: &'static str,
    /// The payment a credit's purpose describes, `None` unless every required part is there.
    parse: fn(purpose: &str) -> Option<Credit>,
}

/// What the purpose of a credit says about the payment.
#[derive(Debug, Clone, PartialEq)]
struct Credit {
    wkn: String,
    /// The bank's short name of the security.
    name: String,
    /// The day the income is for (ISO).
    date: String,
    /// Units held.
    quantity: f64,
    /// Gross amount and its currency, when stated.
    gross: Option<(i64, String)>,
    /// Withheld tax (positive) and its currency, when stated.
    tax: Option<(i64, String)>,
    /// The WKN stands apart from the name. If not, it only counts for a security that is known.
    separate_wkn: bool,
}

impl Credit {
    fn external_id(&self, net_cents: i64, currency: &str) -> String {
        format!(
            "{ID_PREFIX}{}:{}:{net_cents}:{currency}",
            self.wkn, self.date
        )
    }

    /// Gross and tax of a payment that brought `net` cents: `Some(None)` when the bank leaves
    /// one of them open, `None` when what it states contradicts the booking.
    fn breakdown(&self, net: i64, currency: &str) -> Option<Option<(i64, i64)>> {
        let own = |v: &Option<(i64, String)>| match v {
            Some((cents, c)) if c == currency => Some(*cents),
            _ => None,
        };
        match (own(&self.gross), own(&self.tax)) {
            (Some(gross), _) if gross < net => None,
            (Some(gross), Some(tax)) => (gross - tax == net).then_some(Some((gross, tax))),
            (Some(gross), None) if gross == net && self.tax.is_none() => Some(Some((gross, 0))),
            _ => Some(None),
        }
    }
}

/// comdirect, REST and FinTS alike (#1626, #3088):
/// `ERTRAEGNISGUTSCHRIFT VOM 22.05.24 DEPOTBESTAND: 100,000 <name> A0B1C2 USD 2,90`, for some
/// bookings followed by `Abr.Betrag Brutto 250,00 EUR Steuerabzug 46,16- EUR`.
const COMDIRECT: DistributionRule = DistributionRule {
    marker: "%ertraegnisgutschrift%",
    parse: parse_comdirect,
};

fn parse_comdirect(purpose: &str) -> Option<Credit> {
    // The amount per unit is a currency amount: a coupon in percent is no match.
    static CREDIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^ERTRAEGNISGUTSCHRIFT VOM (\d{2})\.(\d{2})\.(\d{2}) ?DEPOTBESTAND: ?([\d.]+(?:,\d+)?) (.+?)( ?)([A-Z0-9]{6}) ([A-Z]{3}) [\d.]+(?:,\d+)?(?: ([^%].*))?$",
        )
        .unwrap()
    });
    static GROSS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"ABR\.BETRAG BRUTTO ?([\d.]+,\d{2}) ?([A-Z]{3})\b").unwrap());
    static TAX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"STEUERABZUG ?([\d.]+,\d{2}) ?- ?([A-Z]{3})\b").unwrap());
    // `to_uppercase` would turn "ß" into two letters; the bank's keywords are ASCII anyway
    let text = purpose
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    if is_other_event(&text) {
        return None;
    }
    let c = CREDIT.captures(&text)?;
    let date = format!("20{}-{}-{}", &c[3], &c[2], &c[1]);
    crate::dates::parse_iso(&date)?;
    let quantity = c[4].replace('.', "").replace(',', ".").parse().ok()?;
    let wkn = c[7].to_string();
    if quantity <= 0.0 || !wkn.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let rest = c.get(9).map_or("", |m| m.as_str());
    let amount = |re: &Regex| {
        re.captures(rest)
            .and_then(|m| Some((parse_cents(&m[1]).ok()?, m[2].to_string())))
    };
    let (gross, tax) = (amount(&GROSS), amount(&TAX));
    // a tax the pattern does not read (a refund, another layout) must not pass as "no tax"
    if tax.is_none() && rest.contains("STEUER") {
        return None;
    }
    Some(Credit {
        wkn,
        name: c[5].trim().to_string(),
        date,
        quantity,
        gross,
        tax,
        separate_wkn: !c[6].is_empty(),
    })
}

/// Words of events that are no distribution, or the reversal of one. Without the letters before
/// "ck", so both spellings of an umlaut match ("Rückbuchung", "Rueckbuchung").
fn is_other_event(upper: &str) -> bool {
    [
        "STORNO",
        "CKBUCHUNG",
        "VORABPAUSCHALE",
        "ERSTATTUNG",
        "THESAUR",
        "TILGUNG",
        "CKZINS",
        "ZINSGUTSCHRIFT",
    ]
    .iter()
    .any(|w| upper.contains(w))
}

/// The rules of a login; `None` for every bank without examples.
fn rule_for(
    conn: &Connection,
    connection_id: i64,
    kind: ConnectorKind,
) -> CoreResult<Option<DistributionRule>> {
    Ok(match kind {
        ConnectorKind::Comdirect => Some(COMDIRECT),
        ConnectorKind::FinTsGeneric
            if super::document_matching::is_comdirect_login(conn, connection_id)? =>
        {
            Some(COMDIRECT)
        }
        _ => None,
    })
}

struct Booking {
    id: i64,
    date: String,
    value_date: String,
    cents: i64,
    currency: String,
    purpose: String,
}

/// All bookings that report one payment (the same one from two sources), and its reversal.
struct Payment {
    credit: Credit,
    /// Oldest first.
    bookings: Vec<Booking>,
    /// Booking date of the newest reversal.
    cancelled: Option<String>,
}

impl Payment {
    fn newest_until(&self, date: &str) -> Option<&str> {
        let dates = self.bookings.iter().map(|b| b.date.as_str());
        dates.filter(|d| *d <= date).max()
    }

    /// Paid and not taken back: a credit after the reversal is a new payment.
    fn stands(&self) -> bool {
        let last = self.bookings.last().map_or("", |b| b.date.as_str());
        self.cancelled.as_deref().is_none_or(|c| last > c)
    }
}

/// A stored row of this module on a live depot of the login.
struct Row {
    id: i64,
    depot: i64,
    external_id: String,
    isin: String,
    net_only: bool,
    /// Its cash booking exists and is not deleted; `None` without a link.
    booking_alive: Option<bool>,
}

/// Brings the distribution rows of a login in line with its stored bookings: adds the missing
/// ones, completes those that lack something and removes reversed ones. Running it again changes
/// nothing. Bookings are only read.
pub(super) fn derive(conn: &Connection, connection_id: i64, kind: ConnectorKind) -> CoreResult<()> {
    let Some(rule) = rule_for(conn, connection_id, kind)? else {
        return Ok(());
    };
    let payments = payments(conn, connection_id, &rule)?;
    let mut stored = stored_rows(conn, connection_id)?;
    if payments.is_empty() && stored.is_empty() {
        return Ok(());
    }
    let depots = Depots::load(conn, connection_id)?;
    for (external_id, p) in &payments {
        let rows: Vec<Row> = stored
            .extract_if(.., |r| r.external_id == *external_id)
            .collect();
        let booking = p.bookings.last().expect("a payment has a booking");
        let breakdown = p.credit.breakdown(booking.cents, &booking.currency);
        let (true, Some(breakdown)) = (p.stands(), breakdown) else {
            remove(conn, &rows)?;
            continue;
        };
        if reported_elsewhere(conn, &p.bookings)? {
            remove(conn, &rows)?;
            continue;
        }
        let isin = depots.isin_of(&p.credit.wkn);
        let found = depots.depot_of(&p.credit, &isin);
        // An assignment stays although the security was sold or moved since.
        let (keep, extra): (Vec<Row>, Vec<Row>) = if rows.len() > 1 {
            rows.into_iter().partition(|r| Some(r.depot) == found)
        } else {
            (rows, Vec::new())
        };
        remove(conn, &extra)?;
        if let Some(row) = keep.first() {
            complete(conn, row, &isin, breakdown, booking)?;
        } else if let Some(depot) = found {
            let (gross, tax) = breakdown.unwrap_or((booking.cents, 0));
            let net_only = if breakdown.is_none() {
                NET_ONLY_SUFFIX
            } else {
                ""
            };
            let t = SecurityTransaction {
                external_id: external_id.clone(),
                booking_date: booking.date.clone(),
                settlement_date: booking.value_date.clone(),
                name: depots
                    .name_of(&p.credit.wkn, &isin)
                    .unwrap_or_else(|| p.credit.name.clone()),
                isin,
                wkn: p.credit.wkn.clone(),
                direction: SecurityDirection::Dividend,
                quantity: p.credit.quantity,
                currency: booking.currency.clone(),
                value_cents: gross,
                taxes_cents: tax,
                booking_text: format!("Erträgnisgutschrift{net_only}"),
                ..Default::default()
            };
            crate::security_transactions::upsert(conn, depot, &t)?;
            conn.execute(
                "UPDATE security_transactions SET cash_transaction_id = ?3
                  WHERE account_id = ?1 AND external_id = ?2",
                params![depot, t.external_id, booking.id],
            )?;
        }
    }
    // Rows no booking stands for any more: the booking was deleted. One whose text the user
    // changed is still there and keeps its row.
    stored.retain(|r| r.booking_alive == Some(false));
    remove(conn, &stored)
}

/// The payments the login's bookings report, by [`Credit::external_id`].
fn payments(
    conn: &Connection,
    connection_id: i64,
    rule: &DistributionRule,
) -> CoreResult<BTreeMap<String, Payment>> {
    let mut q = conn.prepare(
        "SELECT t.id, t.booking_date, t.value_date, t.amount_cents, t.currency, t.purpose
           FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND a.deleted_ms IS NULL AND a.kind != 'brokerage'
            AND t.deleted_ms IS NULL AND t.external_id NOT LIKE 'pending-%'
            AND (t.purpose LIKE ?2 OR t.purpose LIKE '%storno%' OR t.purpose LIKE '%ckbuchung%')
          ORDER BY t.booking_date, t.id",
    )?;
    let bookings = q
        .query_map(params![connection_id, rule.marker], |r| {
            Ok(Booking {
                id: r.get(0)?,
                date: r.get(1)?,
                value_date: r.get(2)?,
                cents: r.get(3)?,
                currency: r.get(4)?,
                purpose: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out: BTreeMap<String, Payment> = BTreeMap::new();
    let (credits, debits): (Vec<_>, Vec<_>) = bookings.into_iter().partition(|b| b.cents > 0);
    for b in credits {
        let Some(credit) = (rule.parse)(&b.purpose) else {
            continue;
        };
        let p = out
            .entry(credit.external_id(b.cents, &b.currency))
            .or_insert_with(|| Payment {
                credit: credit.clone(),
                bookings: Vec::new(),
                cancelled: None,
            });
        // the same payment from two sources: the text that says more counts
        if p.credit.gross.is_none() && credit.gross.is_some() {
            p.credit = credit;
        }
        p.bookings.push(b);
    }
    // A debit of the same amount that names the security takes the payment back. This side is
    // read leniently, since a reversal taken for one too many only leaves a payment out.
    for d in debits {
        let text = d.purpose.to_ascii_uppercase();
        if text.contains("VORABPAUSCHALE") {
            continue;
        }
        let words: BTreeSet<&str> = text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let target = out
            .values_mut()
            .filter(|p| {
                let b = &p.bookings[0];
                b.cents == -d.cents
                    && b.currency == d.currency
                    && words.iter().any(|w| w.contains(p.credit.wkn.as_str()))
            })
            .filter_map(|p| Some((p.newest_until(&d.date)?.to_string(), p)))
            .max_by_key(|(date, p)| (names_day(&text, &p.credit.date), date.clone()));
        if let Some((_, p)) = target {
            p.cancelled = Some(d.date);
        }
    }
    Ok(out)
}

/// Whether a text names the day `iso` the way the bank writes it (`22.05.24`).
fn names_day(text: &str, iso: &str) -> bool {
    text.contains(&format!("{}.{}.{}", &iso[8..], &iso[5..7], &iso[2..4]))
}

fn stored_rows(conn: &Connection, connection_id: i64) -> CoreResult<Vec<Row>> {
    let mut q = conn.prepare(
        "SELECT s.id, s.account_id, s.external_id, s.isin, s.booking_text, t.id IS NOT NULL,
                t.deleted_ms IS NULL
           FROM security_transactions s
           JOIN accounts a ON a.id = s.account_id AND a.deleted_ms IS NULL
           LEFT JOIN transactions t ON t.id = s.cash_transaction_id
          WHERE a.connection_id = ?1 AND s.deleted_ms IS NULL AND s.external_id LIKE ?2",
    )?;
    let rows = q.query_map(params![connection_id, format!("{ID_PREFIX}%")], |r| {
        Ok(Row {
            id: r.get(0)?,
            depot: r.get(1)?,
            external_id: r.get(2)?,
            isin: r.get(3)?,
            net_only: r.get::<_, String>(4)?.ends_with(NET_ONLY_SUFFIX),
            booking_alive: r.get::<_, bool>(5)?.then_some(r.get::<_, bool>(6)?),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Another source already wrote the distribution of one of these bookings.
fn reported_elsewhere(conn: &Connection, bookings: &[Booking]) -> CoreResult<bool> {
    let mut q = conn.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM security_transactions
                        WHERE cash_transaction_id = ?1 AND direction = 'dividend'
                          AND deleted_ms IS NULL AND external_id NOT LIKE ?2)",
    )?;
    for b in bookings {
        if q.query_row(params![b.id, format!("{ID_PREFIX}%")], |r| r.get(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Fills what a stored row lacks; what it has stays, so two devices agree on it.
fn complete(
    conn: &Connection,
    row: &Row,
    isin: &str,
    breakdown: Option<(i64, i64)>,
    booking: &Booking,
) -> CoreResult<()> {
    let now = crate::dates::now_ms();
    if row.isin.is_empty() && !isin.is_empty() {
        conn.execute(
            "UPDATE security_transactions SET isin = ?2, changed_ms = ?3 WHERE id = ?1",
            params![row.id, isin, now],
        )?;
    }
    if let (true, Some((gross, tax))) = (row.net_only, breakdown) {
        conn.execute(
            "UPDATE security_transactions
                SET value_cents = ?2, taxes_cents = ?3, booking_text = ?4, changed_ms = ?5
              WHERE id = ?1",
            params![row.id, gross, tax, "Erträgnisgutschrift", now],
        )?;
    }
    // a link is local to the vault: no edit, no new stamp
    if row.booking_alive != Some(true) {
        conn.execute(
            "UPDATE security_transactions SET cash_transaction_id = ?2 WHERE id = ?1",
            params![row.id, booking.id],
        )?;
    }
    Ok(())
}

/// Soft delete, so the removal reaches the other devices.
fn remove(conn: &Connection, rows: &[Row]) -> CoreResult<()> {
    for r in rows {
        conn.execute(
            "UPDATE security_transactions SET deleted_ms = ?2, changed_ms = ?2 WHERE id = ?1",
            params![r.id, crate::dates::now_ms()],
        )?;
    }
    Ok(())
}

/// A security as a depot, one of its trades or a trade's cash booking names it.
struct Known {
    /// `None`: known to the login, but not from a depot.
    depot: Option<i64>,
    isin: String,
    wkn: String,
    name: String,
}

/// The depots of a login and the securities known there.
struct Depots {
    /// Id and whether it is archived.
    all: Vec<(i64, bool)>,
    /// The login has a depot that is not in the vault: no assignment is certain.
    hidden: bool,
    known: Vec<Known>,
}

impl Depots {
    fn load(conn: &Connection, connection_id: i64) -> CoreResult<Self> {
        let all = conn
            .prepare(
                "SELECT id, archived_unix IS NOT NULL FROM accounts
                  WHERE connection_id = ?1 AND kind = 'brokerage' AND deleted_ms IS NULL",
            )?
            .query_map([connection_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut known = conn
            .prepare(
                "SELECT h.account_id, h.isin, h.wkn, h.name
                   FROM holdings h JOIN accounts a ON a.id = h.account_id
                  WHERE a.connection_id = ?1 AND a.deleted_ms IS NULL
                 UNION
                 SELECT s.account_id, s.isin, s.wkn, s.name
                   FROM security_transactions s JOIN accounts a ON a.id = s.account_id
                  WHERE a.connection_id = ?1 AND a.deleted_ms IS NULL AND s.deleted_ms IS NULL
                    AND s.external_id NOT LIKE ?2",
            )?
            .query_map(params![connection_id, format!("{ID_PREFIX}%")], |r| {
                Ok(Known {
                    depot: Some(r.get(0)?),
                    isin: r.get(1)?,
                    wkn: r.get(2)?,
                    name: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        known.extend(traded(conn, connection_id)?);
        Ok(Self {
            all,
            hidden: super::account_selection::hides_depot(conn, connection_id)?,
            known,
        })
    }

    /// The ISIN of a WKN, empty when unknown or not the same everywhere.
    fn isin_of(&self, wkn: &str) -> String {
        let isins: BTreeSet<&str> = self
            .known
            .iter()
            .filter(|k| !k.isin.is_empty() && (k.wkn == wkn || german_isin(&k.isin, wkn)))
            .map(|k| k.isin.as_str())
            .collect();
        match isins.len() {
            1 => isins.into_iter().next().unwrap_or_default().to_string(),
            _ => String::new(),
        }
    }

    fn holds(k: &Known, wkn: &str, isin: &str) -> bool {
        k.wkn == wkn || (!isin.is_empty() && k.isin == isin)
    }

    fn name_of(&self, wkn: &str, isin: &str) -> Option<String> {
        self.known
            .iter()
            .find(|k| k.depot.is_some() && !k.name.is_empty() && Self::holds(k, wkn, isin))
            .map(|k| k.name.clone())
    }

    /// The one depot the payment belongs to: the only one that has or had the security, or the
    /// only depot of the login when the security is not known (sold before the first fetch).
    fn depot_of(&self, credit: &Credit, isin: &str) -> Option<i64> {
        if self.hidden {
            return None;
        }
        let holding: BTreeSet<i64> = self
            .known
            .iter()
            .filter(|k| Self::holds(k, &credit.wkn, isin))
            .filter_map(|k| k.depot)
            .collect();
        let depot = match (holding.len(), self.all.as_slice()) {
            (1, _) => holding.into_iter().next(),
            (0, [(only, _)]) if credit.separate_wkn => Some(*only),
            _ => None,
        }?;
        // an archived account takes no new data
        self.all.contains(&(depot, false)).then_some(depot)
    }
}

/// A German ISIN carries the WKN: `DE000` + WKN + check digit.
fn german_isin(isin: &str, wkn: &str) -> bool {
    isin.len() == 12
        && isin
            .strip_prefix("DE000")
            .is_some_and(|r| r.starts_with(wkn))
}

/// WKN and ISIN of the login's trades, from their cash bookings (`WPKNR: A0B1C2 ISIN: …`, #3089).
fn traded(conn: &Connection, connection_id: i64) -> CoreResult<Vec<Known>> {
    static PAIR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)WPKNR: *([A-Z0-9]{6}) +ISIN: *([A-Z]{2}[A-Z0-9]{9}[0-9])\b").unwrap()
    });
    let mut q = conn.prepare(
        "SELECT DISTINCT t.purpose FROM transactions t JOIN accounts a ON a.id = t.account_id
          WHERE a.connection_id = ?1 AND a.deleted_ms IS NULL AND t.deleted_ms IS NULL
            AND t.purpose LIKE '%wpknr:%isin:%'",
    )?;
    let mut out = Vec::new();
    for purpose in q.query_map([connection_id], |r| r.get::<_, String>(0))? {
        if let Some(c) = PAIR.captures(&purpose?) {
            out.push(Known {
                depot: None,
                isin: c[2].to_ascii_uppercase(),
                wkn: c[1].to_ascii_uppercase(),
                name: String::new(),
            });
        }
    }
    Ok(out)
}
