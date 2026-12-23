//! What a counter-booking rule (`MatchKind::CounterBooking`, #3510) matches: transfers between
//! own accounts. A booking needs its counterparty's own IBAN, or a single counter booking on
//! another own account plus transfer wording, an own IBAN or a neutral category on either side.
//! The payment-service and card pairs of `transfer_pairs.rs` count with their own conditions.
//!
//! The rules before it are asked for both sides first, so the order in which bookings are read
//! does not matter. If the other side has a non-neutral category, nothing is assigned, and an
//! earlier assignment of the rule is given back (ADR 0003); so it is when a later booking makes
//! the counter booking ambiguous or turns out to be the purchase it funds. A top-up that funds a
//! purchase is never a transfer, not even with an own IBAN; a debit that is known to be a payout
//! is no purchase.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::{LIVE_BOOKINGS_SQL, Vault};
use crate::error::CoreResult;
use crate::iban::normalize_iban;
use crate::merchants::{FlowKind, MerchantRules, classify_by_kind};
use crate::models::{AccountKind, CategoryRole, MatchKind};
use crate::rules::{CompiledRule, RuleRow, RuleSet};

/// The bookings a rule run may categorise.
#[derive(Clone, Copy)]
pub(super) struct RuleScope<'a> {
    /// Only bookings without a category; otherwise also those a rule categorised.
    only_uncategorised: bool,
    only: Option<&'a HashSet<i64>>,
}

impl<'a> RuleScope<'a> {
    pub(super) fn new(only_uncategorised: bool, only: Option<&'a HashSet<i64>>) -> Self {
        Self {
            only_uncategorised,
            only,
        }
    }
}

/// The category of one side of a possible transfer, as far as the rule may not change it.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// None yet, and no earlier rule gives one.
    Open,
    Neutral(i64),
    /// A category with another role, or split into parts.
    Other,
}

struct Leg {
    row: RuleRow,
    side: Side,
    /// The category is this rule's own from an earlier run.
    own_earlier: bool,
    /// So it is, or that of a counter-booking rule further down: a full run would ask this rule
    /// first, so the category is neither evidence nor one to take over.
    derived: bool,
    /// Counterparty and own account, normalised.
    counterparty_iban: String,
    account_iban: String,
}

/// Booking to its possible counter bookings, both ways.
#[derive(Default)]
struct Pairs {
    of: HashMap<i64, HashSet<i64>>,
    /// Pairs (smaller id first) that need no further evidence.
    proven: HashSet<(i64, i64)>,
}

impl Pairs {
    fn add(&mut self, a: i64, b: i64, proven: bool) {
        self.of.entry(a).or_default().insert(b);
        self.of.entry(b).or_default().insert(a);
        if proven {
            self.proven.insert((a.min(b), a.max(b)));
        }
    }

    fn with(candidates: Vec<(i64, i64, bool)>) -> Self {
        let mut pairs = Self::default();
        for (a, b, proven) in candidates {
            pairs.add(a, b, proven);
        }
        pairs
    }

    /// Drops pairs whose IBANs name different accounts.
    fn keep_consistent(&mut self, legs: &HashMap<i64, Leg>, own_ibans: &HashSet<String>) {
        let proven = &self.proven;
        for (id, others) in &mut self.of {
            others.retain(|o| match (legs.get(id), legs.get(o)) {
                (Some(a), Some(b)) => {
                    let proven = proven.contains(&(*id.min(o), *id.max(o)));
                    a.can_name(b, own_ibans, proven) && b.can_name(a, own_ibans, proven)
                }
                _ => false,
            });
        }
    }

    fn eligible<'a>(
        &'a self,
        id: i64,
        legs: &'a HashMap<i64, Leg>,
    ) -> impl Iterator<Item = i64> + 'a {
        self.of
            .get(&id)
            .into_iter()
            .flatten()
            .copied()
            .filter(|o| legs[o].side != Side::Other)
    }

    /// The counter booking when both sides have no other choice.
    fn partner(&self, id: i64, legs: &HashMap<i64, Leg>) -> Option<i64> {
        let single = |id| {
            let mut it = self.eligible(id, legs);
            it.next().filter(|_| it.next().is_none())
        };
        single(id).filter(|&o| single(o) == Some(id))
    }
}

impl Leg {
    /// Whether the counterparty IBAN allows `other` to be the counter booking: an own IBAN has
    /// to be that account's. A foreign one only fits an account without an IBAN, or a `proven`
    /// pair: a card bill can be debited by a collective account of the bank.
    fn can_name(&self, other: &Leg, own_ibans: &HashSet<String>, proven: bool) -> bool {
        let iban = &self.counterparty_iban;
        iban.is_empty()
            || *iban == other.account_iban
            || ((proven || other.account_iban.is_empty()) && !own_ibans.contains(iban))
    }

