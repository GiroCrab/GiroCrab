//! Tag totals (#228, part 3): bookings and sums per tag under the booking
//! list's filter, and a tag's bookings per account. The filter's entries and
//! shares come from SQL (the parts SQL can't apply, scope, merchant and "Ohne
//! Kategorie", from the cached booking classes, like `count_transactions`); the
//! tags from one pass over their links. A split booking's parts carry their own
//! tags (#2773).

use std::collections::{BTreeMap, HashMap};

use rusqlite::params_from_iter;

use crate::error::CoreError;
use crate::models::{BookingFilter, CurrencyAmount};
use crate::vault::Vault;
use crate::vault::bookings::{KeptEntry, NetCurrencies, SumsScope, sum_account_count, totals_set};

/// Bookings and their sum for one tag (or for the untagged bookings).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TagTotal {
    /// `None` = bookings without any tag.
    pub tag_id: Option<i64>,
    pub booking_count: u32,
    /// Net sum (negative = outflow); of a split booking only the parts that
    /// carry the tag (#2773), with a category filter only those of that category,
    /// like the list's sums.
    pub sum_cents: i64,
    /// The same as `BookingPage::net_cents`: only bookings in the account's currency if exactly one
    /// is chosen, else in EUR. `sum_cents` also takes other currencies booked on that one account.
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub net_cents: i64,
    /// What `net_cents` leaves out, per currency (#569), sorted by it; none that adds up to zero.
    #[uniffi(default)]
    #[cfg_attr(feature = "serde", serde(default))]
    pub net_other_currencies: Vec<CurrencyAmount>,
    /// Separate net sums excluded from sum_cents, ordered by currency.
    #[cfg_attr(feature = "serde", serde(default))]
    pub other_currencies: Vec<CurrencyAmount>,
}

/// A tag's live bookings on one account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TagAccountCount {
    pub account_id: i64,
    pub booking_count: u32,
    /// A loan whose view also shows these bookings of other accounts (rates
    /// linked to it, #36); they are counted at their own account already.
    pub linked: bool,
}

const FROM_SQL: &str = "FROM transactions t JOIN accounts a ON a.id = t.account_id \
     LEFT JOIN categories cat ON cat.id = t.category_id AND cat.deleted_ms IS NULL";

#[uniffi::export]
impl Vault {
    /// Per tag: the bookings `filter` keeps and their net sum, with the
    /// filter's own tag choice (`tag_ids`, `untagged_only`) left out, so every
    /// tag shows what ticking it would add up to. One row with `tag_id = None`
    /// counts the untagged bookings (a split booking: its parts without a tag).
    /// A booking with several tags counts for each of them, once even when
    /// several parts carry the tag; tags without matching bookings have no row. Rows are
    /// ordered by tag id, the untagged row last.
    pub fn tag_totals(&self, filter: BookingFilter) -> Result<Vec<TagTotal>, CoreError> {
        self.tag_totals_of(filter, Vec::new())
    }

    /// `tag_totals` among the bookings of tag `tag_id`, for a list that shows only these: every
    /// other tag counts what carries both.
    pub fn tag_totals_within(
        &self,
        filter: BookingFilter,
        tag_id: i64,
    ) -> Result<Vec<TagTotal>, CoreError> {
        self.tag_totals_of(filter, vec![tag_id])
    }

