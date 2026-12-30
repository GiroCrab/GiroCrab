//! Category and tag edits through the local API (`set_category`, `set_tags`),
//! only while the user allows them (`ShareScope::allow_edits`).
//!
//! - Only bookings on shared accounts; any other id (unknown, deleted, on an
//!   unshared account) reads `not_found`, so the answer never tells which
//!   bookings exist elsewhere.
//! - A category set here counts as the user's own (`manual`, like a click in
//!   the app): rules no longer change it. A category the user set by hand is
//!   kept unless the request says `overwrite_manual`; one a rule set is
//!   replaced. Split bookings keep their parts' categories.
//! - Tags are added by name (created when missing) and removed by name. Split
//!   bookings keep their parts' tags (#2773), like their categories.
//! - Every edit of a request runs in one transaction and stamps the booking
//!   like the app does, so the iCloud merge carries it to other devices.

use std::collections::{HashMap, HashSet};

use rusqlite::{OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Deserializer, Serialize};

use super::{
    ApiError, ApiErrorCode, ApiResult, ApiTransaction, MAX_PAGE, ShareScope, api_transaction,
    shared_account_ids, shared_text,
};
use crate::error::CoreError;
use crate::models::TransactionSplitInput;
use crate::vault::Vault;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiTag {
    pub id: i64,
    pub name: String,
    /// Live bookings with this tag (all accounts).
    pub booking_count: u32,
}

/// The outcome for one requested booking.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiEditResult {
    pub id: i64,
    /// `changed`, `unchanged`, `skipped_manual` (category set by the user, see
    /// `overwrite_manual`), `split` (category or tags belong to the parts) or
    /// `not_found`.
    pub status: &'static str,
    /// Category and its source before the request (`set_category` only, not
    /// for `not_found`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_category_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_source: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiCategoryEdit {
    pub category_id: Option<i64>,
    pub category_path: String,
    pub results: Vec<ApiEditResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiTagEdit {
    /// Tags that did not exist and were created for `add`.
    pub created_tags: Vec<String>,
    pub results: Vec<ApiEditResult>,
}

impl ApiCategoryEdit {
    pub(super) fn changed_any(&self) -> bool {
        self.results.iter().any(|r| r.status == "changed")
    }
}

