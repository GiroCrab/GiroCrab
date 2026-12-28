//! Depot activity of a quirion portfolio, read from the bookings of its cash account.
//!
//! The portal lists positions and cash bookings but no trades. Every trade, distribution, tax and
//! fee is a booking of the portfolio's own cash account though, so the depot is always certain:
//! `liquid:<partner>:<portfolio>` belongs to `depot:<partner>:<portfolio>`.
//!
//! The wording (names always end in "o.N"):
//! - `1,5 <name>`: a trade, a debit buys and a credit sells
//! - `Bardividende <name>`: a distribution, only what was paid out
//! - `Steuerereignisse <name>`: tax on a security (Vorabpauschale)
//! - `Storno <one of these>`: takes the earlier booking back
//! - `Vermögensverwaltungshonorar …`: the fee
//!
//! No booking names an ISIN. [`isins`] finds it through the name, else through the units: what was
//! bought and sold under a name adds up to the position. A name that fits no position, or whose
//! units speak for another one than its words, stays without an ISIN.
//!
//! [`derive`] reads all stored bookings each time, so it also covers those an earlier version stored.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{Connection, params};

use crate::error::CoreResult;
use crate::models::{SecurityDirection as D, SecurityTransaction};
use crate::security_transactions::{NET_ONLY_SUFFIX, upsert, withdraw};

/// `external_id` prefix of the rows this module owns. The bank's name of the security ends the id.
const ID_PREFIX: &str = "umsatz:";
/// The portal rounds each trade to four decimals, so a sum may be off by a few of the last one.
const UNITS_TOLERANCE: f64 = 0.001;

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    direction: D,
    /// The security as the bank writes it, empty for a line of the whole portfolio.
    name: String,
    quantity: f64,
}

struct Booking {
    id: i64,
    date: String,
    value_date: String,
    cents: i64,
    currency: String,
    entry: Entry,
    storno: bool,
}

/// What a booking says, and whether it takes that back. `None`: no depot activity.
fn parse(purpose: &str, party: &str, kind: &str, cents: i64) -> Option<(Entry, bool)> {
    static TRADE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d[\d.]*(?:,\d+)?) ?(\D.*)$").unwrap());
    static SECURITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)o\. ?N\.?$|\boN$").unwrap());
    let text = purpose.split_whitespace().collect::<Vec<_>>().join(" ");
    let (text, storno) = match text.strip_prefix("Storno ") {
        Some(rest) => (rest, true),
        None => (text.as_str(), false),
    };
    // the sign of the booking that is taken back
    let cents = if storno { -cents } else { cents };
    let tax = if cents < 0 { D::Tax } else { D::TaxRefund };
    let of = |direction, name: &str, quantity| {
        SECURITY.is_match(name).then(|| Entry {
            direction,
            name: name.to_string(),
            quantity,
        })
    };
    let entry = if cents == 0 {
        None
    } else if let Some(name) = text.strip_prefix("Bardividende ") {
        (cents > 0).then(|| of(D::Dividend, name, 0.0)).flatten()
    } else if let Some(name) = text.strip_prefix("Steuerereignisse ") {
        of(tax, name, 0.0)
    } else if text.starts_with("Vermögensverwaltungshonorar") {
        (cents < 0).then(|| Entry {
            direction: D::Fee,
            name: String::new(),
            quantity: 0.0,
        })
    } else if text.is_empty() && [party, kind].contains(&"Taxation correction") {
        Some(Entry {
            direction: tax,
            name: String::new(),
            quantity: 0.0,
        })
    } else {
        TRADE.captures(text).and_then(|c| {
            let quantity: f64 = c[1].replace('.', "").replace(',', ".").parse().ok()?;
            let direction = if cents < 0 { D::Buy } else { D::Sell };
            (quantity > 0.0)
                .then(|| of(direction, &c[2], quantity))
                .flatten()
        })
    };
    Some((entry?, storno))
}