    /// The live bookings of tag `tag_id` per account, most bookings first; these
    /// counts add up to the tag's `booking_count`. Then, marked `linked`, every
    /// loan whose view also shows tagged bookings of other accounts (its rates
    /// from the Girokonto): the same bookings once more, as the loan's booking
    /// list with this tag shows them.
    pub fn tag_account_counts(&self, tag_id: i64) -> Result<Vec<TagAccountCount>, CoreError> {
        let db = self.db()?;
        let mut stmt = db.prepare(
            "SELECT t.account_id, COUNT(DISTINCT t.id) FROM transaction_tags x \
             JOIN transactions t ON t.id = x.transaction_id \
             WHERE x.tag_id = ?1 AND t.deleted_ms IS NULL \
             GROUP BY t.account_id ORDER BY COUNT(DISTINCT t.id) DESC, t.account_id",
        )?;
        let rows = stmt.query_map([tag_id], |r| {
            Ok(TagAccountCount {
                account_id: r.get(0)?,
                booking_count: r.get::<_, i64>(1)? as u32,
                linked: false,
            })
        })?;
        let mut out: Vec<TagAccountCount> = rows.collect::<Result<_, _>>()?;
        // A loan's view takes the bookings of other accounts that reference or are
        // linked to it (`filter_clauses`); a handful of loans, one count each.
        let loans: Vec<i64> = db
            .prepare(
                "SELECT id FROM accounts WHERE kind = 'loan' AND deleted_ms IS NULL \
                 ORDER BY sort_order, id",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for loan in loans {
            let filter = BookingFilter {
                account_ids: vec![loan],
                tag_ids: vec![tag_id],
                ..Default::default()
            };
            let (cte, where_sql, mut args) = self.filter_clauses_by_part(&db, &filter)?;
            args.push(Box::new(loan));
            let not_own = args.len();
            args.push(Box::new(tag_id));
            // starts from the tag's links: the loan clause (IBAN / number in the purpose)
            // would otherwise scan every booking once per loan
            let n: i64 = db.query_row(
                &format!(
                    "{cte}SELECT COUNT(*) {FROM_SQL} WHERE t.id IN \
                     (SELECT transaction_id FROM transaction_tags WHERE tag_id = ?{}) \
                     AND {where_sql} AND t.account_id != ?{not_own}",
                    args.len()
                ),
                params_from_iter(args.iter().map(|b| b.as_ref())),
                |r| r.get(0),
            )?;
            if n > 0 {
                out.push(TagAccountCount {
                    account_id: loan,
                    booking_count: n as u32,
                    linked: true,
                });
            }
        }
        Ok(out)
    }
}

impl Vault {
    /// The totals under `filter`, its own tag choice replaced by `tag_ids`.
    fn tag_totals_of(
        &self,
        filter: BookingFilter,
        tag_ids: Vec<i64>,
    ) -> Result<Vec<TagTotal>, CoreError> {
        let filter = BookingFilter {
            tag_ids,
            untagged_only: false,
            limit: 0,
            offset: 0,
            whole_days: false,
            ..filter
        };
        let db = self.db()?;
        // Entries and shares of the filter, then one pass over the tag links: no lookup of a
        // booking row per link (that read ~200 ms on 41k bookings with a third tagged). A split
        // booking counts by the parts the filter keeps (loan views: only the linked ones, #2345;
        // with a category filter only that category's), each under its own tags (#2773).
        let kept = self.kept_entries(&db, &filter)?;
        let scope = SumsScope::every_booking(sum_account_count(&filter.account_ids))
            .of_side(&db, &filter)?;
        totals_of(
            &db,
            kept,
            &scope,
            &totals_set(&db, &filter)?,
            &NetCurrencies::read(&db, &filter)?,
        )
    }
}

/// Bookings and sum per tag of the entries `kept` (those of one booking next to each other), plus
/// the untagged row; one pass over the live tags' links. `scope` is for `sum_cents`, `net_scope`
/// and `currencies` are for the net sums.
fn totals_of(
    db: &rusqlite::Connection,
    kept: Vec<KeptEntry>,
    scope: &SumsScope,
    net_scope: &SumsScope,
    currencies: &NetCurrencies,
) -> Result<Vec<TagTotal>, CoreError> {
    // booking -> (part uuid, tag) of its live tags
    let mut links: HashMap<i64, Vec<(String, i64)>> = HashMap::new();
    let mut stmt = db.prepare(
        "SELECT x.transaction_id, x.part_uuid, x.tag_id FROM transaction_tags x \
         JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL",
    )?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })? {
        let (booking, part, tag) = row?;
        links.entry(booking).or_default().push((part, tag));
    }
    // `None` = without a tag
    let mut per_tag: HashMap<Option<i64>, Tally> = HashMap::new();
    // this booking's sum per tag (`None` = its entries without a tag), reused
    let mut sums: Vec<(Option<i64>, i64)> = Vec::new();
    let mut entries = kept.into_iter().peekable();
    while let Some(e) = entries.next() {
        let id = e.booking_id;
        let tags = links.get(&id).map(Vec::as_slice).unwrap_or_default();
        let mut add = |part: &str, share: i64| {
            let mut tagged = false;
            for (_, tag) in tags.iter().filter(|(p, _)| p == part) {
                tagged = true;
                add_to(&mut sums, Some(*tag), share);
            }
            if !tagged {
                add_to(&mut sums, None, share);
            }
        };
        add(&e.part_uuid, e.share);
        while let Some(more) = entries.next_if(|more| more.booking_id == id) {
            add(&more.part_uuid, more.share);
        }
        // a booking has one currency, also for its parts
        let counts = scope.counts_currency(&e.currency);
        let in_net = net_scope.has(e.account_id);
        let other = currencies.other(e.account_id, &e.currency);
        for (tag, sum) in sums.drain(..) {
            let tally = per_tag.entry(tag).or_default();
            tally.count += 1;
            if counts {
                tally.sum = tally.sum.saturating_add(sum);
            } else {
                let apart = tally.apart.entry(e.currency.to_uppercase()).or_default();
                *apart = apart.saturating_add(sum);
            }
            if !in_net {
                continue;
            }
            let net = match &other {
                None => &mut tally.net,
                Some(currency) => tally.others.entry(currency.clone()).or_default(),
            };
            *net = net.saturating_add(sum);
        }
    }
    // like the other "Zusätzlich" lines: nothing left, nothing to name
    let amounts = |per: BTreeMap<String, i64>| -> Vec<CurrencyAmount> {
        per.into_iter()
            .filter(|(_, cents)| *cents != 0)
            .map(|(currency, cents)| CurrencyAmount { currency, cents })
            .collect()
    };
    let mut out: Vec<TagTotal> = per_tag
        .into_iter()
        .map(|(tag_id, tally)| TagTotal {
            tag_id,
            booking_count: tally.count,
            sum_cents: tally.sum,
            net_cents: tally.net,
            net_other_currencies: amounts(tally.others),
            other_currencies: amounts(tally.apart),
        })
        .collect();
    out.sort_by_key(|t| (t.tag_id.is_none(), t.tag_id));
    Ok(out)
}

/// One tag while adding up.
#[derive(Default)]
struct Tally {
    count: u32,
    sum: i64,
    net: i64,
    others: BTreeMap<String, i64>,
    /// What `sum` leaves out.
    apart: BTreeMap<String, i64>,
}

/// Adds `share` to the sum of `tag` in `sums` (a booking's few tags: a linear search).
fn add_to(sums: &mut Vec<(Option<i64>, i64)>, tag: Option<i64>, share: i64) {
    match sums.iter_mut().find(|(t, _)| *t == tag) {
        Some((_, sum)) => *sum = sum.saturating_add(share),
        None => sums.push((tag, share)),
    }
}
