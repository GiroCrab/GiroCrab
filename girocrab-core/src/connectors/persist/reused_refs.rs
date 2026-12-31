//! A camt bank reference (`AcctSvcrRef`) that the bank gives to more than one
//! booking (#2343). The camt parser keeps such a reference as id only on its
//! first occurrence within one document (#445). The same reference can still
//! come back in another document of the same fetch, or belong to a booking
//! stored by an earlier fetch. Stored under the same id, the second booking
//! would be taken for the first and dropped without a word.

use rusqlite::{Connection, params};

use super::*;
use crate::connectors::fints::pain008::validate_creditor_id;

/// The fields that tell two bookings under one reference apart. The purpose
/// is compared as the switch between MT940 and camt compares it
/// ([`switch_purpose`]): no whitespace, no case, the text after `SVWZ+`.
#[derive(Clone)]
struct Content {
    booking_date: String,
    amount_cents: i64,
    purpose: String,
    /// The purpose is clean text from the bank. A stored one with mojibake is
    /// healed by the next fetch ([`refresh_existing`]), and one the user edited
    /// (`text_ms`) is not the bank's (#2429), so neither counts as other text.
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
        self.booking_date != other.booking_date
            || self.amount_cents != other.amount_cents
            || self.text_differs(other)
    }

    /// Clean purposes of which neither contains the other.
    fn text_differs(&self, other: &Self) -> bool {
        self.clean
            && other.clean
            && !self.purpose.contains(&other.purpose)
            && !other.purpose.contains(&self.purpose)
    }

    /// Days between the two booking dates, `None` when one is no day.
    fn day_gap(&self, other: &Self) -> Option<i64> {
        let day = |s: &str| crate::dates::parse_iso(s);
        day(&self.booking_date)
            .zip(day(&other.booking_date))
            .map(|(a, b)| crate::dates::days_between(a, b).abs())
    }
}

/// What a booking names of its own: counterparty IBAN and SEPA references. Both sides
/// naming one and differing are different payments, as in [`iban_conflict`] (#1715).
/// The end-to-end reference is compared exactly (trimmed), as the import does
/// (`e2e_differs`); IBAN, mandate and creditor id without spaces and case.
#[derive(Clone)]
struct Ids {
    iban: String,
    end_to_end: String,
    mandate: String,
    creditor: String,
    /// A MoneyMoney row: older imports kept only the first word of an end-to-end
    /// reference with a space (#3571), so only that word is compared.
    imported: bool,
}

impl Ids {
    fn of(t: &RemoteTransaction) -> Self {
        Self {
            iban: t.counterparty_iban.clone(),
            end_to_end: t.end_to_end_id.clone(),
            mandate: t.mandate_id.clone(),
            creditor: t.creditor_id.clone(),
            imported: false,
        }
    }

    fn conflict(&self, other: &Self) -> bool {
        let (mut a, mut b) = (self.end_to_end.trim(), other.end_to_end.trim());
        if self.imported || other.imported {
            (a, b) = (first_word(a), first_word(b));
        }
        iban_conflict(&self.iban, &other.iban)
            || (!a.is_empty() && !b.is_empty() && a != b)
            || iban_conflict(&self.mandate, &other.mandate)
            || iban_conflict(&self.creditor, &other.creditor)
    }

    /// Takes over the values `other` names where this one is empty: a repeat that names
    /// more says which payment it is, and a later delivery naming another value conflicts.
    fn fill(&mut self, other: &Self) {
        for (mine, theirs) in [
            (&mut self.iban, &other.iban),
            (&mut self.end_to_end, &other.end_to_end),
            (&mut self.mandate, &other.mandate),
            (&mut self.creditor, &other.creditor),
        ] {
            if mine.trim().is_empty() && !theirs.trim().is_empty() {
                mine.clone_from(theirs);
            }
        }
    }

    /// The same values, empty ones included: a row stored from this very delivery.
    fn same(&self, other: &Self) -> bool {
        squash(&self.iban) == squash(&other.iban)
            && self.end_to_end.trim() == other.end_to_end.trim()
            && squash(&self.mandate) == squash(&other.mandate)
            && squash(&self.creditor) == squash(&other.creditor)
    }
}

fn first_word(s: &str) -> &str {
    s.split_whitespace().next().unwrap_or_default()
}