/// Brings the activity of every portfolio of a login in line with its stored bookings. Running it
/// again changes nothing. Bookings are only read.
pub(in crate::connectors) fn derive(conn: &Connection, connection_id: i64) -> CoreResult<()> {
    let pairs: Vec<(i64, i64)> = conn
        .prepare(
            "SELECT c.id, d.id FROM accounts c JOIN accounts d
                 ON d.connection_id = c.connection_id
                AND d.external_ref = 'depot:' || substr(c.external_ref, 8)
              WHERE c.connection_id = ?1 AND c.external_ref LIKE 'liquid:%'
                AND c.deleted_ms IS NULL AND d.deleted_ms IS NULL AND d.archived_unix IS NULL",
        )?
        .query_map([connection_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (cash, depot) in pairs {
        derive_portfolio(conn, cash, depot)?;
    }
    Ok(())
}

fn derive_portfolio(conn: &Connection, cash: i64, depot: i64) -> CoreResult<()> {
    let bookings = bookings(conn, cash)?;
    let stored = stored_rows(conn, depot)?;
    let rows: HashMap<&str, &Row> = stored.iter().map(|r| (r.external_id.as_str(), r)).collect();
    let holdings: Vec<Position> = conn
        .prepare("SELECT isin, name, quantity FROM holdings WHERE account_id = ?1 AND isin != ''")?
        .query_map([depot], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let before: HashMap<&str, &str> = stored
        .iter()
        .filter(|r| !r.isin.is_empty())
        .filter_map(|r| Some((r.bank_name()?, r.isin.as_str())))
        .collect();
    let cancelled = cancelled(&bookings);
    let units = units(&bookings, &cancelled);
    let mut known = isins(&units, &holdings, &before);
    // a fund that was never traded in the stored bookings has only its words
    let untraded: BTreeSet<&str> = bookings
        .iter()
        .map(|b| b.entry.name.as_str())
        .filter(|n| !n.is_empty() && !units.contains_key(n))
        .collect();
    let untraded: Vec<&str> = untraded.into_iter().collect();
    let every: Vec<&Position> = holdings.iter().collect();
    for (n, h) in unique(&untraded, &every, |n, h| words(n) == words(&h.1)) {
        known.entry(n.to_string()).or_insert_with(|| h.0.clone());
    }

    // the name of the position; of a sold one the name its rows already have
    let mut names: HashMap<&str, &str> = HashMap::new();
    for r in stored.iter().filter(|r| !r.isin.is_empty()) {
        names.entry(&r.isin).or_insert(&r.name);
    }
    names.extend(holdings.iter().map(|h| (h.0.as_str(), h.1.as_str())));

    let mut written: HashSet<String> = HashSet::new();
    let mut counted: HashSet<i64> = HashSet::new();
    let linked: HashSet<i64> = stored.iter().filter_map(|r| r.booking).collect();
    let mut count: HashMap<String, u32> = HashMap::new();
    for (i, b) in bookings.iter().enumerate() {
        if b.storno {
            continue;
        }
        let e = &b.entry;
        // the same line twice on one day is two bookings
        let line = format!(
            "{}:{}:{}:{}",
            b.date,
            e.direction.as_str(),
            e.quantity,
            b.cents
        );
        let n = count.entry(format!("{line}:{}", e.name)).or_default();
        *n += 1;
        let external_id = format!("{ID_PREFIX}{line}:{n}:{}", e.name);
        let row = rows.get(external_id.as_str());
        if cancelled.contains(&i) {
            if row.is_some() {
                withdraw(conn, depot, &external_id)?;
            }
            continue;
        }
        // the user changed the text of a booking that already has its row:
        // keep that row, no replacement is written
        if row.is_none() && linked.contains(&b.id) {
            continue;
        }
        let isin = known.get(&e.name).cloned().unwrap_or_default();
        let name = names
            .get(isin.as_str())
            .map(|n| n.to_string())
            .unwrap_or_else(|| match e.direction {
                D::Fee => "Vermögensverwaltungshonorar".into(),
                D::Tax | D::TaxRefund if e.name.is_empty() => "Steuerkorrektur".into(),
                _ => e.name.clone(),
            });
        let value = b.cents.abs();
        upsert(
            conn,
            depot,
            &SecurityTransaction {
                external_id: external_id.clone(),
                booking_date: b.date.clone(),
                settlement_date: b.value_date.clone(),
                isin,
                name,
                direction: e.direction,
                quantity: e.quantity,
                price_cents: if e.quantity > 0.0 {
                    (value as f64 / e.quantity).round() as i64
                } else {
                    0
                },
                currency: b.currency.clone(),
                value_cents: value,
                booking_text: match e.direction {
                    D::Buy => "Kauf".into(),
                    D::Sell => "Verkauf".into(),
                    D::Dividend => format!("Bardividende{NET_ONLY_SUFFIX}"),
                    D::Fee => "Honorar".into(),
                    _ => "Steuer".into(),
                },
                ..Default::default()
            },
        )?;
        // a link is local to the vault: no edit, no new stamp
        if row.is_none_or(|r| r.booking != Some(b.id)) {
            conn.execute(
                "UPDATE security_transactions SET cash_transaction_id = ?3
                  WHERE account_id = ?1 AND external_id = ?2",
                params![depot, external_id, b.id],
            )?;
        }
        written.insert(external_id);
        counted.insert(b.id);
    }
    // the booking of a row was deleted, now counted under another row of its day,
    // or is no longer depot activity (a rule now rejects a purpose the old version
    // derived a row from); a manual text edit stays even if the new text fails
    // parsing, since the user cannot recover the activity from the bank
    let activity_ids: HashSet<i64> = bookings.iter().map(|b| b.id).collect();
    let gone = |r: &&Row| {
        !written.contains(&r.external_id)
            && (r.booking_deleted
                || r.booking.is_some_and(|b| {
                    counted.contains(&b) || (r.booking_text_ms == 0 && !activity_ids.contains(&b))
                }))
    };
    for r in stored.iter().filter(gone) {
        withdraw(conn, depot, &r.external_id)?;
    }
    Ok(())
}

/// The cash account's bookings that are depot activity, oldest first.
fn bookings(conn: &Connection, cash: i64) -> CoreResult<Vec<Booking>> {
    let mut q = conn.prepare(
        "SELECT id, booking_date, value_date, amount_cents, currency, purpose, counterparty,
                booking_text
           FROM transactions
          WHERE account_id = ?1 AND deleted_ms IS NULL AND external_id NOT LIKE 'pending-%'
          ORDER BY booking_date, id",
    )?;
    let mut rows = q.query([cash])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let cents = r.get(3)?;
        let (purpose, party, kind): (String, String, String) = (r.get(5)?, r.get(6)?, r.get(7)?);
        let Some((entry, storno)) = parse(&purpose, party.trim(), kind.trim(), cents) else {
            continue;
        };
        out.push(Booking {
            id: r.get(0)?,
            date: r.get(1)?,
            value_date: r.get(2)?,
            cents,
            currency: r.get(4)?,
            entry,
            storno,
        });
    }
    Ok(out)
}

/// The bookings a reversal takes back: per reversal the newest one before it with the same
/// content, else one of the same day (that is usually the corrected booking).
fn cancelled(bookings: &[Booking]) -> HashSet<usize> {
    let mut out = HashSet::new();
    for s in bookings.iter().filter(|b| b.storno) {
        let original = bookings
            .iter()
            .enumerate()
            .filter(|(i, b)| {
                !b.storno
                    && !out.contains(i)
                    && b.date <= s.date
                    && b.cents == -s.cents
                    && b.currency == s.currency
                    && b.entry == s.entry
            })
            .max_by_key(|(i, b)| (b.date < s.date, &b.date, *i));
        out.extend(original.map(|(i, _)| i));
    }
    out
}

/// What was bought minus sold under each name. A reversal counts through the booking it takes
/// back; one whose booking is not stored says nothing about the units.
fn units<'a>(bookings: &'a [Booking], cancelled: &HashSet<usize>) -> BTreeMap<&'a str, f64> {
    let mut units: BTreeMap<&str, f64> = BTreeMap::new();
    for (i, b) in bookings.iter().enumerate() {
        let q = match b.entry.direction {
            D::Buy => b.entry.quantity,
            D::Sell => -b.entry.quantity,
            _ => continue,
        };
        let sum = units.entry(&b.entry.name).or_default();
        if !b.storno && !cancelled.contains(&i) {
            *sum += q;
        }
    }
    units
}

