//! Local interface for external analysis tools (GitHub #136).
//!
//! A versioned JSON request/response layer over the open vault: accounts,
//! categories, bookings (keyset-paged) and period summaries. The app serves it
//! over a local socket or Windows pipe while the vault is unlocked ([`server`]); every external
//! request carries the access token the user created in the app.
//!
//! - Opt-in: off until the user stores an enabled [`ShareScope`]; the scope is
//!   read on every request, so revoking takes effect at once.
//! - Read-only unless the user also allows edits (`ShareScope::allow_edits`, off by
//!   default). Then a client may set the category and the tags of bookings on
//!   shared accounts ([`edit`]). With its own switch (`ShareScope::allow_rule_edits`)
//!   a client may add rules limited to shared accounts ([`rules`]). Nothing else is
//!   ever written: no amounts, texts, accounts, other rules, connection logins,
//!   credentials, keys or documents
//!   (`accounts` uses `list_accounts`, which may refresh stale derived asset
//!   values, as on every app reload).
//! - A search finds only what the client may read: hidden fields and masked numbers
//!   are not searched.
//! - Only the accounts in the scope are visible, also through search, loan views
//!   and sums: a payment linked to an unshared loan reads as `transfer`. A
//!   booking to an unshared *own* account stays a `transfer` too (else savings
//!   would count as spending); that tells "to an own account", never which.
//! - IBANs / account numbers and notes are off by default; counterparty and
//!   purpose can be switched off. Categories (names, tree, a booking's category)
//!   and the coarse `flow` are always shared: without them the data says
//!   little, and both can reflect hidden fields (a rule on a counterparty, a
//!   salary IBAN).
//!
//! The wire types (`Api*`) are their own, versioned structs: internal models
//! change between releases, `v1` stays stable.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use regex::{Captures, Regex};
use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::CoreError;
use crate::merchants::FlowKind;
use crate::models::{
    Booking, BookingDirection, BookingFilter, CategoryRole, CategorySource, KpiSide, kpi_side,
};
use crate::vault::Vault;

/// Version of the request/response format; a breaking change bumps it.
pub const API_VERSION: u32 = 1;

/// Settings key of the stored scope (JSON, inside the encrypted vault).
const SCOPE_SETTING: &str = "local_api.scope";

const DEFAULT_PAGE: u32 = 100;
const MAX_PAGE: u32 = 500;
/// Most different words of a search over the shown texts: each is looked up in every booking.
const MAX_SEARCH_TERMS: usize = 50;
/// Longest `summary` range (three years).
const MAX_SUMMARY_DAYS: i64 = 3 * 366;

/// What the user shares. Accounts are an explicit allow list: an account added
/// later is not shared until the user selects it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct ShareScope {
    pub enabled: bool,
    pub account_ids: Vec<i64>,
    /// Own and counterparty IBANs and account numbers; off = also masked inside texts.
    pub share_account_numbers: bool,
    pub share_counterparty: bool,
    /// Purpose and booking text.
    pub share_purpose: bool,
    pub share_notes: bool,
    /// Clients may set the category and tags of bookings on shared accounts
    /// (`set_category`, `set_tags`). Off = strictly read-only.
    pub allow_edits: bool,
    /// Clients may replace or remove splits of bookings on shared accounts
    /// (`set_splits`, #2770, #2886). Off by default.
    #[uniffi(default)]
    pub allow_split_edits: bool,
    /// Clients may add rules limited to shared accounts (`create_rule`, #3101).
    #[uniffi(default)]
    pub allow_rule_edits: bool,
    /// SHA-256 (hex) of the access token; "" = none, socket requests are refused.
    /// Only `create_local_api_token` / `revoke_local_api_token` change it.
    pub token_sha256: String,
}

impl Default for ShareScope {
    fn default() -> Self {
        Self {
            enabled: false,
            account_ids: Vec::new(),
            share_account_numbers: false,
            share_counterparty: true,
            share_purpose: true,
            share_notes: false,
            allow_edits: false,
            allow_split_edits: false,
            allow_rule_edits: false,
            token_sha256: String::new(),
        }
    }
}