/// The row stored under a fetched `camt:` reference.
struct StoredRow {
    id: i64,
    content: Content,
    /// As stored, with the references an import appended.
    purpose: String,
    counterparty: String,
    ids: Ids,
    /// A MoneyMoney row the bank booking adopted (`import_fp` set).
    imported: bool,
    /// Not deleted by the user.
    live: bool,
    /// Counterparty or purpose edited by the user (`text_ms`): the purpose cannot
    /// tell it from another booking, its counterparty IBAN and SEPA references still can.
    edited: bool,
}

impl StoredRow {
    /// Surely the fetched booking `t`, stored from an import that kept only the first word of
    /// its end-to-end reference (#3571): the purpose, which the user did not edit, names the
    /// whole reference, and the payee is the same. Before [`Ids::imported`] the two references
    /// conflicted, and a fetch stored the booking a second time (#4071). The first word alone
    /// proves nothing: it can be as common as "RE".
    fn cut_from(&self, t: &RemoteTransaction) -> bool {
        let (mine, whole) = (self.ids.end_to_end.trim(), t.end_to_end_id.trim());
        let iban = squash(&self.ids.iban);
        self.imported
            && !self.edited
            && mine != whole
            && !mine.is_empty()
            && mine == first_word(whole)
            && names_end_to_end(&self.purpose, t)
            && (squash(&self.counterparty) == squash(&t.counterparty)
                || (!iban.is_empty() && iban == squash(&t.counterparty_iban)))
    }
}

/// The purpose ends in the references of `t` as the import appends them: `EREF:` with the whole
/// end-to-end reference, then the mandate and creditor id the bank names. All of it has to
/// match, as a reference may itself hold such a label. Not every bank names the creditor id;
/// without it one with valid check digits counts.
fn names_end_to_end(purpose: &str, t: &RemoteTransaction) -> bool {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let purpose = format!(" {}", words(purpose));
    let Some(rest) = purpose
        .split_once(" EREF: ")
        .and_then(|(_, refs)| refs.strip_prefix(&words(&t.end_to_end_id)))
    else {
        return false;
    };
    let (mandate, creditor) = (words(&t.mandate_id), words(&t.creditor_id));
    let rest = match rest.strip_prefix(&format!(" MREF: {mandate}")) {
        Some(after) if !mandate.is_empty() => after,
        _ => rest,
    };
    rest.is_empty()
        || rest
            .strip_prefix(" CRED: ")
            .is_some_and(|id| id == creditor || (creditor.is_empty() && validate_creditor_id(id)))
}

/// How a fetched booking fits the MoneyMoney row that took over its reference, smaller
/// is better: purpose, then payee, then days apart. `None` when it cannot be that
/// booking. `find_twin` adopted the row by amount and at most two days apart, whatever
/// its purpose, and the row keeps its own day and purpose, so [`Content::differs`]
/// alone would take it for another booking. A counterparty IBAN or SEPA reference
/// that says otherwise makes the fetched booking another one (a reused reference).
fn adopted_fit(
    row: &StoredRow,
    fetched: &Content,
    payee: &str,
    ids: &Ids,
) -> Option<(bool, bool, i64)> {
    let days = row.content.day_gap(fetched)?;
    (row.imported
        && row.content.amount_cents == fetched.amount_cents
        && days <= 2
        && !row.ids.conflict(ids))
    .then(|| {
        (
            row.content.text_differs(fetched),
            squash(payee) != squash(&row.counterparty),
            days,
        )
    })
}

/// An adopted MoneyMoney row whose booking the bank delivered again, for the repair of
/// copies an earlier fetch stored beside it.
struct Adopted {
    account_ref: String,
    account_id: i64,
    row_id: i64,
    content_id: String,
    content_key: String,
    fetched: Content,
    ids: Ids,
}