    /// Read as an investment without a category (#94: a savings plan booked on a depot's
    /// settlement account): stays one, whatever its IBAN says.
    fn is_investment(&self) -> bool {
        let r = &self.row;
        let kind = MerchantRules::builtin()
            .bundled(&r.counterparty, &r.purpose)
            .kind;
        classify_by_kind(
            r.amount_cents,
            &r.counterparty,
            &r.purpose,
            &r.booking_text,
            kind,
            None,
            AccountKind::Checking,
        ) == FlowKind::Investment
    }
}

impl Vault {
    /// Works out what the counter-booking rules in `set` match. Reads nothing without one.
    pub(super) fn resolve_counter_rules(
        conn: &Connection,
        set: &mut RuleSet,
        scope: RuleScope,
    ) -> CoreResult<()> {
        // in priority order: a later one sees what an earlier one takes
        for i in 0..set.rules().len() {
            let rule = &set.rules()[i];
            if rule.rule.match_kind == MatchKind::CounterBooking && rule.rule.enabled {
                let (hits, released) = counter_hits(conn, set, i, scope)?;
                set.set_counter_hits(i, hits, released);
            }
        }
        Ok(())
    }
}

/// Booking to category for the rule at `index`, and the bookings it gives back.
fn counter_hits(
    conn: &Connection,
    set: &RuleSet,
    index: usize,
    scope: RuleScope,
) -> CoreResult<(HashMap<i64, i64>, HashSet<i64>)> {
    let rule = &set.rules()[index];
    let roles = Vault::category_roles(conn)?;
    let is_neutral = |c: i64| roles.get(&c).is_some_and(|r| r.0 == CategoryRole::Neutral);
    let (mut hits, mut released) = (HashMap::new(), HashSet::new());
    // only a neutral category makes a transfer
    if !is_neutral(rule.rule.category_id) {
        return Ok((hits, released));
    }
    let own_ibans = Vault::own_ibans(conn)?;
    let in_scope = scope_bookings(conn, rule.rule.id, scope, set.released())?;
    let ids: HashSet<i64> = in_scope.keys().copied().collect();

    let mut counter = Pairs::default();
    for (a, b) in Vault::counter_candidates(conn, &ids)? {
        counter.add(a, b, false);
    }
    let services = Pairs::with(Vault::service_candidates(conn, true)?);
    let cards = Pairs::with(Vault::card_candidates(conn, true)?);
    let mut kinds = [counter, services, cards];

    let purchases = Vault::funded_purchases(conn, |iban, by_hand| {
        own_ibans.contains(&normalize_iban(iban)) || by_hand.is_some_and(is_neutral)
    })?;
    let mut needed: HashSet<i64> = kinds.iter().flat_map(|p| p.of.keys().copied()).collect();
    needed.extend(&purchases);
    needed.extend(
        in_scope
            .iter()
            .filter(|(_, iban)| own_ibans.contains(*iban))
            .map(|(id, _)| *id),
    );
    let earlier = |row: &RuleRow| {
        let input = row.input();
        set.rules()[..index]
            .iter()
            .filter(|r| r.rule.category_id != 0)
            .find(|r| r.matches(&input))
            .map(|r| r.category_for(&input))
    };
    let from_here: HashSet<i64> = set.rules()[index..]
        .iter()
        .filter(|r| r.rule.match_kind == MatchKind::CounterBooking)
        .map(|r| r.rule.id)
        .collect();
    let mut legs = HashMap::new();
    for (row, split, archived) in load_rows(conn, &needed)? {
        let own_earlier = scope.only_uncategorised && row.rule_id == Some(rule.rule.id);
        let category = match row.category_id {
            Some(c) if own_earlier || !ids.contains(&row.id) => Some(c),
            // open, or just given back by a rule before; no rule runs on an archived account
            _ if archived => None,
            _ => earlier(&row),
        };
        let side = match category {
            _ if split || purchases.contains(&row.id) => Side::Other,
            None => Side::Open,
            Some(c) if is_neutral(c) => Side::Neutral(c),
            Some(_) => Side::Other,
        };
        let leg = Leg {
            side,
            own_earlier,
            derived: scope.only_uncategorised
                && row.rule_id.is_some_and(|id| from_here.contains(&id)),
            counterparty_iban: normalize_iban(&row.counterparty_iban),
            account_iban: normalize_iban(&row.account_iban),
            row,
        };
        legs.insert(leg.row.id, leg);
    }
    for pairs in &mut kinds {
        pairs.keep_consistent(&legs, &own_ibans);
    }

    for id in ids {
        let Some(leg) = legs.get(&id) else {
            continue;
        };
        let has_candidates = kinds
            .iter()
            .any(|p| p.of.get(&id).is_some_and(|o| !o.is_empty()));
        // every possible counter booking has a category that is no transfer
        let blocked =
            has_candidates && kinds.iter().all(|p| p.eligible(id, &legs).next().is_none());
        if let (Some(category), true) = (leg.row.category_id, leg.own_earlier) {
            // without any candidate (its account was removed) the assignment stays
            let now = if blocked || purchases.contains(&id) {
                None
            } else if has_candidates {
                transfer_category(rule, leg, &kinds, &legs, &own_ibans)
            } else {
                Some(category)
            };
            if let Some(now) = now {
                hits.insert(id, now);
            }
            if now != Some(category) {
                released.insert(id);
            }
            continue;
        }
        if leg.side != Side::Open
            || blocked
            || !rule.rule.admits(leg.row.account_id, leg.row.amount_cents)
        {
            continue;
        }
        let found = transfer_category(rule, leg, &kinds, &legs, &own_ibans);
        if let Some(category) = found.filter(|_| !leg.is_investment()) {
            hits.insert(id, category);
        }
    }
    Ok((hits, released))
}