impl ApiTagEdit {
    pub(super) fn changed_any(&self) -> bool {
        !self.created_tags.is_empty() || self.results.iter().any(|r| r.status == "changed")
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct SetCategoryParams {
    transaction_ids: Vec<i64>,
    /// `null` (or missing) removes the category.
    category_id: Option<i64>,
    /// Also replace categories the user set by hand.
    overwrite_manual: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct SetTagsParams {
    transaction_ids: Vec<i64>,
    /// Tag names to add; a missing tag is created.
    add: Vec<String>,
    /// Tag names to remove; unknown names are ignored.
    remove: Vec<String>,
}

/// Longest note on a split part a client may send (characters).
const MAX_PART_NOTE: usize = 2000;

/// Distinguishes a missing field (`None`) from an explicit `null` (`Some(None)`)
/// or value (`Some(Some(v))`).
fn deserialize_tri_state<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Some(Option::<T>::deserialize(de)?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitPartParam {
    /// Existing part to retain (`parts[].uuid`); omit or `null` for a new part.
    #[serde(default)]
    uuid: Option<String>,
    amount_cents: i64,
    /// Omitted = inherit the booking's category before splitting; `null` = uncategorized.
    #[serde(default, deserialize_with = "deserialize_tri_state")]
    category_id: Option<Option<i64>>,
    /// Omitted = preserve the existing note on a retained `uuid` (empty on a new part);
    /// `null` or `""` clears it; a string replaces it (echoing back the masked form of a
    /// retained part's note preserves the unmasked stored note).
    #[serde(default, deserialize_with = "deserialize_tri_state")]
    note: Option<Option<String>>,
    /// Omit to keep/inherit tags. An explicit array replaces them, including [].
    #[serde(default, deserialize_with = "deserialize_tri_state")]
    tags: Option<Option<Vec<String>>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SetSplitsParams {
    #[serde(default)]
    transaction_id: Option<i64>,
    #[serde(default)]
    parts: Option<Vec<SplitPartParam>>,
    /// `split_state` of the booking as the client read it; omitted for a booking without parts.
    #[serde(default)]
    expected_split_state: Option<String>,
    /// Also replace a whole-booking category the user set by hand (`category_source == "manual"`).
    #[serde(default)]
    overwrite_manual: bool,
}

/// What an edit needs to know about a booking on a shared account.
struct Target {
    category_id: Option<i64>,
    source: &'static str,
    split: bool,
}

/// 1 to `MAX_PAGE` ids, each once, in request order.
fn check_ids(ids: Vec<i64>) -> ApiResult<Vec<i64>> {
    if ids.is_empty() {
        return Err(ApiError::invalid("transaction_ids must not be empty"));
    }
    if ids.len() > MAX_PAGE as usize {
        return Err(ApiError::invalid(format!(
            "at most {MAX_PAGE} transaction_ids per request"
        )));
    }
    let mut seen = HashSet::new();
    Ok(ids.into_iter().filter(|id| seen.insert(*id)).collect())
}

/// Live bookings among `ids` on the shared accounts.
fn targets(
    db: &rusqlite::Connection,
    scope: &ShareScope,
    ids: &[i64],
) -> ApiResult<HashMap<i64, Target>> {
    let shared: HashSet<i64> = shared_account_ids(db, scope)?.into_iter().collect();
    let ph = vec!["?"; ids.len()].join(",");
    let mut stmt = db
        .prepare(&format!(
            "SELECT t.id, t.account_id, t.category_id, t.category_source,
                    EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
               FROM transactions t
              WHERE t.deleted_ms IS NULL AND t.id IN ({ph})"
        ))
        .map_err(CoreError::from)?;
    let rows = stmt
        .query_map(params_from_iter(ids), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, bool>(4)?,
            ))
        })
        .map_err(CoreError::from)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(CoreError::from)?;
    Ok(rows
        .into_iter()
        .filter(|(_, account, ..)| shared.contains(account))
        .map(|(id, _, category_id, source, split)| {
            let source = match source.as_str() {
                "manual" => "manual",
                "rule" => "rule",
                _ => "none",
            };
            (
                id,
                Target {
                    category_id,
                    source,
                    split,
                },
            )
        })
        .collect())
}

fn not_found(id: i64) -> ApiEditResult {
    ApiEditResult {
        id,
        status: "not_found",
        previous_category_id: None,
        previous_source: None,
    }
}

impl Vault {
    /// All live tags, in list order. Tag names are shared whole, like category
    /// names (labels, no account data); `booking_count` counts only live
    /// bookings on shared accounts, so it never reveals activity elsewhere.
    pub(super) fn api_tags(&self, scope: &ShareScope) -> ApiResult<Vec<ApiTag>> {
        let db = self.db()?;
        let shared = shared_account_ids(&db, scope)?;
        let ph = vec!["?"; shared.len()].join(",");
        // No shared account: every count is 0 (`IN ()` is not valid SQL).
        let in_shared = if shared.is_empty() {
            "0".to_string()
        } else {
            format!("t.account_id IN ({ph})")
        };
        let mut stmt = db
            .prepare(&format!(
                "SELECT g.id, g.name,
                        (SELECT count(DISTINCT x.transaction_id) FROM transaction_tags x
                           JOIN transactions t ON t.id = x.transaction_id
                          WHERE x.tag_id = g.id AND t.deleted_ms IS NULL AND {in_shared})
                   FROM tags g
                  WHERE g.deleted_ms IS NULL
                  ORDER BY g.sort_order, g.name COLLATE NOCASE, g.id"
            ))
            .map_err(CoreError::from)?;
        let tags = stmt
            .query_map(params_from_iter(&shared), |r| {
                Ok(ApiTag {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    booking_count: r.get::<_, i64>(2)? as u32,
                })
            })
            .map_err(CoreError::from)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(CoreError::from)?;
        Ok(tags)
    }

    pub(super) fn api_set_category(
        &self,
        scope: &ShareScope,
        p: SetCategoryParams,
    ) -> ApiResult<ApiCategoryEdit> {
        let ids = check_ids(p.transaction_ids)?;
        let db = self.db()?;
        let paths = Vault::category_paths(&db)?;
        let category_path = match p.category_id {
            None => String::new(),
            Some(id) => paths
                .get(&id)
                .map(|(_, path, _, _)| path.clone())
                .ok_or_else(|| ApiError::invalid(format!("unknown category: {id}")))?,
        };
        let targets = targets(&db, scope, &ids)?;
        let tx = db.unchecked_transaction().map_err(CoreError::from)?;
        let mut update = tx
            .prepare(
                "UPDATE transactions SET category_id = ?1, rule_id = NULL,
                        category_source = CASE WHEN ?1 IS NULL THEN 'none' ELSE 'manual' END,
                        category_ms = next_version_stamp(category_ms)
                  WHERE id = ?2",
            )
            .map_err(CoreError::from)?;
        let mut results = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(t) = targets.get(&id) else {
                results.push(not_found(id));
                continue;
            };
            let status = if t.split {
                "split"
            } else if t.category_id == p.category_id && t.source != "rule" {
                // Same category set by hand (or none at all): nothing to write. The
                // same category from a rule is taken over as the user's own below,
                // so a later rule run no longer changes it.
                "unchanged"
            } else if t.source == "manual" && !p.overwrite_manual {
                "skipped_manual"
            } else {
                update
                    .execute(params![p.category_id, id])
                    .map_err(CoreError::from)?;
                "changed"
            };
            results.push(ApiEditResult {
                id,
                status,
                previous_category_id: t.category_id,
                previous_source: Some(t.source),
            });
        }
        drop(update);
        tx.commit().map_err(CoreError::from)?;
        Ok(ApiCategoryEdit {
            category_id: p.category_id,
            category_path,
            results,
        })
    }

    pub(super) fn api_set_tags(
        &self,
        scope: &ShareScope,
        p: SetTagsParams,
    ) -> ApiResult<ApiTagEdit> {
        let ids = check_ids(p.transaction_ids)?;
        if p.add.is_empty() && p.remove.is_empty() {
            return Err(ApiError::invalid("add or remove must name a tag"));
        }
        // The same tag in both lists has no clear outcome (and would not repeat
        // as `unchanged`): refuse it.
        let removing: HashSet<String> = p.remove.iter().map(|n| crate::tags::fold(n)).collect();
        if let Some(both) = p
            .add
            .iter()
            .find(|n| removing.contains(&crate::tags::fold(n)))
        {
            return Err(ApiError::invalid(format!(
                "tag {:?} is both in add and remove",
                both.trim()
            )));
        }
        let db = self.db()?;
        let targets = targets(&db, scope, &ids)?;
        // a split booking's tags belong to its parts (#2773)
        let live: Vec<i64> = ids
            .iter()
            .copied()
            .filter(|id| targets.get(id).is_some_and(|t| !t.split))
            .collect();
        let tx = db.unchecked_transaction().map_err(CoreError::from)?;
        // A bad name (empty, too long) is the caller's mistake, not an internal error.
        let (created_tags, changed) = crate::tags::edit_tags_by_name(&tx, &live, &p.add, &p.remove)
            .map_err(|e| match e {
                CoreError::InvalidInput { message } => ApiError::invalid(message),
                other => ApiError::from(other),
            })?;
        tx.commit().map_err(CoreError::from)?;
        let results = ids
            .into_iter()
            .map(|id| {
                let Some(target) = targets.get(&id) else {
                    return not_found(id);
                };
                ApiEditResult {
                    id,
                    status: if target.split {
                        "split"
                    } else if changed.contains(&id) {
                        "changed"
                    } else {
                        "unchanged"
                    },
                    previous_category_id: None,
                    previous_source: None,
                }
            })
            .collect();
        Ok(ApiTagEdit {
            created_tags,
            results,
        })
    }

    /// Replaces the split parts of one booking on a shared account (#2770), or removes the
    /// split when `parts` is empty. Returns the updated booking in `transactions` format and
    /// whether the booking changed.
    pub(super) fn api_set_splits(
        &self,
        scope: &ShareScope,
        p: SetSplitsParams,
    ) -> ApiResult<(ApiTransaction, bool)> {
        let transaction_id = p
            .transaction_id
            .ok_or_else(|| ApiError::invalid("transaction_id is required"))?;
        let parts = p
            .parts
            .ok_or_else(|| ApiError::invalid("parts is required"))?;
        let mut db = self.db()?;
        let shared = shared_account_ids(&db, scope)?;
        let row: Option<(i64, Option<i64>, String, bool)> = db
            .query_row(
                "SELECT t.account_id, t.category_id, t.category_source,
                        EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = t.id)
                   FROM transactions t
                  WHERE t.deleted_ms IS NULL AND t.id = ?1",
                [transaction_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(CoreError::from)?;
        let Some((_, booking_category_id, category_source, was_split)) =
            row.filter(|(account_id, ..)| shared.contains(account_id))
        else {
            return Err(ApiError::new(
                ApiErrorCode::NotShared,
                format!("transaction {transaction_id} is not shared"),
            ));
        };
        // The edit replaces every part, so a client that has not seen the current split would
        // discard parts, notes, tags or links nobody asked it to (#4049).
        let current = crate::planning::split_state::of(&db, transaction_id)?;
        if p.expected_split_state.unwrap_or_default() != current {
            return Err(ApiError::new(
                ApiErrorCode::Conflict,
                "the split is not the one this edit is based on; read the booking again and pass its split_state as expected_split_state",
            ));
        }
        if !was_split && !parts.is_empty() && category_source == "manual" && !p.overwrite_manual {
            return Err(ApiError::invalid(
                "booking has a manually set category; pass overwrite_manual: true to replace it with a split",
            ));
        }
        // Existing part notes keyed by uuid so retained parts preserve withheld or masked notes.
        let existing_notes: HashMap<String, String> = if was_split {
            let mut stmt = db
                .prepare("SELECT uuid, note FROM transaction_splits WHERE transaction_id = ?1")
                .map_err(CoreError::from)?;
            stmt.query_map([transaction_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(CoreError::from)?
            .collect::<Result<HashMap<_, _>, _>>()
            .map_err(CoreError::from)?
        } else {
            HashMap::new()
        };
        let inherited_category = if was_split { None } else { booking_category_id };
        let mut overrides = Vec::new();
        if parts.iter().any(|part| part.tags.is_some()) {
            super::MethodAccess::Write(super::WriteArea::CategoriesAndTags).check(scope)?;
            let mut live = HashMap::new();
            for (id, name) in super::rules::live_tags(&db)? {
                live.entry(crate::tags::fold(&name))
                    .and_modify(|id| *id = None)
                    .or_insert(Some(id));
            }
            for (position, part) in parts.iter().enumerate() {
                let Some(names) = &part.tags else { continue };
                let names = names
                    .as_ref()
                    .ok_or_else(|| ApiError::invalid("tags must be an array"))?;
                let ids = names
                    .iter()
                    .map(|name| {
                        live.get(&crate::tags::fold(name))
                            .copied()
                            .flatten()
                            .ok_or_else(|| ApiError::invalid("unknown or ambiguous tag"))
                    })
                    .collect::<ApiResult<Vec<_>>>()?;
                overrides.push((position, ids));
            }
        }
        let mut splits = Vec::with_capacity(parts.len());
        for part in parts {
            let existing = part.uuid.as_deref().and_then(|u| existing_notes.get(u));
            let note = match part.note {
                // Omitted: keep the stored note on a retained part (never wipe a withheld note).
                None => existing.cloned().unwrap_or_default(),
                // Explicit `null`: clear.
                Some(None) => String::new(),
                // Explicit string: if the client echoed back the masked form of a retained part's
                // note, keep the unmasked stored note instead of storing `[IBAN]` / `[number]`.
                Some(Some(s)) => {
                    if let Some(orig) = existing
                        && !scope.share_account_numbers
                        && shared_text(scope, scope.share_notes, orig).as_deref()
                            == Some(s.as_str())
                    {
                        orig.clone()
                    } else {
                        if s.trim().chars().count() > MAX_PART_NOTE {
                            return Err(ApiError::invalid(format!(
                                "part note must be at most {MAX_PART_NOTE} characters"
                            )));
                        }
                        s
                    }
                }
            };
            splits.push(TransactionSplitInput {
                uuid: part.uuid,
                category_id: match part.category_id {
                    None => inherited_category,
                    Some(cat) => cat,
                },
                amount_cents: part.amount_cents,
                note,
            });
        }
        let changed = was_split || !splits.is_empty();
        if changed {
            crate::planning::set_transaction_splits_on(&mut db, transaction_id, &splits, overrides)
                .map_err(|e| match e {
                    CoreError::InvalidInput { message } => ApiError::invalid(message),
                    CoreError::NotFound { what } => ApiError::invalid(format!("unknown {what}")),
                    other => ApiError::from(other),
                })?;
            // Every save gives a new `split_state`, also one that changes nothing: an unchanged
            // state would confirm a guessed note that is not shared.
            db.execute(
                "UPDATE transactions SET splits_ms = next_version_stamp(splits_ms) WHERE id = ?1",
                [transaction_id],
            )
            .map_err(CoreError::from)?;
        }
        let booking = self
            .booking_by_id_visible(&db, transaction_id, &shared)?
            .ok_or_else(|| ApiError::new(ApiErrorCode::Internal, "internal error"))?;
        let flows = self.entry_flows(&db, std::slice::from_ref(&booking), Some(&shared))?;
        let state =
            crate::planning::split_state::load(&db, &[transaction_id])?.remove(&transaction_id);
        Ok((
            api_transaction(scope, &booking, flows.get(&booking.id), state),
            changed,
        ))
    }
}

#[cfg(test)]
mod tests;
