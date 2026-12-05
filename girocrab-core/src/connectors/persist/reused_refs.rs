//! A camt bank reference (`AcctSvcrRef`) that the bank gives to more than one
//! booking (#2343). The camt parser keeps such a reference as id only on its
//! first occurrence within one document (#445). The same reference can still
//! come back in another document of the same fetch, or belong to a booking
//! stored by an earlier fetch. Stored under the same id, the second booking
//! would be taken for the first and dropped without a word.

use std::collections::VecDeque;

use rusqlite::{Connection, params};

use super::*;

/// The fields that tell two bookings under one reference apart. The purpose
/// is compared as the switch between MT940 and camt compares it
/// ([`switch_purpose`]): no whitespace, no case, the text after `SVWZ+`.
#[derive(Clone)]
struct Content {
    booking_date: String,
    amount_cents: i64,
    purpose: String,
    /// The purpose is clean text. A stored one with mojibake is healed by the
    /// next fetch ([`refresh_existing`]), so it does not count as other text.
    clean: bool,
}

impl Content {
    fn of(booking_date: &str, amount_cents: i64, purpose: &str) -> Self {
        Self {
            booking_date: booking_date.to_string(),
            amount_cents,
            purpose: switch_purpose(purpose),
            clean: crate::text::is_clean(purpose),
        }
    }

    /// Another booking: a different day or amount, or a purpose that neither
    /// contains the other. A purpose an older version stored shorter (without
    /// the SEPA tags, say) still counts as the same booking.
    fn differs(&self, other: &Self) -> bool {
        let text_differs = self.clean
            && other.clean
            && !self.purpose.contains(&other.purpose)
            && !other.purpose.contains(&self.purpose);
        self.booking_date != other.booking_date
            || self.amount_cents != other.amount_cents
            || text_differs
    }

    /// A stored MoneyMoney row that took over the reference is the fetched booking when
    /// the amount is the same and the days are at most two apart: that is how
    /// `find_twin` adopted it, whatever its purpose. The row keeps its own day and
    /// purpose, so [`Content::differs`] would take it for another booking.
    fn adopted_as(&self, fetched: &Self) -> bool {
        let day = |s: &str| crate::dates::parse_iso(s);
        self.amount_cents == fetched.amount_cents
            && day(&self.booking_date)
                .zip(day(&fetched.booking_date))
                .is_some_and(|(a, b)| crate::dates::days_between(a, b).abs() <= 2)
    }
}

/// The row stored under a fetched `camt:` reference.
struct StoredRow {
    id: i64,
    content: Content,
    counterparty: String,
    /// A MoneyMoney row the bank booking adopted (`import_fp` set).
    imported: bool,
    /// Not deleted by the user.
    live: bool,
}