/// Gives every fetched `camt:` booking whose reference already names another
/// booking its content id instead: another booking earlier in this fetch, or a
/// stored one (soft-deleted rows included, they keep their id). The content id
/// counts identical bookings of the account in fetch order, like
/// [`ContentIds`], so the next fetch computes the same id and finds it stored.
/// A booking the bank delivers again under its reference keeps it; one it
/// repeats within the fetch (on a second page) gets the same content id again.
/// A booking the parser of another document already gave a content id (the
/// reference came twice there) takes that id, so it is stored once; not one that
/// names another counterparty IBAN or SEPA reference, which is another booking.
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
    let mut stored_ids = tx.prepare_cached(
        "SELECT counterparty_iban, end_to_end_id, mandate_id, creditor_id, import_fp != ''
           FROM transactions WHERE account_id = ?1 AND external_id = ?2",
    )?;
    let mut stored = tx.prepare_cached(
        "SELECT id, booking_date, amount_cents, purpose, counterparty, import_fp != '', deleted_ms IS NULL,
                counterparty_iban, end_to_end_id, mandate_id, creditor_id, text_ms
           FROM transactions
          WHERE account_id = ?1 AND external_id = ?2",
    )?;
    let mut account_ids: HashMap<String, Option<i64>> = HashMap::new();
    let mut first: HashMap<(String, String), (Content, Ids)> = HashMap::new();
    let mut occurrences: HashMap<String, ContentIds> = HashMap::new();
    // per delivery: the content id of each payment under it (a repeat names no other ids)
    let mut allocated: HashMap<(String, String, String), Vec<(Ids, String)>> = HashMap::new();
    // content ids of the fetch per account and content, each taken once
    let mut parsed: HashMap<(String, String), Vec<(String, Ids)>> = HashMap::new();
    for t in transactions.iter() {
        if !t.external_id.starts_with(CAMT_ID_PREFIX) {
            let ids = parsed
                .entry((t.account_ref.clone(), t.content_key()))
                .or_default();
            if !ids.iter().any(|(id, _)| id == &t.external_id) {
                ids.push((t.external_id.clone(), Ids::of(t)));
            }
        }
    }
    // per delivery and its content id (one per payment): the id it is stored under
    let mut separated: HashMap<(String, String, String, String), String> = HashMap::new();
    let mut adopted: Vec<Adopted> = Vec::new();
    // stored rows whose reference went to another booking of this fetch
    let mut displaced: Vec<(String, String, StoredRow)> = Vec::new();
    let was_camt: Vec<bool> = transactions
        .iter()
        .map(|t| t.external_id.starts_with(CAMT_ID_PREFIX))
        .collect();
    // the bookings of the fetch without a reference: (account, content, payee, ids)
    let unreferenced: Vec<(String, Content, String, Ids)> = transactions
        .iter()
        .zip(&was_camt)
        .filter(|(_, camt)| !**camt)
        .map(|(t, _)| {
            (
                t.account_ref.clone(),
                Content::of(&t.booking_date, t.amount_cents, &t.purpose),
                t.counterparty.clone(),
                Ids::of(t),
            )
        })
        .collect();
    // separated bookings without a parser id, given a content id after the loop
    let mut pending: Vec<Pending> = Vec::new();
    for (index, t) in transactions.iter_mut().enumerate() {
        // Every booking counts, so an id is the same whichever of them got the
        // reference; a delivery repeated on a second page counts once. One naming
        // another counterparty IBAN or SEPA reference is another payment and counts.
        let delivery = (
            t.account_ref.clone(),
            t.external_id.clone(),
            t.content_key(),
        );
        let ids = Ids::of(t);
        let payments = allocated.entry(delivery.clone()).or_default();
        let content_id = match payments.iter_mut().find(|(other, _)| !ids.conflict(other)) {
            Some((known, id)) => {
                known.fill(&ids);
                id.clone()
            }
            None => {
                let id = occurrences
                    .entry(t.account_ref.clone())
                    .or_default()
                    .next(t);
                payments.push((ids.clone(), id.clone()));
                id
            }
        };
        if !t.external_id.starts_with(CAMT_ID_PREFIX) {
            continue;
        }
        let fetched = Content::of(&t.booking_date, t.amount_cents, &t.purpose);
        let key = (t.account_ref.clone(), t.external_id.clone());
        let other = match first.get_mut(&key) {
            Some((earlier, earlier_ids)) => {
                let other = fetched.differs(earlier) || earlier_ids.conflict(&ids);
                if !other {
                    earlier_ids.fill(&ids);
                }
                other
            }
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
                            let purpose: String = r.get(3)?;
                            let mut content =
                                Content::of(&r.get::<_, String>(1)?, r.get(2)?, &purpose);
                            let edited = r.get::<_, i64>(11)? != 0;
                            content.clean &= !edited;
                            Ok(StoredRow {
                                id: r.get(0)?,
                                content,
                                purpose,
                                counterparty: r.get(4)?,
                                imported: r.get(5)?,
                                live: r.get(6)?,
                                edited,
                                ids: Ids {
                                    iban: r.get(7)?,
                                    end_to_end: r.get(8)?,
                                    mandate: r.get(9)?,
                                    creditor: r.get(10)?,
                                    imported: r.get(5)?,
                                },
                            })
                        })
                        .optional()?,
                    None => None,
                };
                // The MoneyMoney row adopted for this booking, under its own day and purpose:
                // unless a booking of the fetch without a reference fits it better. Then the
                // reference went to another booking and goes back to that one below. With the same
                // day and text only a cut end-to-end reference left a copy beside it (#4071).
                let adopted_here = row.as_ref().is_some_and(|row| {
                    if !fetched.differs(&row.content) {
                        return row.cut_from(t) && !row.ids.conflict(&ids);
                    }
                    adopted_fit(row, &fetched, &t.counterparty, &ids).is_some_and(|fit| {
                        !unreferenced.iter().any(|(a, c, payee, other)| {
                            a == &t.account_ref
                                && adopted_fit(row, c, payee, other).is_some_and(|f| f < fit)
                        })
                    })
                });
                match (row, account_id) {
                    (Some(row), Some(account_id)) if adopted_here => {
                        // a copy beside a row the user deleted is the one they kept
                        if row.live {
                            adopted.push(Adopted {
                                account_ref: t.account_ref.clone(),
                                account_id,
                                row_id: row.id,
                                content_id: content_id.clone(),
                                content_key: delivery.2.clone(),
                                fetched: fetched.clone(),
                                ids: ids.clone(),
                            });
                        }
                        first.insert(key, (fetched, ids.clone()));
                        false
                    }
                    // also with the same content: a stored row that names another counterparty
                    // IBAN or SEPA reference is another payment (#2585), adopted, edited or not;
                    // refreshing it would turn it into this one
                    (Some(row), _) if fetched.differs(&row.content) || row.ids.conflict(&ids) => {
                        displaced.push((key.0, key.1, row));
                        true
                    }
                    _ => {
                        first.insert(key, (fetched, ids.clone()));
                        false
                    }
                }
            }
        };
        if other {
            let (account_ref, external_id, content) = delivery;
            let key = (account_ref, external_id, content, content_id);
            if let Some(id) = separated.get(&key) {
                t.external_id = id.clone();
            } else if let Some(p) = pending.iter_mut().find(|p| p.key == key) {
                p.indices.push(index);
            } else {
                let parser_id = parsed
                    .get_mut(&(key.0.clone(), key.2.clone()))
                    .and_then(|list| {
                        let i = list.iter().position(|(_, other)| !ids.conflict(other))?;
                        Some(list.remove(i).0)
                    });
                match parser_id {
                    Some(id) => {
                        t.external_id = id.clone();
                        separated.insert(key, id);
                    }
                    None => pending.push(Pending {
                        candidates: (0..STORED_SCAN).map(|n| t.content_id(n)).collect(),
                        account_id: account_ids.get(&key.0).copied().flatten(),
                        key,
                        ids,
                        indices: vec![index],
                    }),
                }
            }
        }
    }
    let ids_of = |account_id: i64, id: &str| -> CoreResult<Option<Ids>> {
        Ok(stored_ids
            .query_row(params![account_id, id], |r| {
                Ok(Ids {
                    iban: r.get(0)?,
                    end_to_end: r.get(1)?,
                    mandate: r.get(2)?,
                    creditor: r.get(3)?,
                    imported: r.get(4)?,
                })
            })
            .optional()?)
    };
    for (p, id) in assign_stored_ids(&pending, &separated, &parsed, ids_of)? {
        for &i in &p.indices {
            transactions[i].external_id = id.clone();
        }
        separated.insert(p.key.clone(), id);
    }
    drop_copies_of_adopted(tx, transactions, &adopted)?;
    // content ids carry no account: taken is per account
    let taken: HashSet<(&String, &String)> = separated
        .iter()
        .map(|((account_ref, _, _, _), id)| (account_ref, id))
        .collect();
    let mut reclaimed: Vec<(String, String, String)> = Vec::new();
    // Every displaced row looks for its own payee's booking before any row falls back (#2539):
    // an earlier row's fallback must not take the booking a later row was paid to.
    let passes = [true, false]
        .into_iter()
        .flat_map(|strict| displaced.iter().map(move |row| (strict, row)));
    for (strict, (account_ref, camt_id, stored_row)) in passes {
        let row = &stored_row.content;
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
        // identical booking next to it is another one (#2493), as is one naming another
        // counterparty IBAN or SEPA reference.
        let payee = squash(&stored_row.counterparty);
        // The stored payee: also the ordinary name of a booking that now names the ultimate party
        // (`original_counterparty`, #1721); refreshing the row renames it (`ultimate_rename`).
        let names_payee = |t: &RemoteTransaction| {
            squash(&t.counterparty) == payee
                || (!payee.is_empty() && squash(&t.original_counterparty) == payee)
        };
        // The same counterparty IBAN on both sides is the same payee whatever the name says: one
        // the user edited (`text_ms`) or the bank renamed.
        let same_iban = |t: &RemoteTransaction| {
            let iban = squash(&stored_row.ids.iban);
            !iban.is_empty() && iban == squash(&t.counterparty_iban)
        };
        // The fallback never takes a booking naming another payee (#2539). A missing payee, one
        // with mojibake on either side, or one the user edited (`text_ms`, not the bank's name)
        // does not count as another one; conflicting IBANs or SEPA references still do (`found`).
        let other_payee = |t: &RemoteTransaction| {
            let theirs = squash(&t.counterparty);
            !stored_row.edited
                && !payee.is_empty()
                && !theirs.is_empty()
                && !names_payee(t)
                && !same_iban(t)
                && crate::text::is_clean(&stored_row.counterparty)
                && crate::text::is_clean(&t.counterparty)
        };
        let found = |same_payee: bool| {
            transactions.iter().zip(&was_camt).find_map(|(t, camt)| {
                (!camt
                    && &t.account_ref == account_ref
                    && !taken.contains(&(account_ref, &t.external_id))
                    && !reclaimed
                        .iter()
                        .any(|(a, id, _)| a == account_ref && id == &t.external_id)
                    && !Content::of(&t.booking_date, t.amount_cents, &t.purpose).differs(row)
                    && (names_payee(t) || (!same_payee && !other_payee(t)))
                    && !stored_row.ids.conflict(&Ids::of(t)))
                .then(|| t.external_id.clone())
            })
        };
        let free = |t: &RemoteTransaction| {
            &t.account_ref == account_ref
                && !taken.contains(&(account_ref, &t.external_id))
                && !reclaimed
                    .iter()
                    .any(|(a, id, _)| a == account_ref && id == &t.external_id)
        };
        // an adopted MoneyMoney row: the booking that fits it best
        let adopted_by = || {
            transactions
                .iter()
                .zip(&was_camt)
                .filter(|(t, camt)| !**camt && free(t))
                .filter_map(|(t, _)| {
                    let content = Content::of(&t.booking_date, t.amount_cents, &t.purpose);
                    adopted_fit(stored_row, &content, &t.counterparty, &Ids::of(t))
                        .map(|fit| (fit, t.external_id.clone()))
                })
                .min_by(|a, b| a.0.cmp(&b.0))
                .map(|(_, id)| id)
        };
        // An edited row's purpose no longer narrows the loose fit to its booking: any payee's
        // booking of the day would do, so an adopted row takes its best fit first.
        let id = if strict {
            found(true)
        } else if stored_row.edited {
            adopted_by().or_else(|| found(false))
        } else {
            found(false).or_else(adopted_by)
        };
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

/// More identical payments under one reused reference than this are not looked up.
const STORED_SCAN: u32 = 16;

/// A booking separated from a reused reference that no parser gave a content id.
struct Pending {
    /// (account, delivered id, content key, counted content id)
    key: (String, String, String, String),
    account_id: Option<i64>,
    ids: Ids,
    /// the first content ids of its content
    candidates: Vec<String>,
    /// the bookings of the fetch with this key (a repeat on a second page)
    indices: Vec<usize>,
}

/// The content ids of the separated bookings (#2585). Counting alone depends on which
/// identical payments a fetch delivers: a later fetch that leaves one out gives the next
/// payment the id an earlier fetch stored for another. So each stored row goes to one
/// booking only, over the whole fetch, best fit first: a row with the same counterparty
/// IBAN and SEPA references; then the counted id unless a row naming other references
/// holds it; then a row whose references do not conflict (the bank named one later);
/// then the first id without a row.
fn assign_stored_ids<'p>(
    pending: &'p [Pending],
    separated: &HashMap<(String, String, String, String), String>,
    parsed: &HashMap<(String, String), Vec<(String, Ids)>>,
    mut ids_of: impl FnMut(i64, &str) -> CoreResult<Option<Ids>>,
) -> CoreResult<Vec<(&'p Pending, String)>> {
    let mut stored: HashMap<(i64, String), Option<Ids>> = HashMap::new();
    let mut chosen: Vec<Option<String>> = vec![None; pending.len()];
    for pass in 0..4 {
        for (i, p) in pending.iter().enumerate() {
            if chosen[i].is_some() {
                continue;
            }
            let account = &p.key.0;
            let used = |id: &str, chosen: &[Option<String>]| {
                separated.iter().any(|((a, ..), v)| a == account && v == id)
                    || parsed
                        .get(&(account.clone(), p.key.2.clone()))
                        .is_some_and(|l| l.iter().any(|(other, _)| other == id))
                    || pending
                        .iter()
                        .zip(chosen)
                        .any(|(o, c)| &o.key.0 == account && c.as_deref() == Some(id))
            };
            let counted = std::slice::from_ref(&p.key.3);
            let ids_to_try: &[String] = if pass == 1 { counted } else { &p.candidates };
            for id in ids_to_try {
                if used(id, &chosen) {
                    continue;
                }
                let row = match p.account_id {
                    Some(account_id) => {
                        let key = (account_id, id.clone());
                        if !stored.contains_key(&key) {
                            let ids = ids_of(account_id, id)?;
                            stored.insert(key.clone(), ids);
                        }
                        stored[&key].as_ref()
                    }
                    None => None,
                };
                let fits = match pass {
                    0 => row.is_some_and(|row| row.same(&p.ids)),
                    1 => !row.is_some_and(|row| row.conflict(&p.ids)),
                    2 => row.is_some_and(|row| !row.conflict(&p.ids)),
                    _ => row.is_none(),
                };
                if fits {
                    chosen[i] = Some(id.clone());
                    break;
                }
            }
        }
    }
    Ok(pending
        .iter()
        .zip(chosen)
        .map(|(p, id)| (p, id.unwrap_or_else(|| p.key.3.clone())))
        .collect())
}