/// ISIN, name and units of a position.
type Position = (String, String, f64);

/// The ISIN of every name that has one, in the order of certainty:
/// 1. a position consists of the same words, and the units do not speak for another one
/// 2. the units add up to a position no name speaks for
/// 3. the units of two names do (a fund merged into another one goes on under a new name)
///
/// Every match must be the only one on both sides. `before` is what an earlier run found: it
/// stays when nothing is found now (the position was sold), unless the position turned out to be
/// another fund's.
fn isins(
    units: &BTreeMap<&str, f64>,
    holdings: &[Position],
    before: &HashMap<&str, &str>,
) -> HashMap<String, String> {
    let fits =
        |sum: f64, h: &Position| h.2 > UNITS_TOLERANCE && (sum - h.2).abs() < UNITS_TOLERANCE;
    let all: Vec<&str> = units.keys().copied().collect();
    let every: Vec<&Position> = holdings.iter().collect();
    let by_name = unique(&all, &every, |n, h| words(n) == words(&h.1));
    let by_units = unique(&all, &every, |n, h| fits(units[n], h));
    let agrees = |n: &str, h: &Position| by_units.get(n).is_none_or(|u| u.0 == h.0);
    let mut found: HashMap<&str, &Position> = by_name
        .iter()
        .filter(|(n, h)| agrees(n, h))
        .map(|(n, h)| (*n, *h))
        .collect();

    let named: HashSet<&str> = by_name.values().map(|h| h.0.as_str()).collect();
    let open: Vec<&str> = all
        .iter()
        .copied()
        .filter(|n| !by_name.contains_key(n))
        .collect();
    let rest: Vec<&Position> = holdings
        .iter()
        .filter(|h| !named.contains(h.0.as_str()))
        .collect();
    found.extend(unique(&open, &rest, |n, h| fits(units[n], h)));

    // only one that sold more than it bought lacks the units the other name brought in
    let lacks = |n: &str| units[n] < -UNITS_TOLERANCE;
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for (i, a) in all.iter().enumerate() {
        let others = all[i + 1..].iter().filter(|b| lacks(a) != lacks(b));
        pairs.extend(others.map(|b| (*a, *b)));
    }
    let hits: Vec<((&str, &str), &Position)> = pairs
        .into_iter()
        .flat_map(|p| holdings.iter().map(move |h| (p, h)))
        .filter(|((a, b), h)| {
            let free = |n: &str| match (found.get(n), by_name.get(n)) {
                (Some(f), _) => f.0 == h.0,
                (None, name) => name.is_none(),
            };
            let others = found.iter().any(|(n, f)| f.0 == h.0 && n != a && n != b);
            fits(units[a] + units[b], h) && free(a) && free(b) && !others
        })
        .collect();
    for ((a, b), h) in &hits {
        let shares = |p: &(&str, &str)| [p.0, p.1].iter().any(|n| n == a || n == b);
        if hits.iter().filter(|(p, o)| o.0 == h.0 || shares(p)).count() == 1 {
            for n in [*a, *b] {
                // a fund that had an ISIN of its own before the merger keeps it
                if before.get(n).is_none_or(|own| *own == h.0) {
                    found.insert(n, h);
                }
            }
        }
    }

    let mut out: HashMap<String, String> = found
        .iter()
        .map(|(n, h)| (n.to_string(), h.0.clone()))
        .collect();
    for (n, isin) in before {
        // its words and its units speak for different positions
        let doubtful = by_name.contains_key(n) && !found.contains_key(n);
        let of_another = found.iter().any(|(m, h)| {
            let both = units.get(n).copied().unwrap_or_default() + units[m];
            h.0 == *isin && m != n && before.get(m) != Some(isin) && !fits(both, h)
        });
        if !doubtful && !of_another {
            out.entry(n.to_string()).or_insert_with(|| isin.to_string());
        }
    }
    out
}