/// Gives every fetched `camt:` booking whose reference already names another
/// booking its content id instead: another booking earlier in this fetch, or a
/// stored one (soft-deleted rows included, they keep their id). The content id
/// counts identical bookings of the account in fetch order, like
/// [`ContentIds`], so the next fetch computes the same id and finds it stored.
/// A booking the bank delivers again under its reference keeps it; one it
/// repeats within the fetch (on a second page) gets the same content id again.
/// A booking the parser of another document already gave a content id (the
/// reference came twice there) takes that id, so it is stored once.
/// The stored booking itself, delivered under its content id by a fetch that
/// gives the reference to an older booking, gets the reference back (#2343).
pub(super) fn separate_reused_camt_refs(
    tx: &Connection,
    connection_id: i64,
    transactions: &mut [RemoteTransaction],
) -> CoreResult<()> {
    if !transactions
        .iter()
        .any(|t| t.external_id.starts_with(CAMT_ID_PREFIX))
    {
        return Ok(());
    }
    let mut account = tx.prepare_cached(
        // includes soft-deleted accounts, like the account lookup of `store_fetch`
        "SELECT id FROM accounts WHERE connection_id = ?1 AND external_ref = ?2",
    )?;
    let mut stored = tx.prepare_cached(
        "SELECT id, booking_date, amount_cents, purpose, counterparty, import_fp != '', deleted_ms IS NULL
           FROM transactions
          WHERE account_id = ?1 AND external_id = ?2",
    )?;
    let mut account_ids: HashMap<String, Option<i64>> = HashMap::new();
    let mut first: HashMap<(String, String), Content> = HashMap::new();
    let mut occurrences: HashMap<String, ContentIds> = HashMap::new();
    let mut allocated: HashMap<(String, String, String), String> = HashMap::new();
    // content ids of the fetch per account and content, each taken once
    let mut parsed: HashMap<(String, String), VecDeque<String>> = HashMap::new();
    for t in transactions.iter() {
        if !t.external_id.starts_with(CAMT_ID_PREFIX) {
            let ids = parsed
                .entry((t.account_ref.clone(), t.content_key()))
                .or_default();
            if !ids.contains(&t.external_id) {
                ids.push_back(t.external_id.clone());
            }
        }
    }
    let mut separated: HashMap<(String, String, String), String> = HashMap::new();
    // adopted MoneyMoney rows the bank delivered again, with the content id an earlier
    // fetch may have stored a copy under: (account, row, content id, fetched content)
    let mut adopted: Vec<(String, i64, i64, String, Content)> = Vec::new();
    // stored rows whose reference went to another booking of this fetch, with the payee they hold
    let mut displaced: Vec<(String, String, Content, String)> = Vec::new();
    let was_camt: Vec<bool> = transactions
        .iter()
        .map(|t| t.external_id.starts_with(CAMT_ID_PREFIX))
        .collect();
    for t in transactions.iter_mut() {
        // Every booking counts, so an id is the same whichever of them got the
        // reference; a delivery repeated on a second page counts once.
        let delivery = (
            t.account_ref.clone(),
            t.external_id.clone(),
            t.content_key(),
        );
        let content_id = match allocated.get(&delivery) {
            Some(id) => id.clone(),
            None => {
                let id = occurrences
                    .entry(t.account_ref.clone())
                    .or_default()
                    .next(t);
                allocated.insert(delivery.clone(), id.clone());
                id
            }
        };
        if !t.external_id.starts_with(CAMT_ID_PREFIX) {
            continue;
        }
        let fetched = Content::of(&t.booking_date, t.amount_cents, &t.purpose);
        let key = (t.account_ref.clone(), t.external_id.clone());
        let other = match first.get(&key) {
            Some(earlier) => fetched.differs(earlier),
            None => {
                let account_id = match account_ids.get(&t.account_ref) {
                    Some(id) => *id,
                    None => {
                        let id = account
                            .query_row(params![connection_id, t.account_ref], |r| r.get(0))
                            .optional()?;
                        account_ids.insert(t.account_ref.clone(), id);
                        id
                    }
                };
                let row = match account_id {
                    Some(id) => stored
                        .query_row(params![id, t.external_id], |r| {
                            Ok(StoredRow {
                                id: r.get(0)?,
                                content: Content::of(
                                    &r.get::<_, String>(1)?,
                                    r.get(2)?,
                                    &r.get::<_, String>(3)?,
                                ),
                                counterparty: r.get(4)?,
                                imported: r.get(5)?,
                                live: r.get(6)?,
                            })
                        })
                        .optional()?,
                    None => None,
                };
                match (row, account_id) {
                    // the MoneyMoney row adopted for this booking, under its own day and purpose
                    (Some(row), Some(account_id))
                        if row.imported
                            && fetched.differs(&row.content)
                            && row.content.adopted_as(&fetched) =>
                    {
                        // a copy beside a row the user deleted is the one they kept
                        if row.live {
                            adopted.push((
                                t.account_ref.clone(),
                                account_id,
                                row.id,
                                content_id.clone(),
                                fetched.clone(),
                            ));
                        }
                        first.insert(key, fetched);
                        false
                    }
                    (Some(row), _) if fetched.differs(&row.content) => {
                        displaced.push((key.0, key.1, row.content, row.counterparty));
                        true
                    }
                    _ => {
                        first.insert(key, fetched);
                        false
                    }
                }
            }
        };
        if other {
            t.external_id = separated
                .entry(delivery)
                .or_insert_with_key(|(account_ref, _, content)| {
                    parsed
                        .get_mut(&(account_ref.clone(), content.clone()))
                        .and_then(VecDeque::pop_front)
                        .unwrap_or(content_id)
                })
                .clone();
        }
    }
    drop_copies_of_adopted(tx, transactions, &adopted)?;
    // content ids carry no account: taken is per account
    let taken: HashSet<(&String, &String)> = separated
        .iter()
        .map(|((account_ref, _, _), id)| (account_ref, id))
        .collect();
    let mut reclaimed: Vec<(String, String, String)> = Vec::new();
    for (account_ref, camt_id, row, counterparty) in &displaced {
        // the stored booking came under its reference after all
        if transactions
            .iter()
            .any(|t| &t.account_ref == account_ref && &t.external_id == camt_id)
            || reclaimed
                .iter()
                .any(|(a, _, c)| a == account_ref && c == camt_id)
        {
            continue;
        }
        // The loose content check ignores the payee, so several bookings of the day can fit. The one
        // the stored row was paid to wins; only without such a booking does the first fit do — an
        // identical booking next to it is another one (#2493).
        let payee = squash(counterparty);
        let found = |same_payee: bool| {
            transactions.iter().zip(&was_camt).find_map(|(t, camt)| {
                (!camt
                    && &t.account_ref == account_ref
                    && !taken.contains(&(account_ref, &t.external_id))
                    && !reclaimed
                        .iter()
                        .any(|(a, id, _)| a == account_ref && id == &t.external_id)
                    && !Content::of(&t.booking_date, t.amount_cents, &t.purpose).differs(row)
                    && (!same_payee || squash(&t.counterparty) == payee))
                    .then(|| t.external_id.clone())
            })
        };
        let id = found(true).or_else(|| found(false));
        if let Some(id) = id {
            reclaimed.push((account_ref.clone(), id, camt_id.clone()));
        }
    }
    for (account_ref, id, camt_id) in reclaimed {
        for t in transactions
            .iter_mut()
            .filter(|t| t.account_ref == account_ref && t.external_id == id)
        {
            t.external_id = camt_id.clone();
        }
    }
    Ok(())
}

