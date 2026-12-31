//! Categorisation rules through the local API (#3101): `rules` reads them,
//! `create_rule` adds one while the user allows it (`ShareScope::allow_rule_edits`).
//!
//! - A rule is listed when it can touch a shared account (no account limit, or one
//!   of its accounts is shared); its `account_ids` list only the shared ones, and
//!   `match_count` counts only bookings on shared accounts.
//! - A pattern can hold a name or an IBAN: it is served only when the fields the
//!   rule reads are shared ([`reads_shared_fields`]), and masked like booking texts.
//!   The name is often a payee's name (the app proposes the merchant), so it is
//!   shared like `merchant`.
//! - A new rule is limited to shared accounts (`account_ids` is required: an empty
//!   list means "all accounts" in the core) and may only read shared fields, so
//!   neither applying it now nor on later syncs reaches or probes hidden data.
//! - Rules match the raw texts, in which the API masks IBANs and long numbers
//!   unless account numbers are shared, and a client sees what a rule hits: a
//!   pattern like `^Vertrag 123` would read a number back. Without them shared, a
//!   new rule is therefore a keyword rule on a text field whose pattern holds no
//!   numeric character and whose every word holds a letter
//!   ([`spares_masked_numbers`]). Its words are matched literally, so none reaches
//!   into a masked number: only a lone `-`, `/` or `.` fits between two digits.
//! - Accepted rest: what `[IBAN]` hides besides digits. Such a keyword still
//!   matches the country code of an IBAN (also from outside in: `an NL`) and a run
//!   of letters inside it (a bank code like `ABNA`, letters of an alphanumeric
//!   account number). The mask also takes words after an IBAN-like token with it
//!   at times (`Rechnung AB12 vom Kunden Hans Meier 2024 0815` is served as
//!   `Rechnung [IBAN]`), and a keyword matches those too. It never matches a
//!   digit. No rule on the pattern closes that without refusing ordinary keywords
//!   (`REWE` is as long as a bank code), and every probe leaves a rule in the
//!   user's list. Follow-up that would close it: rules created here match the
//!   masked texts, also on later syncs, which needs a marker stored per rule
//!   (a schema step).
//! - It goes last (after the user's rules) and, with `apply: uncategorized`,
//!   categorises only bookings without a category, like "Regeln jetzt anwenden".

use std::collections::{HashMap, HashSet};

use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};

use super::{ApiError, ApiErrorCode, ApiResult, ShareScope, shared_account_ids, shared_text};
use crate::error::CoreError;
use crate::models::{MatchKind, Rule, RuleField};
use crate::vault::Vault;

/// Longest rule name and pattern a client may send (characters).
const MAX_NAME: usize = 200;
const MAX_PATTERN: usize = 1000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiRule {
    pub id: i64,
    /// `None` unless counterparty and purpose are shared.
    pub name: Option<String>,
    /// `None`: the rule only adds tags.
    pub category_id: Option<i64>,
    /// `any`, `counterparty`, `purpose`, `booking_text`, `counterparty_iban`.
    pub field: &'static str,
    /// `keyword`, `regex`, `expression`.
    pub match_kind: &'static str,
    /// `None` unless the fields the rule reads are shared.
    pub pattern: Option<String>,
    pub case_sensitive: bool,
    pub min_amount_cents: Option<i64>,
    pub max_amount_cents: Option<i64>,
    /// Shared accounts the rule is limited to; empty = no limit (all accounts).
    pub account_ids: Vec<i64>,
    /// Lower = evaluated first.
    pub priority: i32,
    pub enabled: bool,
    /// Bookings on shared accounts this rule categorised.
    pub match_count: u32,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiRuleCreated {
    pub id: i64,
    /// Bookings that got the category or a tag (`apply: uncategorized` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_transactions: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct CreateRuleParams {
    name: String,
    /// `null` (or missing): the rule only adds `tags`.
    category_id: Option<i64>,
    /// Default `any`.
    field: Option<String>,
    /// Default `keyword`.
    match_kind: Option<String>,
    pattern: String,
    case_sensitive: bool,
    min_amount_cents: Option<i64>,
    max_amount_cents: Option<i64>,
    /// Required: shared accounts only.
    account_ids: Vec<i64>,
    /// Names of existing tags.
    tags: Vec<String>,
    /// `none` (default) or `uncategorized`.
    apply: Option<String>,
}

fn field_str(field: RuleField) -> &'static str {
    match field {
        RuleField::Any => "any",
        RuleField::Counterparty => "counterparty",
        RuleField::Purpose => "purpose",
        RuleField::BookingText => "booking_text",
        RuleField::CounterpartyIban => "counterparty_iban",
    }
}

fn kind_str(kind: MatchKind) -> &'static str {
    match kind {
        MatchKind::Keyword => "keyword",
        MatchKind::Regex => "regex",
        MatchKind::Expression => "expression",
        MatchKind::CounterBooking => "counter_booking",
    }
}