/// The pairs of a name and a position that fit each other and nothing else.
fn unique<'a>(
    names: &[&'a str],
    holdings: &[&'a Position],
    fits: impl Fn(&str, &Position) -> bool,
) -> HashMap<&'a str, &'a Position> {
    let hits: Vec<(&str, &Position)> = names
        .iter()
        .flat_map(|n| holdings.iter().map(move |h| (*n, *h)))
        .filter(|(n, h)| fits(n, h))
        .collect();
    let only = |hit: &&(&str, &Position)| {
        let rivals = hits.iter().filter(|o| o.0 == hit.0 || o.1.0 == hit.1.0);
        rivals.count() == 1
    };
    hits.iter().filter(only).copied().collect()
}

/// The words that tell a fund from another one, without its legal form and share class.
fn words(name: &str) -> BTreeSet<String> {
    const FORM: &[&str] = &[
        "ie",
        "ucits",
        "uci",
        "u",
        "etf",
        "registered",
        "reg",
        "shares",
        "shs",
        "usd",
        "eur",
        "acc",
        "dis",
        "dist",
        "1c",
        "1d",
        "o",
        "n",
        "on",
    ];
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !FORM.contains(w))
        .map(|w| if w == "xtr" { "x" } else { w }.to_string())
        .collect()
}

struct Row {
    external_id: String,
    isin: String,
    name: String,
    booking: Option<i64>,
    booking_deleted: bool,
    booking_text_ms: i64,
}

impl Row {
    /// `umsatz:<date>:<direction>:<units>:<cents>:<n>:<name>`
    fn bank_name(&self) -> Option<&str> {
        self.external_id.splitn(7, ':').nth(6)
    }
}

fn stored_rows(conn: &Connection, depot: i64) -> CoreResult<Vec<Row>> {
    let mut q = conn.prepare(
        "SELECT s.external_id, s.isin, s.name, t.id, IFNULL(t.deleted_ms IS NOT NULL, 0),
                COALESCE(t.text_ms, 0)
           FROM security_transactions s LEFT JOIN transactions t ON t.id = s.cash_transaction_id
          WHERE s.account_id = ?1 AND s.deleted_ms IS NULL AND s.external_id LIKE ?2",
    )?;
    let rows = q.query_map(params![depot, format!("{ID_PREFIX}%")], |r| {
        let booking: Option<i64> = r.get(3)?;
        Ok(Row {
            external_id: r.get(0)?,
            isin: r.get(1)?,
            name: r.get(2)?,
            booking,
            booking_deleted: booking.is_some() && r.get(4)?,
            booking_text_ms: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests;