/// A fetch before this check took an adopted MoneyMoney row for another booking under
/// its reference and stored the bank booking a second time under its content id. The
/// next fetch computes the same id: an untouched copy there with the content of the
/// fetched booking goes, unless this fetch itself delivers a booking under that id.
fn drop_copies_of_adopted(
    tx: &Connection,
    transactions: &[RemoteTransaction],
    adopted: &[(String, i64, i64, String, Content)],
) -> CoreResult<()> {
    if adopted.is_empty() {
        return Ok(());
    }
    let mut copy = tx.prepare_cached(
        "SELECT id, booking_date, amount_cents, purpose FROM transactions
          WHERE account_id = ?1 AND external_id = ?2 AND deleted_ms IS NULL AND import_fp = ''",
    )?;
    for (account_ref, account_id, keep_id, content_id, fetched) in adopted {
        if transactions
            .iter()
            .any(|t| &t.account_ref == account_ref && &t.external_id == content_id)
        {
            continue;
        }
        let found = copy
            .query_row(params![account_id, content_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    Content::of(&r.get::<_, String>(1)?, r.get(2)?, &r.get::<_, String>(3)?),
                ))
            })
            .optional()?;
        if let Some((copy_id, content)) = found
            && !content.differs(fetched)
        {
            crate::importers::moneymoney_import::drop_untouched_duplicate(tx, copy_id, *keep_id)?;
        }
    }
    Ok(())
}