// MARK: - Wire types (v1)

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiInfo {
    pub api_version: u32,
    pub core_version: String,
    pub account_count: u32,
    pub shares_account_numbers: bool,
    pub shares_counterparty: bool,
    pub shares_purpose: bool,
    pub shares_notes: bool,
    /// `set_category` and `set_tags` are allowed.
    pub allows_edits: bool,
    /// `set_splits` is allowed (#2770, #2886).
    pub allows_split_edits: bool,
    /// `create_rule` is allowed.
    pub allows_rule_edits: bool,
    /// Newest successful bank sync of a shared account (Unix seconds), single-account
    /// fetches included (the same per-account value as `accounts`).
    pub last_sync_unix: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiAccount {
    pub id: i64,
    pub name: String,
    pub bank_name: String,
    /// `checking`, `savings`, `credit_card`, … (`AccountKind::as_str`).
    pub kind: String,
    pub currency: String,
    pub balance_cents: i64,
    pub balance_date: String,
    /// Card limit from the provider, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credit_limit_cents: Option<i64>,
    /// Remaining credit reported by the provider. No derived fallback.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_credit_cents: Option<i64>,
    pub archived: bool,
    /// Takes bookings entered by hand, as in the app (`list_offline_account_ids`, #2771). Not every
    /// account without a bank connection does: assets, wallets and loans not created as offline accounts do not. Also
    /// `true` while `archived`, when the apps offer no new booking.
    pub offline: bool,
    /// Last successful sync of the account (Unix seconds): the later of its bank
    /// connection's sync and its own single-account fetch (#1716).
    pub last_sync_unix: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iban: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_number: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiCategory {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    /// Full path, segments joined with ` › `.
    pub path: String,
    pub depth: u32,
    /// The role set on the category (`consumption`, `income`, `salary`, `investment`,
    /// `loan`, `neutral`); `null` = it takes the role of the category above (ADR 0003).
    pub role: Option<&'static str>,
    /// The role that applies: `role`, else the nearest one above, else `consumption`.
    /// Not a `flow` value (bookings of a `neutral` category read `transfer`), and `flow`
    /// also follows merchant, account kind and booking text.
    pub effective_role: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiTransaction {
    /// Stable for the life of the booking.
    pub id: i64,
    pub account_id: i64,
    pub booking_date: String,
    pub value_date: String,
    /// Negative = outflow.
    pub amount_cents: i64,
    pub currency: String,
    pub category_id: Option<i64>,
    pub category_path: String,
    /// Who set the category: `none`, `rule` (an auto-categorisation rule, which
    /// may change it again) or `manual` (the user or `set_category`).
    pub category_source: String,
    /// Names of the booking's tags.
    pub tags: Vec<String>,
    /// Recognised merchant ("" = none).
    pub merchant: String,
    /// `consumption`, `income`, `investment`, `transfer`, `loan`; `split` for a
    /// split booking, whose parts each carry their own (#1662).
    pub flow: String,
    pub payment_method: String,
    /// Not booked yet: the bank can still change or drop it.
    pub pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counterparty: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counterparty_iban: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub booking_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// A split booking's parts in their order, all of them also under a category filter;
    /// missing for other bookings (#1662).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ApiPart>,
    /// What the split looks like now; opaque, only on split bookings. `set_splits` needs it as
    /// `expected_split_state` to change or remove the split (#4049).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_state: Option<String>,
}

/// One part of a split booking: it counts by its own category and flow (#1662).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiPart {
    /// Stable identifier of the part (pass back in `set_splits` to keep its identity, #2770).
    pub uuid: String,
    /// Negative = outflow; the parts add up to the booking's `amount_cents`.
    pub amount_cents: i64,
    pub category_id: Option<i64>,
    pub category_path: String,
    /// Like a booking's `flow`, never `split`.
    pub flow: String,
    /// Names of the part's own tags (#2773); the booking's `tags` are those of all parts.
    pub tags: Vec<String>,
    /// Part note (#2770): shared only with `share_notes`, omitted when empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiTransactionPage {
    pub transactions: Vec<ApiTransaction>,
    /// Pass as `cursor` for the next (older) page; `None` = last page.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiCurrencyTotals {
    pub currency: String,
    /// Same definition as the app's income / expense tiles (transfers between
    /// own accounts are neutral, refunds reduce the expenses), except that a
    /// payment to an unshared loan is neutral too.
    pub income_cents: i64,
    /// Positive amount of money spent.
    pub expense_cents: i64,
    pub booking_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiCategoryTotal {
    pub category_id: Option<i64>,
    pub category_path: String,
    pub currency: String,
    /// Net sum of every booking in the category, like the app's category list:
    /// transfers and loan payments included (unlike `totals`), split bookings
    /// with their parts.
    pub net_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiSummary {
    pub date_from: String,
    pub date_to: String,
    pub totals: Vec<ApiCurrencyTotals>,
    pub by_category: Vec<ApiCategoryTotal>,
}

// MARK: - Requests

#[derive(Debug, Deserialize)]
struct Request {
    #[serde(default)]
    v: Option<u32>,
    /// Required on the socket, ignored in process.
    #[serde(default)]
    token: Option<String>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TransactionParams {
    account_ids: Vec<i64>,
    date_from: Option<String>,
    date_to: Option<String>,
    category_id: Option<i64>,
    include_subcategories: Option<bool>,
    uncategorized_only: bool,
    /// `income`, `expense` or `all` (default).
    direction: Option<String>,
    search: Option<String>,
    cursor: Option<String>,
    limit: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SummaryParams {
    account_ids: Vec<i64>,
    date_from: String,
    date_to: String,
}

/// Every v1 local API method, parsed once so `access()` and dispatch stay exhaustive (#2886).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiMethod {
    Info,
    Accounts,
    Categories,
    Tags,
    Rules,
    AccountGroups,
    Transactions,
    Summary,
    SetCategory,
    SetTags,
    SetSplits,
    CreateRule,
}

/// Which `ShareScope::allow_*` write area a write method requires (#2886 Decision 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteArea {
    CategoriesAndTags,
    Splits,
    Rules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MethodAccess {
    Read,
    Write(WriteArea),
}

impl ApiMethod {
    #[cfg(test)]
    const ALL: &[Self] = &[
        Self::Info,
        Self::Accounts,
        Self::Categories,
        Self::Tags,
        Self::Rules,
        Self::AccountGroups,
        Self::Transactions,
        Self::Summary,
        Self::SetCategory,
        Self::SetTags,
        Self::SetSplits,
        Self::CreateRule,
    ];

    #[cfg(test)]
    fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Accounts => "accounts",
            Self::Categories => "categories",
            Self::Tags => "tags",
            Self::Rules => "rules",
            Self::AccountGroups => "account_groups",
            Self::Transactions => "transactions",
            Self::Summary => "summary",
            Self::SetCategory => "set_category",
            Self::SetTags => "set_tags",
            Self::SetSplits => "set_splits",
            Self::CreateRule => "create_rule",
        }
    }

    fn parse(name: &str) -> ApiResult<Self> {
        match name {
            "info" => Ok(Self::Info),
            "accounts" => Ok(Self::Accounts),
            "categories" => Ok(Self::Categories),
            "tags" => Ok(Self::Tags),
            "rules" => Ok(Self::Rules),
            "account_groups" => Ok(Self::AccountGroups),
            "transactions" => Ok(Self::Transactions),
            "summary" => Ok(Self::Summary),
            "set_category" => Ok(Self::SetCategory),
            "set_tags" => Ok(Self::SetTags),
            "set_splits" => Ok(Self::SetSplits),
            "create_rule" => Ok(Self::CreateRule),
            other => Err(ApiError::new(
                ApiErrorCode::UnknownMethod,
                format!("unknown method: {other}"),
            )),
        }
    }

    fn access(self) -> MethodAccess {
        match self {
            Self::Info
            | Self::Accounts
            | Self::Categories
            | Self::Tags
            | Self::Rules
            | Self::AccountGroups
            | Self::Transactions
            | Self::Summary => MethodAccess::Read,
            Self::SetCategory | Self::SetTags => MethodAccess::Write(WriteArea::CategoriesAndTags),
            Self::SetSplits => MethodAccess::Write(WriteArea::Splits),
            Self::CreateRule => MethodAccess::Write(WriteArea::Rules),
        }
    }
}

impl MethodAccess {
    fn check(self, scope: &ShareScope) -> ApiResult<()> {
        let Self::Write(area) = self else {
            return Ok(());
        };
        let (allowed, what) = match area {
            WriteArea::CategoriesAndTags => (scope.allow_edits, "changing categories and tags"),
            WriteArea::Splits => (scope.allow_split_edits, "changing splits"),
            WriteArea::Rules => (scope.allow_rule_edits, "creating rules"),
        };
        if !allowed {
            return Err(ApiError::new(
                ApiErrorCode::ReadOnly,
                format!("{what} is turned off in GiroCrab (Settings › Analysis)"),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
impl WriteArea {
    fn scope_field(self) -> &'static str {
        match self {
            Self::CategoriesAndTags => "allow_edits",
            Self::Splits => "allow_split_edits",
            Self::Rules => "allow_rule_edits",
        }
    }
}

/// Error codes of the response (`error.code`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiErrorCode {
    Disabled,
    /// Missing or wrong access token.
    Unauthorized,
    /// The vault is locked (socket only).
    Locked,
    /// All connections in use; try again later (socket only).
    Busy,
    UnsupportedVersion,
    UnknownMethod,
    InvalidParams,
    NotShared,
    /// The edit is based on an outdated state; nothing was changed.
    Conflict,
    /// A write method while the user has not allowed edits.
    ReadOnly,
    Internal,
}

impl ApiErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ApiErrorCode::Disabled => "disabled",
            ApiErrorCode::Unauthorized => "unauthorized",
            ApiErrorCode::Locked => "locked",
            ApiErrorCode::Busy => "busy",
            ApiErrorCode::UnsupportedVersion => "unsupported_version",
            ApiErrorCode::UnknownMethod => "unknown_method",
            ApiErrorCode::InvalidParams => "invalid_params",
            ApiErrorCode::NotShared => "not_shared",
            ApiErrorCode::Conflict => "conflict",
            ApiErrorCode::ReadOnly => "read_only",
            ApiErrorCode::Internal => "internal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub code: ApiErrorCode,
    pub message: String,
}

impl ApiError {
    fn new(code: ApiErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::new(ApiErrorCode::InvalidParams, message)
    }
}

impl From<CoreError> for ApiError {
    /// Vault errors stay inside the app: their text can name stored data.
    fn from(_: CoreError) -> Self {
        Self::new(ApiErrorCode::Internal, "internal error")
    }
}

type ApiResult<T> = Result<T, ApiError>;

/// The stored scope; default (disabled, nothing shared) when none or an
/// unreadable one is stored. Its accounts are the live ones only: a deleted
/// account is neither served nor reported as shared.
fn stored_scope(conn: &rusqlite::Connection) -> Result<ShareScope, CoreError> {
    let mut scope: ShareScope = Vault::setting_inner(conn, SCOPE_SETTING)?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    scope.account_ids = live_account_ids(conn, &scope.account_ids)?;
    Ok(scope)
}

/// `ids` without deleted or unknown accounts, in the accounts' sort order.
fn live_account_ids(conn: &rusqlite::Connection, ids: &[i64]) -> Result<Vec<i64>, CoreError> {
    let wanted: HashSet<i64> = ids.iter().copied().collect();
    let mut stmt =
        conn.prepare("SELECT id FROM accounts WHERE deleted_ms IS NULL ORDER BY sort_order, id")?;
    let live = stmt
        .query_map([], |r| r.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(live.into_iter().filter(|id| wanted.contains(id)).collect())
}

// MARK: - Vault

#[uniffi::export]
impl Vault {
    /// The stored scope; default (disabled, nothing shared) when none is stored.
    pub fn local_api_scope(&self) -> Result<ShareScope, CoreError> {
        let db = self.db()?;
        stored_scope(&db)
    }

    /// Stores what is shared. The token stays as stored (`token_sha256` of
    /// `scope` is ignored), so saving a toggle never restores access; but
    /// switching external access **off** revokes the token. Otherwise an old key
    /// (long forgotten, or passed on) would work again the moment the switch is
    /// turned back on. Turning it on again needs a new key.
    pub fn set_local_api_scope(&self, scope: ShareScope) -> Result<(), CoreError> {
        self.update_local_api_scope(|stored| {
            let switched_off = stored.enabled && !scope.enabled;
            let token = if switched_off {
                String::new()
            } else {
                std::mem::take(&mut stored.token_sha256)
            };
            *stored = ShareScope {
                token_sha256: token,
                ..scope
            }
        })
    }

    /// A new access token for external tools, shown once: only its hash is
    /// stored, and it replaces (revokes) the previous one.
    pub fn create_local_api_token(&self) -> Result<String, CoreError> {
        use rand::Rng;
        let mut raw = [0u8; 32];
        rand::rng().fill_bytes(&mut raw);
        let token = format!("gcapi_{}", hex::encode(raw));
        self.update_local_api_scope(|s| s.token_sha256 = token_hash(&token))?;
        Ok(token)
    }

    /// Revokes access: socket requests are refused until a new token exists.
    pub fn revoke_local_api_token(&self) -> Result<(), CoreError> {
        self.update_local_api_scope(|s| s.token_sha256.clear())
    }
}

impl Vault {
    /// Read, change and write the stored scope under one vault lock, so a
    /// settings save and a new token at the same moment cannot undo each other.
    fn update_local_api_scope(
        &self,
        change: impl FnOnce(&mut ShareScope),
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        let mut scope = stored_scope(&db)?;
        change(&mut scope);
        scope.account_ids = live_account_ids(&db, &scope.account_ids)?;
        let json = serde_json::to_string(&scope).map_err(|e| CoreError::invalid(e.to_string()))?;
        Vault::set_setting_inner(&db, SCOPE_SETTING, &json)
    }

    /// Answers one JSON request (`{"v":1,"method":"…","params":{…}}`) with
    /// `{"v":1,"result":…}` or `{"v":1,"error":{"code":"…","message":"…"}}`.
    /// In process, without a token (tests, the app itself).
    pub fn local_api_request(&self, request: &str) -> String {
        response(self.local_api_dispatch(request, false).map(|(v, _)| v))
    }

    /// External requests over a socket or pipe must carry the current token. The flag
    /// tells whether the request changed bookings (the app then reloads).
    #[cfg(any(unix, windows))]
    pub(crate) fn local_api_socket_request(&self, request: &str) -> (String, bool) {
        match self.local_api_dispatch(request, true) {
            Ok((value, changed)) => (response(Ok(value)), changed),
            Err(e) => (response(Err(e)), false),
        }
    }

    /// The result and whether bookings changed.
    fn local_api_dispatch(&self, request: &str, require_token: bool) -> ApiResult<(Value, bool)> {
        let req: Request = serde_json::from_str(request)
            .map_err(|e| ApiError::invalid(format!("malformed request: {e}")))?;
        if req.v.is_some_and(|v| v != API_VERSION) {
            return Err(ApiError::new(
                ApiErrorCode::UnsupportedVersion,
                format!("supported version: {API_VERSION}"),
            ));
        }
        let scope = self.local_api_scope()?;
        // Token first: without it, a socket client learns nothing, not even
        // whether access is switched on.
        if require_token {
            let given = req.token.as_deref().map(token_hash).unwrap_or_default();
            if scope.token_sha256.is_empty() || !same_bytes(&given, &scope.token_sha256) {
                return Err(ApiError::new(
                    ApiErrorCode::Unauthorized,
                    "missing or wrong access token",
                ));
            }
        }
        if !scope.enabled {
            return Err(ApiError::new(
                ApiErrorCode::Disabled,
                "external access is turned off in GiroCrab",
            ));
        }
        fn params<T: for<'de> Deserialize<'de> + Default>(v: Value) -> ApiResult<T> {
            if v.is_null() {
                return Ok(T::default());
            }
            serde_json::from_value(v).map_err(|e| ApiError::invalid(e.to_string()))
        }
        let method = ApiMethod::parse(&req.method)?;
        method.access().check(&scope)?;
        let value = match method {
            ApiMethod::Info => to_value(self.api_info(&scope)?),
            ApiMethod::Accounts => to_value(self.shared_accounts(&scope)?),
            ApiMethod::Categories => to_value(self.api_categories()?),
            ApiMethod::Tags => to_value(self.api_tags(&scope)?),
            ApiMethod::Rules => to_value(self.api_rules(&scope)?),
            ApiMethod::AccountGroups => to_value(self.api_account_groups(&scope)?),
            // a new rule changes the app's rule list even when it categorised nothing
            ApiMethod::CreateRule => {
                return Ok((
                    to_value(self.api_create_rule(&scope, params(req.params)?)?),
                    true,
                ));
            }
            ApiMethod::Transactions => {
                to_value(self.api_transactions(&scope, params(req.params)?)?)
            }
            ApiMethod::Summary => to_value(self.api_summary(&scope, params(req.params)?)?),
            ApiMethod::SetCategory => {
                let edit = self.api_set_category(&scope, params(req.params)?)?;
                let changed = edit.changed_any();
                return Ok((to_value(edit), changed));
            }
            ApiMethod::SetTags => {
                let edit = self.api_set_tags(&scope, params(req.params)?)?;
                let changed = edit.changed_any();
                return Ok((to_value(edit), changed));
            }
            ApiMethod::SetSplits => {
                let (tx, changed) = self.api_set_splits(&scope, params(req.params)?)?;
                return Ok((to_value(tx), changed));
            }
        };
        Ok((value, false))
    }

    /// Shared accounts that still exist, in sidebar order, with the balances the
    /// sidebar shows (`list_accounts` derives open card amounts and asset values).
    fn shared_accounts(&self, scope: &ShareScope) -> ApiResult<Vec<ApiAccount>> {
        let wanted: HashSet<i64> = scope.account_ids.iter().copied().collect();
        let last_sync: HashMap<i64, Option<i64>> = self
            .list_bank_connections()?
            .into_iter()
            .map(|c| (c.id, c.last_sync_unix))
            .collect();
        let offline: HashSet<i64> = self.list_offline_account_ids()?.into_iter().collect();
        let numbers = |s: String| Some(s).filter(|s| scope.share_account_numbers && !s.is_empty());
        Ok(self
            .list_accounts()?
            .into_iter()
            .filter(|a| wanted.contains(&a.id))
            .map(|a| ApiAccount {
                id: a.id,
                kind: a.kind.as_str().to_string(),
                currency: a.currency,
                balance_cents: a.balance_cents,
                balance_date: a.balance_date,
                credit_limit_cents: a.credit_limit_cents,
                available_credit_cents: a.available_credit_cents,
                archived: a.archived_unix.is_some(),
                offline: offline.contains(&a.id),
                last_sync_unix: a
                    .connection_id
                    .and_then(|c| last_sync.get(&c).copied().flatten())
                    .max(a.last_fetch_unix),
                iban: numbers(a.iban),
                account_number: numbers(a.account_number),
                // Names can carry the account number ("Girokonto 1234567").
                name: shared_text(scope, true, &a.name).unwrap_or_default(),
                bank_name: a.bank_name,
            })
            .collect())
    }

    /// Counts and flags only: one small query, no `list_accounts` (clients poll it).
    fn api_info(&self, scope: &ShareScope) -> ApiResult<ApiInfo> {
        let db = self.db()?;
        let shared: HashSet<i64> = shared_account_ids(&db, scope)?.into_iter().collect();
        let last_sync = newest_sync(&db, &shared)?;
        Ok(ApiInfo {
            api_version: API_VERSION,
            core_version: crate::core_version(),
            account_count: shared.len() as u32,
            shares_account_numbers: scope.share_account_numbers,
            shares_counterparty: scope.share_counterparty,
            shares_purpose: scope.share_purpose,
            shares_notes: scope.share_notes,
            allows_edits: scope.allow_edits,
            allows_split_edits: scope.allow_split_edits,
            allows_rule_edits: scope.allow_rule_edits,
            last_sync_unix: last_sync,
        })
    }

    /// The category tree with each category's role (#931). Category names are no account
    /// data and are shared whole.
    fn api_categories(&self) -> ApiResult<Vec<ApiCategory>> {
        let db = self.db()?;
        // live categories with their explicit role (`role_winners` applied)
        let rows = Vault::category_rows(&db)?;
        let paths = Vault::category_paths_from_rows(&rows);
        let effective = Vault::category_roles(&db)?;
        // A deleted parent is not listed: the child reads as top level.
        let parents: HashMap<i64, Option<i64>> = rows
            .iter()
            .map(|r| (r.0, r.1.filter(|p| paths.contains_key(p))))
            .collect();
        // Steps up the parent chain (a name may contain " › " itself); bounded
        // against a broken, cyclic tree.
        let depth = |mut id: i64| {
            let mut d = 0u32;
            while let Some(Some(p)) = parents.get(&id).filter(|_| d < 64) {
                d += 1;
                id = *p;
            }
            d
        };
        let mut out: Vec<ApiCategory> = rows
            .iter()
            .filter_map(|r| {
                let id = r.0;
                let (name, path, _, _) = paths.get(&id)?;
                Some(ApiCategory {
                    id,
                    parent_id: parents.get(&id).copied().flatten(),
                    name: name.clone(),
                    depth: depth(id),
                    path: path.clone(),
                    role: r.7.map(CategoryRole::as_str),
                    effective_role: effective
                        .get(&id)
                        .map_or(CategoryRole::Consumption, |&(r, _)| r)
                        .as_str(),
                })
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path).then(a.id.cmp(&b.id)));
        Ok(out)
    }

    fn api_transactions(
        &self,
        scope: &ShareScope,
        p: TransactionParams,
    ) -> ApiResult<ApiTransactionPage> {
        let db = self.db()?;
        let shared = shared_account_ids(&db, scope)?;
        let accounts = requested_accounts(&shared, &p.account_ids)?;
        let search = p.search.filter(|s| !s.trim().is_empty());
        // The booking search reads every text, also hidden ones, so it runs only when all are shared.
        // Otherwise the answers themselves are searched: a hit tells nothing the client cannot read.
        let (search, shown_terms) = match search {
            Some(q) if !shares_every_text(scope) => (None, Some(search_terms(&q)?)),
            q => (q, None),
        };
        let direction = match p.direction.as_deref() {
            None | Some("all") => BookingDirection::All,
            Some("income") => BookingDirection::Income,
            Some("expense") => BookingDirection::Expense,
            Some(other) => return Err(ApiError::invalid(format!("unknown direction: {other}"))),
        };
        // Accounts only as the hard limit: v1 returns the bookings *on* an account,
        // not the app's loan view (bookings of other accounts that pay the loan).
        let filter = BookingFilter {
            category_id: p.category_id,
            include_subcategories: p.include_subcategories.unwrap_or(true),
            uncategorized_only: p.uncategorized_only,
            search,
            date_from: check_date(p.date_from, "date_from")?,
            date_to: check_date(p.date_to, "date_to")?,
            direction,
            ..Default::default()
        };
        let after = p.cursor.as_deref().map(parse_cursor).transpose()?;
        let limit = p.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
        // One extra row tells whether another page follows.
        let page = |after: Option<&(String, i64)>, size: u32| {
            let after = after.map(|(d, id)| (d.as_str(), *id));
            self.booking_page_after(&db, &filter, &accounts, &shared, after, size)
        };
        let mut rows = match &shown_terms {
            None => page(after.as_ref(), limit + 1)?,
            Some(terms) => {
                let own_numbers = own_numbers(&db)?;
                let (mut hits, mut after) = (Vec::new(), after);
                loop {
                    let batch = page(after.as_ref(), MAX_PAGE)?;
                    let more = batch.len() == MAX_PAGE as usize;
                    after = batch.last().map(|t| (t.booking_date.clone(), t.id));
                    hits.extend(
                        batch
                            .into_iter()
                            .filter(|t| shown_match(scope, t, &own_numbers, terms)),
                    );
                    if !more || hits.len() > limit as usize {
                        break hits;
                    }
                }
            }
        };
        let next_cursor = if rows.len() > limit as usize {
            rows.truncate(limit as usize);
            rows.last().map(|t| format!("{}:{}", t.booking_date, t.id))
        } else {
            None
        };
        let flows = self.entry_flows(&db, &rows, Some(&shared))?;
        let split: Vec<i64> = rows
            .iter()
            .filter(|t| !t.parts.is_empty())
            .map(|t| t.id)
            .collect();
        let mut states = crate::planning::split_state::load(&db, &split)?;
        Ok(ApiTransactionPage {
            transactions: rows
                .iter()
                .map(|t| api_transaction(scope, t, flows.get(&t.id), states.remove(&t.id)))
                .collect(),
            next_cursor,
        })
    }

    fn api_summary(&self, scope: &ShareScope, p: SummaryParams) -> ApiResult<ApiSummary> {
        let from = check_date(Some(p.date_from), "date_from")?
            .ok_or_else(|| ApiError::invalid("date_from is required"))?;
        let to = check_date(Some(p.date_to), "date_to")?
            .ok_or_else(|| ApiError::invalid("date_to is required"))?;
        if from > to {
            return Err(ApiError::invalid("date_from is after date_to"));
        }
        // The totals enrich every booking of the range while holding the vault:
        // a bounded range keeps one request short (~2 ms per year on 31k bookings).
        let day = |d: &str| jiff::civil::Date::strptime("%Y-%m-%d", d).ok();
        if let (Some(f), Some(t)) = (day(&from), day(&to))
            && crate::dates::days_between(f, t) > MAX_SUMMARY_DAYS
        {
            return Err(ApiError::invalid(format!(
                "at most {MAX_SUMMARY_DAYS} days per summary"
            )));
        }
        // One lock for both reads, so totals and categories see the same vault.
        let db = self.db()?;
        let shared = shared_account_ids(&db, scope)?;
        let accounts = requested_accounts(&shared, &p.account_ids)?;
        // Totals: the enriched bookings (flow decides the KPI side), like the
        // app's tiles and `cashflow_by_period`; a split booking counts each part
        // with its own flow (#1662).
        let filter = BookingFilter {
            date_from: Some(from.clone()),
            date_to: Some(to.clone()),
            ..Default::default()
        };
        let bookings = self.booking_page_after(&db, &filter, &accounts, &shared, None, 0)?;
        let entries = self.entry_flows(&db, &bookings, Some(&shared))?;
        let mut totals: BTreeMap<String, ApiCurrencyTotals> = BTreeMap::new();
        for t in bookings {
            let e = totals
                .entry(t.currency.clone())
                .or_insert_with(|| ApiCurrencyTotals {
                    currency: t.currency.clone(),
                    income_cents: 0,
                    expense_cents: 0,
                    booking_count: 0,
                });
            e.booking_count += 1;
            for &(_, flow, cents) in entries.get(&t.id).map_or(&[][..], Vec::as_slice) {
                match kpi_side(flow, cents) {
                    KpiSide::Income => e.income_cents += cents,
                    KpiSide::Expense => e.expense_cents -= cents,
                    KpiSide::Neutral => {}
                }
            }
        }
        // Per category: one split-aware SQL sum over the same bookings; a deleted
        // category reads as none, like in `transactions`.
        let paths = Vault::category_paths(&db)?;
        let ph: Vec<String> = (0..accounts.len()).map(|i| format!("?{}", i + 3)).collect();
        let sql = format!(
            "SELECT c.id, e.currency, SUM(e.amount_cents)
               FROM {} e
               LEFT JOIN categories c ON c.id = e.category_id AND c.deleted_ms IS NULL
              GROUP BY c.id, e.currency",
            crate::planning::stored_effective_sql(
                ", t.currency AS currency",
                &format!(
                    " AND t.account_id IN ({}) AND t.booking_date BETWEEN ?1 AND ?2",
                    ph.join(",")
                ),
            )
        );
        let mut args: Vec<rusqlite::types::Value> = vec![from.clone().into(), to.clone().into()];
        args.extend(accounts.iter().map(|id| (*id).into()));
        let by_category: Vec<ApiCategoryTotal> = if accounts.is_empty() {
            Vec::new()
        } else {
            let mut stmt = db.prepare(&sql).map_err(CoreError::from)?;
            let rows = stmt
                .query_map(params_from_iter(args.iter()), |r| {
                    Ok((
                        r.get::<_, Option<i64>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })
                .map_err(CoreError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(CoreError::from)?;
            let mut out: Vec<ApiCategoryTotal> = rows
                .into_iter()
                .map(|(category_id, currency, net_cents)| ApiCategoryTotal {
                    category_path: category_id
                        .and_then(|c| paths.get(&c))
                        .map(|(_, path, _, _)| path.clone())
                        .unwrap_or_default(),
                    category_id,
                    currency,
                    net_cents,
                })
                .collect();
            out.sort_by(|a, b| {
                b.net_cents
                    .abs()
                    .cmp(&a.net_cents.abs())
                    .then_with(|| a.category_path.cmp(&b.category_path))
            });
            out
        };
        Ok(ApiSummary {
            date_from: from,
            date_to: to,
            totals: totals.into_values().collect(),
            by_category,
        })
    }
}

/// Ids of the shared accounts that still exist: what bookings and sums need,
/// without the balances and counts of `list_accounts`.
fn shared_account_ids(db: &rusqlite::Connection, scope: &ShareScope) -> ApiResult<Vec<i64>> {
    Ok(live_account_ids(db, &scope.account_ids)?)
}

/// Newest successful sync of the `shared` accounts (Unix seconds): per account the
/// later of its connection's sync and its own single-account fetch (#1716), like
/// `shared_accounts`. Compared in Rust: SQLite's `MAX(a, b)` is NULL if one is NULL.
fn newest_sync(db: &rusqlite::Connection, shared: &HashSet<i64>) -> Result<Option<i64>, CoreError> {
    let mut stmt = db.prepare(
        "SELECT a.id, c.last_sync_unix, a.last_fetch_unix FROM accounts a
           LEFT JOIN bank_connections c ON c.id = a.connection_id AND c.deleted_ms IS NULL
          WHERE a.deleted_ms IS NULL",
    )?;
    let mut newest: Option<i64> = None;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, Option<i64>>(2)?,
        ))
    })? {
        let (id, synced, fetched) = row?;
        if shared.contains(&id) {
            newest = newest.max(synced).max(fetched);
        }
    }
    Ok(newest)
}

/// Requested accounts, all of them shared (an unknown id reads as not shared,
/// so the answer never tells which accounts exist); empty = all shared.
fn requested_accounts(shared: &[i64], requested: &[i64]) -> ApiResult<Vec<i64>> {
    if requested.is_empty() {
        return Ok(shared.to_vec());
    }
    if let Some(id) = requested.iter().find(|id| !shared.contains(id)) {
        return Err(ApiError::new(
            ApiErrorCode::NotShared,
            format!("account {id} is not shared"),
        ));
    }
    Ok(requested.to_vec())
}

/// The response envelope of a dispatch result.
pub(crate) fn response(result: ApiResult<Value>) -> String {
    match result {
        Ok(result) => json!({ "v": API_VERSION, "result": result }),
        Err(e) => json!({
            "v": API_VERSION,
            "error": { "code": e.code.as_str(), "message": e.message },
        }),
    }
    .to_string()
}

fn token_hash(token: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Comparison in constant time for equal lengths (token hashes).
fn same_bytes(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn to_value<T: Serialize>(v: T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn category_source_str(source: CategorySource) -> &'static str {
    match source {
        CategorySource::None => "none",
        CategorySource::Rule => "rule",
        CategorySource::Manual => "manual",
    }
}

fn flow_str(flow: FlowKind) -> &'static str {
    match flow {
        FlowKind::Consumption => "consumption",
        FlowKind::Income => "income",
        FlowKind::Investment => "investment",
        FlowKind::Transfer => "transfer",
        FlowKind::Loan => "loan",
    }
}

/// A date as stored (`YYYY-MM-DD`, zero-padded: SQL compares the text) or
/// nothing ("" = nothing). `2025-1-5` reads as `2025-01-05`.
fn check_date(date: Option<String>, name: &str) -> ApiResult<Option<String>> {
    match date.filter(|d| !d.is_empty()) {
        None => Ok(None),
        Some(d) => jiff::civil::Date::strptime("%Y-%m-%d", &d)
            .ok()
            .filter(|day| (1000..=9999).contains(&day.year()))
            .map(|day| Some(crate::dates::iso(day)))
            .ok_or_else(|| ApiError::invalid(format!("{name} must be YYYY-MM-DD"))),
    }
}

/// `<booking_date>:<id>` as handed out in `next_cursor`. The date is the stored
/// one, whatever its form (it is only compared, as a bound parameter).
fn parse_cursor(cursor: &str) -> ApiResult<(String, i64)> {
    let bad = || ApiError::invalid("invalid cursor");
    let (date, id) = cursor.rsplit_once(':').ok_or_else(bad)?;
    if date.is_empty() {
        return Err(bad());
    }
    Ok((date.to_string(), id.parse().map_err(|_| bad())?))
}

/// Whether the client sees everything the booking search reads: counterparty,
/// purpose, own and counterparty IBANs and account numbers (also with
/// letters-only terms such as a bank code), and the notes of a booking and of its parts.
fn shares_every_text(scope: &ShareScope) -> bool {
    scope.share_counterparty
        && scope.share_purpose
        && scope.share_account_numbers
        && scope.share_notes
}

/// The different words of a search in lower case, each with the amount it can stand for.
fn search_terms(search: &str) -> ApiResult<BTreeMap<String, Option<u64>>> {
    let amount = |s: &str| {
        let cents = crate::money::parse_cents(s).ok()?.unsigned_abs();
        s.contains(|c: char| c.is_ascii_digit()).then_some(cents)
    };
    let terms: BTreeMap<_, _> = search
        .split_whitespace()
        .map(|s| (s.to_lowercase(), amount(s)))
        .collect();
    if terms.len() > MAX_SEARCH_TERMS {
        return Err(ApiError::invalid(format!(
            "at most {MAX_SEARCH_TERMS} words per search"
        )));
    }
    Ok(terms)
}

/// IBAN and account number of every account.
fn own_numbers(db: &rusqlite::Connection) -> ApiResult<HashMap<i64, [String; 2]>> {
    let mut stmt = db
        .prepare("SELECT id, IFNULL(iban, ''), IFNULL(account_number, '') FROM accounts")
        .map_err(CoreError::from)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?])))
        .map_err(CoreError::from)?;
    Ok(rows.collect::<Result<_, _>>().map_err(CoreError::from)?)
}

/// Whether every one of the lower-case `terms` is in a text of the booking as the client gets
/// it, or is its amount. Only what [`api_transaction`] and `accounts` show may be looked at
/// here: anything else could be read back by searching for it.
fn shown_match(
    scope: &ShareScope,
    t: &Booking,
    own_numbers: &HashMap<i64, [String; 2]>,
    terms: &BTreeMap<String, Option<u64>>,
) -> bool {
    let shown = |on: bool, text: &str| shared_text(scope, on, text).unwrap_or_default();
    let mut texts = vec![
        shown(scope.share_counterparty, &t.counterparty),
        shown(scope.share_purpose, &t.purpose),
        shown(scope.share_purpose, &t.booking_text),
        shown(
            scope.share_counterparty && scope.share_purpose,
            &t.merchant_name,
        ),
        shown(scope.share_notes, &t.note),
        shown(true, &t.account_name),
        t.category_name.clone(),
    ];
    if scope.share_account_numbers {
        texts.push(t.counterparty_iban.clone());
        texts.extend(
            own_numbers
                .get(&t.account_id)
                .into_iter()
                .flatten()
                .cloned(),
        );
    }
    for part in &t.parts {
        texts.push(shown(scope.share_notes, &part.note));
        texts.push(part.category_name.clone());
    }
    texts.iter_mut().for_each(|s| *s = s.to_lowercase());
    terms.iter().all(|(term, amount)| {
        texts.iter().any(|s| s.contains(term.as_str()))
            || *amount == Some(t.amount_cents.unsigned_abs())
    })
}

/// Text field as shared: `None` when switched off. Unless account numbers are
/// shared, IBANs and every run of 6+ digits are masked, like in the sync log
/// (account, card, customer and contract numbers, also grouped by single
/// spaces, `-`, `/` or `.`); a real calendar date (`15.11.2026`, `15.11.26`,
/// `2026-11-15`) and shorter numbers stay.
fn shared_text(scope: &ShareScope, on: bool, text: &str) -> Option<String> {
    static LONG_NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\d(?:[ \t\u{00A0}\u{202F}\-/.]?\d){5,}").unwrap());
    if !on {
        return None;
    }
    if scope.share_account_numbers {
        return Some(text.to_string());
    }
    let text = crate::sync_log::replace_ibans(text, |_| "[IBAN]".into());
    Some(
        LONG_NUMBER
            .replace_all(&text, |c: &Captures<'_>| {
                if is_calendar_date(&c[0]) {
                    c[0].to_string()
                } else {
                    "[number]".to_string()
                }
            })
            .into_owned(),
    )
}

/// A whole date of a plausible year, not just something shaped like one
/// (`1234-56-78` is a number).
fn is_calendar_date(s: &str) -> bool {
    ["%d.%m.%Y", "%d.%m.%y", "%Y-%m-%d", "%d/%m/%Y"]
        .iter()
        .filter_map(|f| jiff::civil::Date::strptime(f, s).ok())
        .any(|d| (1900..=2100).contains(&d.year()))
}

/// `part_flows`: the flows of a booking's entries by uuid (`Vault::entry_flows`).
fn api_transaction(
    scope: &ShareScope,
    t: &Booking,
    part_flows: Option<&Vec<(Option<String>, FlowKind, i64)>>,
    split_state: Option<String>,
) -> ApiTransaction {
    let part_flow = |uuid: &str| {
        let found = part_flows.and_then(|f| f.iter().find(|(u, _, _)| u.as_deref() == Some(uuid)));
        // both come from the same stored parts; the booking's flow is only a fallback
        debug_assert!(found.is_some(), "no flow for part {uuid}");
        found.map_or(t.flow, |(_, flow, _)| *flow)
    };
    ApiTransaction {
        id: t.id,
        account_id: t.account_id,
        booking_date: t.booking_date.clone(),
        value_date: t.value_date.clone(),
        amount_cents: t.amount_cents,
        currency: t.currency.clone(),
        category_id: t.category_id,
        category_path: t.category_path.clone(),
        category_source: category_source_str(t.category_source).into(),
        tags: t.tags.iter().map(|g| g.name.clone()).collect(),
        // The merchant is read from counterparty and purpose, so it is masked
        // like them ("Darlehen Kto 4009988").
        merchant: shared_text(
            scope,
            scope.share_counterparty && scope.share_purpose,
            &t.merchant_name,
        )
        .unwrap_or_default(),
        flow: if t.parts.is_empty() {
            flow_str(t.flow)
        } else {
            "split"
        }
        .into(),
        // Read from booking text and purpose.
        payment_method: if scope.share_purpose {
            t.payment_method.clone()
        } else {
            String::new()
        },
        pending: t.is_pending,
        counterparty: shared_text(scope, scope.share_counterparty, &t.counterparty),
        counterparty_iban: Some(t.counterparty_iban.clone())
            .filter(|i| scope.share_account_numbers && !i.is_empty()),
        purpose: shared_text(scope, scope.share_purpose, &t.purpose),
        booking_text: shared_text(scope, scope.share_purpose, &t.booking_text),
        note: shared_text(scope, scope.share_notes, &t.note).filter(|n| !n.is_empty()),
        parts: t
            .parts
            .iter()
            .map(|p| ApiPart {
                uuid: p.uuid.clone(),
                amount_cents: p.amount_cents,
                category_id: p.category_id,
                category_path: p.category_path.clone(),
                flow: flow_str(part_flow(&p.uuid)).into(),
                tags: p.tags.iter().map(|g| g.name.clone()).collect(),
                note: shared_text(scope, scope.share_notes, &p.note).filter(|n| !n.is_empty()),
            })
            .collect(),
        split_state,
    }
}

mod edit;
mod groups;
mod rules;
#[cfg(any(unix, windows))]
pub mod server;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod newest_sync_tests {
    use super::*;

    fn db() -> rusqlite::Connection {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE bank_connections(id INTEGER PRIMARY KEY, last_sync_unix INTEGER, deleted_ms INTEGER);
             CREATE TABLE accounts(id INTEGER PRIMARY KEY, connection_id INTEGER,
                                   last_fetch_unix INTEGER, deleted_ms INTEGER);
             INSERT INTO bank_connections VALUES (1, 100, NULL), (2, 700, 5);
             INSERT INTO accounts VALUES
               (1, 1, 200, NULL),  -- fetched on its own after the connection sync
               (2, 1, NULL, NULL), -- only the connection sync
               (3, 1, 500, NULL),  -- newer, but not shared below
               (4, 1, 900, 7),     -- deleted
               (5, NULL, 300, NULL), -- no connection
               (6, 2, NULL, NULL); -- connection deleted",
        )
        .unwrap();
        db
    }

    fn newest(ids: &[i64]) -> Option<i64> {
        newest_sync(&db(), &ids.iter().copied().collect()).unwrap()
    }

    /// #1716: `info` advances after a single-account fetch, like `accounts`.
    #[test]
    fn single_fetch_counts_for_info() {
        assert_eq!(newest(&[1, 2]), Some(200));
        assert_eq!(newest(&[2]), Some(100));
    }

    #[test]
    fn unshared_and_deleted_accounts_stay_out() {
        assert_eq!(newest(&[2, 4]), Some(100));
        assert_eq!(newest(&[]), None);
    }

    #[test]
    fn fetch_without_live_connection_counts() {
        assert_eq!(newest(&[5]), Some(300));
        assert_eq!(newest(&[6]), None);
    }
}