/// Whether every field the rule matches on is shared. A search expression can
/// name any field (also IBANs and notes), so it needs all of them, like `search`.
fn reads_shared_fields(scope: &ShareScope, field: RuleField, kind: MatchKind) -> bool {
    if kind == MatchKind::Expression {
        return scope.share_counterparty
            && scope.share_purpose
            && scope.share_account_numbers
            && scope.share_notes;
    }
    match field {
        RuleField::Any => scope.share_counterparty && scope.share_purpose,
        RuleField::Counterparty => scope.share_counterparty,
        RuleField::Purpose | RuleField::BookingText => scope.share_purpose,
        RuleField::CounterpartyIban => scope.share_account_numbers,
    }
}

/// Whether no word of a keyword pattern can match inside a masked number (see the
/// module comment): no numeric character of any script (also `²`, `Ⅷ`, `½`), and
/// a letter in every word.
fn spares_masked_numbers(pattern: &str) -> bool {
    !pattern.chars().any(char::is_numeric)
        && crate::rules::keyword_words(pattern).all(|w| w.chars().any(char::is_alphabetic))
}

/// Live tags as (id, name).
pub(super) fn live_tags(db: &rusqlite::Connection) -> ApiResult<Vec<(i64, String)>> {
    let mut stmt = db
        .prepare("SELECT id, name FROM tags WHERE deleted_ms IS NULL")
        .map_err(CoreError::from)?;
    let tags = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(CoreError::from)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(CoreError::from)?;
    Ok(tags)
}

/// Bookings per rule on the `shared` accounts.
fn shared_match_counts(db: &rusqlite::Connection, shared: &[i64]) -> ApiResult<HashMap<i64, u32>> {
    if shared.is_empty() {
        return Ok(HashMap::new()); // `IN ()` is not valid SQL
    }
    let ph = vec!["?"; shared.len()].join(",");
    let mut stmt = db
        .prepare(&format!(
            "SELECT rule_id, count(*) FROM transactions
              WHERE deleted_ms IS NULL AND rule_id IS NOT NULL AND account_id IN ({ph})
              GROUP BY rule_id"
        ))
        .map_err(CoreError::from)?;
    let counts = stmt
        .query_map(params_from_iter(shared), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as u32))
        })
        .map_err(CoreError::from)?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(CoreError::from)?;
    Ok(counts)
}

fn parse_field(s: Option<&str>) -> ApiResult<RuleField> {
    Ok(match s.unwrap_or("any") {
        "any" => RuleField::Any,
        "counterparty" => RuleField::Counterparty,
        "purpose" => RuleField::Purpose,
        "booking_text" => RuleField::BookingText,
        "counterparty_iban" => RuleField::CounterpartyIban,
        other => return Err(ApiError::invalid(format!("unknown field: {other}"))),
    })
}

fn parse_kind(s: Option<&str>) -> ApiResult<MatchKind> {
    Ok(match s.unwrap_or("keyword") {
        "keyword" => MatchKind::Keyword,
        "regex" => MatchKind::Regex,
        "expression" => MatchKind::Expression,
        other => return Err(ApiError::invalid(format!("unknown match_kind: {other}"))),
    })
}

/// Trimmed, not empty, at most `max` characters.
fn check_text(text: &str, name: &str, max: usize) -> ApiResult<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::invalid(format!("{name} must not be empty")));
    }
    if text.chars().count() > max {
        return Err(ApiError::invalid(format!(
            "{name} is longer than {max} characters"
        )));
    }
    Ok(text.to_string())
}

impl Vault {
    /// The rules that can touch a shared account, in evaluation order.
    pub(super) fn api_rules(&self, scope: &ShareScope) -> ApiResult<Vec<ApiRule>> {
        let db = self.db()?;
        let shared = shared_account_ids(&db, scope)?;
        if shared.is_empty() {
            // else every rule without an account limit would show
            return Ok(Vec::new());
        }
        let counts = shared_match_counts(&db, &shared)?;
        let tags: HashMap<i64, String> = live_tags(&db)?.into_iter().collect();
        let names = scope.share_counterparty && scope.share_purpose;
        Ok(Vault::load_rules(&db)?
            .into_iter()
            .filter_map(|r| {
                let account_ids: Vec<i64> = r
                    .account_ids
                    .iter()
                    .copied()
                    .filter(|id| shared.contains(id))
                    .collect();
                if !r.account_ids.is_empty() && account_ids.is_empty() {
                    return None; // only on accounts that are not shared
                }
                let pattern_shared = reads_shared_fields(scope, r.field, r.match_kind);
                Some(ApiRule {
                    id: r.id,
                    name: shared_text(scope, names, &r.name),
                    category_id: (r.category_id != 0).then_some(r.category_id),
                    field: field_str(r.field),
                    match_kind: kind_str(r.match_kind),
                    pattern: shared_text(scope, pattern_shared, &r.pattern),
                    case_sensitive: r.case_sensitive,
                    min_amount_cents: r.min_amount_cents,
                    max_amount_cents: r.max_amount_cents,
                    account_ids,
                    priority: r.priority,
                    enabled: r.enabled,
                    match_count: counts.get(&r.id).copied().unwrap_or(0),
                    tags: r
                        .tag_ids
                        .iter()
                        .filter_map(|id| tags.get(id).cloned())
                        .collect(),
                })
            })
            .collect())
    }