/// The category for an open booking with enough evidence: that of a neutral counter booking,
/// else the rule's.
fn transfer_category(
    rule: &CompiledRule,
    leg: &Leg,
    kinds: &[Pairs; 3],
    legs: &HashMap<i64, Leg>,
    own_ibans: &HashSet<String>,
) -> Option<i64> {
    let id = leg.row.id;
    let evident = |l: &Leg| {
        own_ibans.contains(&l.counterparty_iban)
            || (matches!(l.side, Side::Neutral(_)) && !l.derived)
            || rule.has_transfer_words(&l.row.input())
    };
    // evidence counts for the general pairs only: the others have conditions of their own
    let [counter, services, cards] = kinds;
    let choice = |id: i64| {
        let mut found = [(counter, true), (services, false), (cards, false)]
            .into_iter()
            .filter_map(|(pairs, general)| {
                let other = pairs.partner(id, legs)?;
                let proven = pairs.proven.contains(&(id.min(other), id.max(other)));
                (proven || general && (evident(&legs[&id]) || evident(&legs[&other])))
                    .then_some(other)
            });
        let first = found.next()?;
        // two searches with different answers are as ambiguous as two answers in one
        found.all(|other| other == first).then_some(first)
    };
    let partner = choice(id).filter(|&other| choice(other) == Some(id));
    match partner.map(|other| &legs[&other]) {
        Some(Leg {
            side: Side::Neutral(category),
            derived: false,
            ..
        }) => Some(*category),
        Some(_) => Some(rule.rule.category_id),
        None => own_ibans
            .contains(&leg.counterparty_iban)
            .then_some(rule.rule.category_id),
    }
}

/// The bookings the run may categorise, those the rule did and those `released` in this run,
/// with their counterparty IBAN.
fn scope_bookings(
    conn: &Connection,
    rule_id: i64,
    scope: RuleScope,
    released: &HashSet<i64>,
) -> CoreResult<HashMap<i64, String>> {
    let source = if scope.only_uncategorised {
        let released: Vec<i64> = released.iter().copied().collect();
        format!(
            "(t.category_source = 'none' OR (t.category_source = 'rule' AND t.rule_id = ?1)
              OR t.id IN ({}))",
            super::sql_int_list(&released)
        )
    } else {
        "(t.category_source != 'manual' AND ?1 = ?1)".to_string()
    };
    let mut rows: HashMap<i64, String> = conn
        .prepare(&format!(
            "SELECT t.id, t.counterparty_iban FROM transactions t JOIN accounts a ON a.id = t.account_id
             WHERE {LIVE_BOOKINGS_SQL} AND a.archived_unix IS NULL AND {source} AND NOT {}",
            crate::planning::entry_sql::is_split("t")
        ))?
        .query_map([rule_id], |r| {
            Ok((r.get(0)?, normalize_iban(&r.get::<_, String>(1)?)))
        })?
        .collect::<Result<_, _>>()?;
    if let Some(only) = scope.only {
        rows.retain(|id, _| only.contains(id));
    }
    Ok(rows)
}

/// The bookings with these ids: whether each is split, and on an archived account.
fn load_rows(conn: &Connection, ids: &HashSet<i64>) -> CoreResult<Vec<(RuleRow, bool, bool)>> {
    let rows = conn
        .prepare(&format!(
            "SELECT {}, {}, a.archived_unix IS NOT NULL FROM transactions t JOIN accounts a ON a.id = t.account_id
             WHERE t.id IN (SELECT value FROM json_each(?1))",
            RuleRow::COLUMNS,
            crate::planning::entry_sql::is_split("t")
        ))?
        .query_map([serde_json::to_string(ids)?], |r| {
            Ok((RuleRow::read(r)?, r.get(12)?, r.get(13)?))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

#[cfg(test)]
#[path = "counter_rule_tests.rs"]
mod tests;