#[cfg(test)]
mod permission_guardrail_tests {
    use super::*;
    use crate::test_support::TempDir;

    /// #2886 Decision 2 core guardrail: every `ApiMethod::Write` owns a dedicated `WriteArea`
    /// (except the legacy `SetCategory`/`SetTags` pair) and returns `ReadOnly` when every *other*
    /// `ShareScope::allow_*` toggle is on. Catches core-only write methods without an MCP tool.
    #[test]
    fn every_core_write_method_has_an_isolated_toggle() {
        let default_json = serde_json::to_value(ShareScope::default()).unwrap();
        let allow_keys: Vec<String> = default_json
            .as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| k.starts_with("allow_"))
            .map(|(k, v)| {
                assert_eq!(v, false, "ShareScope::default().{k} must be false (#2886)");
                k.clone()
            })
            .collect();

        let mut owners: HashMap<&'static str, Vec<ApiMethod>> = HashMap::new();
        for &m in ApiMethod::ALL {
            assert_eq!(ApiMethod::parse(m.as_str()).unwrap(), m);
            if let MethodAccess::Write(area) = m.access() {
                let field = area.scope_field();
                assert!(allow_keys.iter().any(|k| k == field), "missing {field}");
                owners.entry(field).or_default().push(m);
            }
        }
        for (field, methods) in &owners {
            let legacy_pair = *field == "allow_edits"
                && methods.len() == 2
                && methods.contains(&ApiMethod::SetCategory)
                && methods.contains(&ApiMethod::SetTags);
            assert!(
                methods.len() == 1 || legacy_pair,
                "toggle {field:?} is shared by {methods:?}; each write area needs its own toggle (#2886)"
            );
        }