    /// Adds a rule limited to shared accounts; with `apply: uncategorized` it also
    /// categorises (and tags) the matching bookings that have no category yet.
    pub(super) fn api_create_rule(
        &self,
        scope: &ShareScope,
        p: CreateRuleParams,
    ) -> ApiResult<ApiRuleCreated> {
        let name = check_text(&p.name, "name", MAX_NAME)?;
        let pattern = check_text(&p.pattern, "pattern", MAX_PATTERN)?;
        let field = parse_field(p.field.as_deref())?;
        let match_kind = parse_kind(p.match_kind.as_deref())?;
        let only_uncategorized = match p.apply.as_deref().unwrap_or("none") {
            "none" => false,
            "uncategorized" => true,
            other => return Err(ApiError::invalid(format!("unknown apply: {other}"))),
        };
        if let (Some(min), Some(max)) = (p.min_amount_cents, p.max_amount_cents)
            && min > max
        {
            return Err(ApiError::invalid(
                "min_amount_cents is above max_amount_cents",
            ));
        }
        if !scope.share_account_numbers
            && !(match_kind == MatchKind::Keyword
                && field != RuleField::CounterpartyIban
                && spares_masked_numbers(&pattern))
        {
            return Err(ApiError::new(
                ApiErrorCode::NotShared,
                "without account numbers shared, only keyword rules on any, counterparty, \
                 purpose or booking_text can be created, with no digit in the pattern and a \
                 letter in every keyword: a rule matches the texts with the numbers that are \
                 masked otherwise",
            ));
        }
        if !reads_shared_fields(scope, field, match_kind) {
            return Err(ApiError::new(
                ApiErrorCode::NotShared,
                "the rule would read fields that are not shared",
            ));
        }
        let mut seen = HashSet::new();
        let account_ids: Vec<i64> = p
            .account_ids
            .into_iter()
            .filter(|id| seen.insert(*id))
            .collect();
        if account_ids.is_empty() {
            return Err(ApiError::invalid(
                "account_ids must name at least one shared account",
            ));
        }
        // The lookups and the priority under one lock; `save_rule` takes it again.
        let (tag_ids, priority) = {
            let db = self.db()?;
            let shared = shared_account_ids(&db, scope)?;
            if let Some(id) = account_ids.iter().find(|id| !shared.contains(id)) {
                return Err(ApiError::new(
                    ApiErrorCode::NotShared,
                    format!("account {id} is not shared"),
                ));
            }
            if let Some(id) = p.category_id
                && !Vault::category_paths(&db)?.contains_key(&id)
            {
                return Err(ApiError::invalid(format!("unknown category: {id}")));
            }
            let tags = live_tags(&db)?;
            let mut tag_ids = Vec::new();
            for wanted in &p.tags {
                let folded = crate::tags::fold(wanted);
                let (id, _) = tags
                    .iter()
                    .find(|(_, name)| crate::tags::fold(name) == folded)
                    .ok_or_else(|| {
                        ApiError::invalid(format!("unknown tag: {:?}", wanted.trim()))
                    })?;
                if !tag_ids.contains(id) {
                    tag_ids.push(*id);
                }
            }
            // after every rule of the user's: it never takes precedence over theirs
            let last = Vault::load_rules(&db)?.iter().map(|r| r.priority).max();
            (tag_ids, last.map_or(0, |p| p.saturating_add(1)))
        };
        let rule = Rule {
            id: 0,
            name,
            category_id: p.category_id.unwrap_or(0),
            field,
            match_kind,
            pattern,
            case_sensitive: p.case_sensitive,
            min_amount_cents: p.min_amount_cents,
            max_amount_cents: p.max_amount_cents,
            account_ids,
            priority,
            enabled: true,
            match_count: 0,
            tag_ids,
        };
        // An invalid pattern or a rule without category and tags is the caller's
        // mistake; the core's message names only what the request sent.
        let id = self.save_rule(rule).map_err(|e| match e {
            CoreError::InvalidInput { message } => ApiError::invalid(message),
            other => ApiError::from(other),
        })?;
        let changed_transactions = if only_uncategorized {
            // The rule is stored: say so, so that a retry does not add a second one.
            Some(self.apply_rule(id, true).map_err(|_| {
                ApiError::new(
                    ApiErrorCode::Internal,
                    format!("rule {id} was created, but applying it failed"),
                )
            })?)
        } else {
            None
        };
        Ok(ApiRuleCreated {
            id,
            changed_transactions,
        })
    }
}

#[cfg(test)]
mod tests;