/// A fetch before this check took an adopted MoneyMoney row for another booking under
/// its reference and stored the bank booking a second time under its content id. The
/// next fetch computes the same id: the copy there goes when it is untouched and surely
/// that booking. The content id counts identical bookings of the fetch, so it is used
/// only when the fetch has no other booking with this content; the copy must also hold
/// the same counterparty IBAN and SEPA references, and no booking of this fetch may come
/// under that id. A copy whose counterparty or purpose the user corrected (`text_ms`)
/// stays. Archived and deleted accounts are left alone, as `store_fetch` stores nothing
/// for them.
fn drop_copies_of_adopted(
    tx: &Connection,
    transactions: &[RemoteTransaction],
    adopted: &[Adopted],
) -> CoreResult<()> {
    if adopted.is_empty() {
        return Ok(());
    }
    let mut open = tx.prepare_cached(
        "SELECT archived_unix IS NULL AND deleted_ms IS NULL FROM accounts WHERE id = ?1",
    )?;
    let mut copy = tx.prepare_cached(
        "SELECT id, booking_date, amount_cents, purpose,
                counterparty_iban, end_to_end_id, mandate_id, creditor_id
           FROM transactions
          WHERE account_id = ?1 AND external_id = ?2 AND deleted_ms IS NULL AND import_fp = ''
            AND text_ms = 0",
    )?;
    // once per fetch: the ids per account and content, and the ids delivered
    let mut by_content: HashMap<(&str, String), HashSet<&str>> = HashMap::new();
    let mut delivered: HashSet<(&str, &str)> = HashSet::new();
    for t in transactions {
        by_content
            .entry((t.account_ref.as_str(), t.content_key()))
            .or_default()
            .insert(t.external_id.as_str());
        delivered.insert((t.account_ref.as_str(), t.external_id.as_str()));
    }
    for a in adopted {
        let same_content = by_content
            .get(&(a.account_ref.as_str(), a.content_key.clone()))
            .map_or(0, HashSet::len);
        if same_content != 1
            || delivered.contains(&(a.account_ref.as_str(), a.content_id.as_str()))
            || !open.query_row([a.account_id], |r| r.get::<_, bool>(0))?
        {
            continue;
        }
        let found = copy
            .query_row(params![a.account_id, a.content_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    Content::of(&r.get::<_, String>(1)?, r.get(2)?, &r.get::<_, String>(3)?),
                    Ids {
                        iban: r.get(4)?,
                        end_to_end: r.get(5)?,
                        mandate: r.get(6)?,
                        creditor: r.get(7)?,
                        imported: false,
                    },
                ))
            })
            .optional()?;
        if let Some((copy_id, content, ids)) = found
            && !content.differs(&a.fetched)
            && ids.same(&a.ids)
        {
            crate::importers::moneymoney_import::drop_untouched_duplicate(tx, copy_id, a.row_id)?;
        }
    }
    Ok(())
}