        let dir = TempDir::new("local-api-perm-guardrail");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![7u8; 32],
        )
        .unwrap();
        let base = ShareScope {
            enabled: true,
            ..Default::default()
        };
        for (field, methods) in &owners {
            let mut val = serde_json::to_value(&base).unwrap();
            let obj = val.as_object_mut().unwrap();
            for key in &allow_keys {
                obj.insert(key.clone(), json!(key != field));
            }
            let isolated: ShareScope = serde_json::from_value(val).unwrap();
            v.set_local_api_scope(isolated).unwrap();
            // `info` must report each `allows_*` field from its matching `ShareScope::allow_*`.
            let (info, _) = v
                .local_api_dispatch(r#"{"v":1,"method":"info"}"#, false)
                .unwrap();
            for key in &allow_keys {
                let info_key = format!("allows_{}", key.strip_prefix("allow_").unwrap());
                assert_eq!(
                    info[&info_key],
                    key != field,
                    "ApiInfo.{info_key} did not reflect ShareScope.{key}"
                );
            }
            for &m in methods {
                let req = json!({ "v": 1, "method": m.as_str(), "params": {} }).to_string();
                let err = v.local_api_dispatch(&req, false).unwrap_err();
                assert_eq!(
                    err.code,
                    ApiErrorCode::ReadOnly,
                    "{:?} must fail with ReadOnly when {field} is off",
                    m
                );
            }
        }

        // `info` must also reflect every `share_*` read toggle on `ShareScope`.
        let share_keys: Vec<String> = default_json
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with("share_"))
            .cloned()
            .collect();
        assert!(!share_keys.is_empty());
        for only_on in &share_keys {
            let mut val = serde_json::to_value(&base).unwrap();
            let obj = val.as_object_mut().unwrap();
            for key in &share_keys {
                obj.insert(key.clone(), json!(key == only_on));
            }
            let scope: ShareScope = serde_json::from_value(val).unwrap();
            v.set_local_api_scope(scope).unwrap();
            let (info, _) = v
                .local_api_dispatch(r#"{"v":1,"method":"info"}"#, false)
                .unwrap();
            for key in &share_keys {
                let info_key = format!("shares_{}", key.strip_prefix("share_").unwrap());
                assert_eq!(
                    info[&info_key],
                    key == only_on,
                    "ApiInfo.{info_key} did not reflect ShareScope.{key}"
                );
            }
        }
    }
}
