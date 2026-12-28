//! The user's account groups through the local API: `account_groups` reads the tree
//! of the "Nach Gruppe" sidebar view (`user_groups.rs`).
//!
//! - A group is listed when it holds a shared account, itself or in a subgroup.
//!   Empty groups are not: one that showed up when its last unshared account was
//!   deleted would tell of that account.
//! - `account_ids` name the shared accounts only, in sidebar order; nothing counts or
//!   names the others. `position` counts the listed groups of one parent, so the
//!   stored sort numbers do not show how many hidden groups lie in between.
//! - A name is the user's text and can carry an account number: masked like account
//!   names.
//! - The sections by account kind ("Nach Kontoart") are fixed, not the user's, and
//!   not served: `accounts` gives each account's `kind`.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::{ApiResult, ShareScope, shared_account_ids, shared_text};
use crate::models::UserGroup;
use crate::vault::Vault;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiAccountGroup {
    /// Stable for the life of the group, the same on every device.
    pub id: String,
    /// `None` = top level.
    pub parent_id: Option<String>,
    pub name: String,
    pub depth: u32,
    /// Place among the listed groups of the same parent, from 0.
    pub position: u32,
    /// Symbol name as the app stores it (SF Symbols).
    pub symbol: String,
    /// `#RRGGBB`; `None` = none chosen.
    pub color: Option<String>,
    /// The group's own shared accounts (not those of its subgroups), in sidebar order.
    pub account_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiAccountGroups {
    /// A flattened tree: a group's subgroups follow it directly.
    pub groups: Vec<ApiAccountGroup>,
    /// Shared accounts in no group ("Ohne Gruppe"), in sidebar order.
    pub ungrouped_account_ids: Vec<i64>,
}

/// What a key sees of `all` (`list_user_groups`: parents before their subgroups).
fn listed(scope: &ShareScope, shared: &HashSet<i64>, all: &[UserGroup]) -> ApiAccountGroups {
    let index: HashMap<&str, usize> = all
        .iter()
        .enumerate()
        .map(|(i, g)| (g.uuid.as_str(), i))
        .collect();
    let parent = |g: &UserGroup| g.parent_uuid.as_deref().and_then(|p| index.get(p)).copied();
    // per group with its subgroups: holds a shared account
    let mut visible: Vec<bool> = all
        .iter()
        .map(|g| g.accounts.iter().any(|a| shared.contains(&a.id)))
        .collect();
    for i in (0..all.len()).rev() {
        if let Some(p) = parent(&all[i]) {
            visible[p] |= visible[i];
        }
    }
    let mut next: HashMap<Option<&str>, u32> = HashMap::new();
    let mut out = ApiAccountGroups {
        groups: Vec::new(),
        ungrouped_account_ids: Vec::new(),
    };
    for (i, g) in all.iter().enumerate() {
        let account_ids: Vec<i64> = g
            .accounts
            .iter()
            .map(|a| a.id)
            .filter(|id| shared.contains(id))
            .collect();
        if g.is_ungrouped {
            out.ungrouped_account_ids = account_ids;
            continue;
        }
        if !visible[i] {
            continue;
        }
        let position = next.entry(g.parent_uuid.as_deref()).or_insert(0);
        out.groups.push(ApiAccountGroup {
            id: g.uuid.clone(),
            parent_id: g.parent_uuid.clone(),
            name: shared_text(scope, true, &g.name).unwrap_or_default(),
            depth: g.depth,
            position: *position,
            symbol: g.sf_symbol.clone(),
            color: Some(g.color_hex.clone()).filter(|c| !c.is_empty()),
            account_ids,
        });
        *position += 1;
    }
    out
}

impl Vault {
    /// The user's groups as far as the shared accounts show them.
    pub(super) fn api_account_groups(&self, scope: &ShareScope) -> ApiResult<ApiAccountGroups> {
        // the guard goes before `list_user_groups` takes the vault lock itself
        let shared: HashSet<i64> = shared_account_ids(&*self.db()?, scope)?
            .into_iter()
            .collect();
        Ok(listed(scope, &shared, &self.list_user_groups()?))
    }
}

#[cfg(test)]
mod tests;
