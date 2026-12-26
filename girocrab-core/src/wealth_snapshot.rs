//! Historical wealth snapshot as of end-of-day `date` (#2782).
//!
//! Single source of truth for reconstructing every account's balance, depot positions,
//! tangible items and asset classifications on a past reference date (Stichtag):
//! - Cash, credit cards and bank loans walk backwards from today's balance using the exact
//!   same rules as [`Vault::balance_history`] (`booked_after` + `sum_counted_per_account`).
//!   No booking dated after the Stichtag counts, also not one dated after today: a bank balance
//!   is moved up to today only, a computed one (`balance_derived`) holds all its bookings and
//!   has the later ones taken off. A computed balance is unknown (`has_data = false`) before its
//!   opening date, as in the list's running balance (#577).
//! - Manual loans replay linked repayments up to `date` from their anchor (`has_data = false`
//!   before `anchor_date`).
//! - Securities and crypto depots read `depot_values` / `depot_observations` on the latest
//!   valuation day `<= date` (never falling back to today's balance or today's holdings). A
//!   position is held while it has a value or a quantity (unpriced rights count); a price or
//!   quantity of 0 next to a value was not delivered and is unknown (the price of a crypto
//!   holding is always a quote: 0 is one below one cent).
//! - Tangible assets (`asset_items`) evaluate historical quantities, valuations and prices
//!   on `date`, matching `assets::value_series`. A held item without a valuation on `date`
//!   counts 0 there; its account is reported as partial, never as complete.
//! - Multi-currency invariant (#569): every account keeps its own currency; nothing sums
//!   across currencies.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use crate::asset_classification::{
    AssetClassification, ClassificationValues, classify_asset, normalized_isin, security_key,
    store::{HoldingMeta, classify_tangible_item, holding_metadata_map, user_overrides},
};
use crate::assets::AssetItem;
use crate::depot_values::observations::{SOURCE_FETCH, SOURCE_IMPORT, source_of};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::{Account, AccountKind, Holding};
use crate::vault::Vault;
use crate::vault::balances::sum_counted_per_account;

/// One position (security, crypto or tangible item) held on the snapshot's valuation day.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WealthPositionSnapshot {
    /// Stable observation key (ISIN, `cash`, `name:…`, or `asset:<uuid>` for tangibles).
    pub position_key: String,
    pub isin: String,
    pub wkn: String,
    pub name: String,
    pub currency: String,
    pub value_cents: i64,
    /// `None` when the historical observation source (e.g. a value-only import) carried no quantity.
    pub quantity: Option<f64>,
    /// Price per unit in account currency cents; `None` when not recorded.
    pub price_cents: Option<i64>,
    pub classification: AssetClassification,
    /// Tangible asset item id (`Some` for Sachwerte, `None` for securities/crypto).
    pub asset_item_id: Option<i64>,
}

/// Historical state of one account on the snapshot date.
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WealthAccountSnapshot {
    pub account_id: i64,
    pub currency: String,
    /// Reconstructed end-of-day balance in `currency` cents (`0` when `!has_data`).
    pub balance_cents: i64,
    /// `false` when no historical data exists on or before the target date (e.g. a depot before
    /// its first valuation, an incomplete crypto account after its last total, or a manual loan
    /// before its anchor date). Never silently falls back to today's values.
    pub has_data: bool,
    /// Valuation day the figures come from (`YYYY-MM-DD`), empty when `!has_data`.
    pub valuation_date: String,
    /// `true` when historical positions are known for this asset account on `valuation_date`
    /// (including a confirmed empty 0 € depot); `false` for total-only depot observations,
    /// missing depots, and non-asset accounts.
    pub positions_itemized: bool,
    /// `true` when itemized positions cover the account's total within rounding tolerance
    /// (or a confirmed 0 € depot); `false` when positions are missing or only partially cover
    /// the depot total (e.g. a missing row or foreign-currency position excluded from EUR sums),
    /// and for a Sachwerte account holding an item without a valuation on `date`.
    pub positions_complete: bool,
    pub positions: Vec<WealthPositionSnapshot>,
    /// Historical tangible items held on `date` (non-empty for Sachwerte accounts with holdings).
    pub tangible_items: Vec<AssetItem>,
}

/// Complete historical wealth snapshot as of end-of-day `date`.
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WealthSnapshot {
    pub date: String,
    pub accounts: Vec<WealthAccountSnapshot>,
    /// Accounts in scope where `has_data == false`.
    pub missing_account_ids: Vec<i64>,
    /// Depots with a known non-zero total on `date` (`has_data == true`) but no itemized
    /// position observations on that valuation day.
    pub unitemized_depot_ids: Vec<i64>,
    /// Depots with itemized positions on `date` whose sum deviates from the depot total beyond
    /// rounding tolerance (`positions_itemized && !positions_complete`), and Sachwerte accounts
    /// with a valued item next to one without a valuation on `date` (its position has no
    /// `price_cents` and counts 0).
    pub partially_itemized_depot_ids: Vec<i64>,
}

struct ObsRow {
    position: String,
    observed_ms: i64,
    value_cents: i64,
    confirmed: bool,
    quantity: Option<f64>,
    price_cents: Option<i64>,
    name: String,
}

impl ObsRow {
    /// A position with a value or a quantity is held (e.g. unpriced subscription rights or a
    /// short position worth 0); a sold one is closed with value 0 and quantity 0
    /// (`observations::record_fetch`).
    fn held(&self) -> bool {
        self.value_cents != 0 || self.quantity.is_some_and(|q| q != 0.0)
    }
}

/// Resolves the winning total of a securities/crypto depot on or before `target_date`,
/// matching [`crate::depot_values::series`] quality/source precedence and `open_end` rules.
/// Returns `Some((valuation_date, source, value_cents))` when known, `None` when missing.
fn depot_total_on(
    db: &Connection,
    account: &Account,
    target_date: &str,
    today: jiff::civil::Date,
    today_iso: &str,
) -> CoreResult<Option<(String, String, i64)>> {
    let row: Option<(String, String, i64)> = db
        .prepare_cached(
            "SELECT value_date, source, value_cents FROM depot_values
             WHERE account_id = ?1 AND value_date <= ?2
             ORDER BY value_date DESC,
                      CASE quality WHEN 'observed' THEN 0 WHEN 'reconstructed' THEN 1 ELSE 2 END,
                      CASE source WHEN 'fetch' THEN 0 WHEN 'import' THEN 1 ELSE 2 END
             LIMIT 1",
        )?
        .query_row(params![account.id, target_date], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;

    if let Some((val_date, source, cents)) = row {
        // An incomplete crypto account (unpriced ticker) has an unknown total after its last point.
        if crate::crypto::is_incomplete(db, account.id)? {
            let latest_all: Option<String> = db.query_row(
                "SELECT MAX(value_date) FROM depot_values WHERE account_id = ?1 AND value_date <= ?2",
                params![account.id, today_iso],
                |r| r.get(0),
            )?;
            if latest_all.as_deref().is_some_and(|last| target_date > last) {
                return Ok(None);
            }
        }
        return Ok(Some((val_date, source, cents)));
    }

    // Legacy fallback (`reported_point`): only when the depot has NO `depot_values` up to today
    // at all, and only from its reported valuation day onwards (never before).
    let has_any: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM depot_values WHERE account_id = ?1 AND value_date <= ?2)",
        params![account.id, today_iso],
        |r| r.get(0),
    )?;
    if has_any {
        return Ok(None);
    }
    let Some(depot) = crate::depot_values::depot_row(db, account.id)? else {
        return Ok(None);
    };
    if let Some((day, cents)) = crate::depot_values::reported_point(db, account.id, &depot, today)?
        && day.as_str() <= target_date
    {
        return Ok(Some((day, "reported".into(), cents)));
    }
    Ok(None)
}

/// Reads position observations of one source on `valuation_date` in the depot's own currency.
fn query_position_rows(
    db: &Connection,
    account: &Account,
    source: &str,
    valuation_date: &str,
) -> CoreResult<Vec<ObsRow>> {
    let mut stmt = db.prepare_cached(
        "SELECT position, observed_ms, value_cents, confirmed, quantity, price_cents, name
         FROM depot_observations
         WHERE account_id = ?1 AND kind = 'position' AND currency = ?2
           AND source = ?3 AND value_date = ?4
         ORDER BY position, observed_ms",
    )?;
    let rows = stmt
        .query_map(
            params![account.id, account.currency, source, valuation_date],
            |r| {
                Ok(ObsRow {
                    position: r.get(0)?,
                    observed_ms: r.get(1)?,
                    value_cents: r.get(2)?,
                    confirmed: r.get(3)?,
                    quantity: r.get(4)?,
                    price_cents: r.get(5)?,
                    name: r.get(6)?,
                })
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Whether the fetch total that wins on `valuation_date` (the latest one, a 0 only when
/// confirmed, as in `observations::day_values`) came with a delivered inventory.
fn fetch_inventory_delivered(
    db: &Connection,
    account: &Account,
    valuation_date: &str,
) -> CoreResult<bool> {
    let confirmed: Option<bool> = db
        .prepare_cached(
            "SELECT confirmed FROM depot_observations
             WHERE account_id = ?1 AND kind = 'total' AND position = '' AND currency = ?2
               AND source = 'fetch' AND value_date = ?3 AND (value_cents != 0 OR confirmed)
             ORDER BY observed_ms DESC LIMIT 1",
        )?
        .query_row(params![account.id, account.currency, valuation_date], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(confirmed.unwrap_or(false))
}

/// The rows of the positions held on a day, one per position. `rows` sorted by position and time.
/// - `fetch`: the latest row of the day, unless it closes the position.
/// - `import`: the largest non-zero value of the day (see `observations::day_values`).
fn held_rows(rows: &[ObsRow], is_fetch: bool) -> Vec<&ObsRow> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let mut j = i + 1;
        while j < rows.len() && rows[j].position == rows[i].position {
            j += 1;
        }
        let group = &rows[i..j];
        i = j;
        let picked = if is_fetch {
            group
                .iter()
                .rev()
                .find(|r| r.held() || r.confirmed)
                .filter(|r| r.held())
        } else {
            group
                .iter()
                .filter(|r| r.value_cents != 0)
                .max_by_key(|r| (r.value_cents, r.observed_ms))
        };
        out.extend(picked);
    }
    out
}

/// Resolves the itemized positions of a depot on `valuation_date` in the depot's own currency
/// (never mixing foreign-currency observations), from the inventory of the total that wins:
/// - A `fetch` that delivered its inventory (`confirmed`) is taken as it is, an empty one
///   included: what it no longer holds has a closing row of that day
///   (`observations::record_fetch`), what it still holds unchanged keeps its earlier row.
/// - A total-only `fetch` holding no position that day (a closing row is none) falls back to the
///   same-day `import` positions.
fn depot_positions_on(
    db: &Connection,
    account: &Account,
    valuation_date: &str,
    source: &str,
    is_crypto: bool,
    overrides: &HashMap<String, ClassificationValues>,
) -> CoreResult<Vec<WealthPositionSnapshot>> {
    if source == "reported" {
        return Ok(Vec::new());
    }
    let is_fetch = source_of(source) == SOURCE_FETCH;
    let mut rows = query_position_rows(db, account, source, valuation_date)?;
    let mut held = held_rows(&rows, is_fetch);
    if is_fetch && held.is_empty() && !fetch_inventory_delivered(db, account, valuation_date)? {
        rows = query_position_rows(db, account, SOURCE_IMPORT, valuation_date)?;
        held = held_rows(&rows, false);
    }
    if held.is_empty() {
        return Ok(Vec::new());
    }

    let meta_map: HashMap<String, HoldingMeta> = holding_metadata_map(db, account.id)?;

    let mut out = Vec::new();
    for row in held {
        let group = rows.iter().filter(|r| r.position == row.position);
        // A quantity of 0 next to a value was not delivered: unknown, not a figure. So is a
        // price of 0 in a securities depot (rows written before `record_fetch` stored it as
        // unknown, e.g. FinTS MT535 without a price). A crypto holding is recorded only with a
        // quote: its price of 0 is a quote below one cent.
        let quantity = row.quantity.filter(|q| *q != 0.0);
        let price_cents = row.price_cents.filter(|p| *p != 0 || is_crypto);

        let meta = meta_map.get(&row.position);
        let isin = normalized_isin(&row.position).unwrap_or_default();
        let name = if !row.name.is_empty() {
            row.name.clone()
        } else if let Some(n) = group
            .rev()
            .find(|r| !r.name.is_empty())
            .map(|r| r.name.clone())
        {
            n
        } else if let Some(m) = meta.filter(|m| !m.name.is_empty()) {
            m.name.clone()
        } else if row.position == "cash" {
            tr("Liquidität").to_string()
        } else if let Some(rest) = row.position.strip_prefix("name:") {
            rest.to_string()
        } else {
            row.position.clone()
        };

        let direct_crypto = is_crypto || meta.is_some_and(|m| m.direct_crypto);
        let wkn = if let Some(m) = meta.filter(|m| !m.wkn.is_empty()) {
            m.wkn.clone()
        } else if direct_crypto && isin.is_empty() {
            name.trim().to_ascii_uppercase()
        } else {
            String::new()
        };

        let synthetic = Holding {
            isin: isin.clone(),
            wkn: wkn.clone(),
            name: name.clone(),
            quantity: quantity.unwrap_or(0.0),
            current_price_cents: price_cents.unwrap_or(0),
            value_cents: row.value_cents,
            ..Default::default()
        };
        let imported = meta.map(|m| m.imported.clone()).unwrap_or_default();
        let user = security_key(&synthetic, direct_crypto)
            .and_then(|k| overrides.get(&k).cloned())
            .unwrap_or_default();
        let classification = classify_asset(synthetic, imported, user, direct_crypto);

        out.push(WealthPositionSnapshot {
            position_key: row.position.clone(),
            isin,
            wkn,
            name,
            currency: account.currency.clone(),
            value_cents: row.value_cents,
            quantity,
            price_cents,
            classification,
            asset_item_id: None,
        });
    }

    out.sort_by(|a, b| {
        b.value_cents
            .cmp(&a.value_cents)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(out)
}

fn build_snapshot(
    db: &Connection,
    target_date: &str,
    account_ids: &[i64],
) -> CoreResult<WealthSnapshot> {
    let today = crate::dates::today();
    let today_iso = crate::dates::iso(today);
    let all_accounts = Vault::list_accounts_locked(db)?;
    let chosen: Vec<Account> = all_accounts
        .into_iter()
        .filter(|a| {
            if account_ids.is_empty() {
                // the same accounts as the histories count on that day (#2781, #3835)
                a.in_history
                    && crate::dates::archive_last_day(a.archived_unix, today)
                        .is_none_or(|last| target_date <= crate::dates::iso(last).as_str())
            } else {
                account_ids.contains(&a.id)
            }
        })
        .collect();

    let tangible_set: HashSet<i64> = crate::assets::tangible_account_ids(db)?
        .into_iter()
        .collect();

    let mut bank_ids = Vec::new();
    let mut derived_ids = Vec::new();
    let mut manual_loans: HashMap<i64, Option<(i64, String)>> = HashMap::new();
    let mut tangible_ids = Vec::new();
    let mut has_assets = false;

    for a in &chosen {
        if a.kind == AccountKind::Brokerage {
            has_assets = true;
            if tangible_set.contains(&a.id) {
                tangible_ids.push(a.id);
            }
        } else if a.kind == AccountKind::Loan
            && let Some(res) = crate::loans::manual_loan_balance_on(db, a.id, target_date)?
        {
            manual_loans.insert(a.id, res);
        } else if a.balance_derived {
            derived_ids.push(a.id);
        } else {
            bank_ids.push(a.id);
        }
    }

    let mut delta_after = sum_counted_per_account(db, &bank_ids, target_date, Some(&today_iso))?;
    // a computed balance is the sum of all its bookings, those dated after today included
    delta_after.extend(sum_counted_per_account(
        db,
        &derived_ids,
        target_date,
        None,
    )?);
    let overrides = if has_assets {
        user_overrides(db)?
    } else {
        HashMap::new()
    };
    let mut tangible_by_account = crate::assets::items_on(db, &tangible_ids, target_date)?;

    let mut accounts = Vec::with_capacity(chosen.len());
    let mut missing_account_ids = Vec::new();
    let mut unitemized_depot_ids = Vec::new();
    let mut partially_itemized_depot_ids = Vec::new();

    for a in &chosen {
        if a.kind == AccountKind::Brokerage {
            if tangible_set.contains(&a.id) {
                let items = tangible_by_account.remove(&a.id).unwrap_or_default();
                // a held item without a valuation on or before the date counts 0: all of them
                // leave the account unknown, some of them leave its sum partial
                let unvalued_items = items
                    .iter()
                    .filter(|(_, it)| it.value_date.is_empty())
                    .count();
                let unvalued = !items.is_empty() && unvalued_items == items.len();
                let balance_cents: i64 = items.iter().map(|(_, it)| it.holding.value_cents).sum();
                let positions: Vec<WealthPositionSnapshot> = items
                    .iter()
                    .map(|(uuid, it)| {
                        let classification =
                            classify_tangible_item(uuid, &it.setup.price_source, &overrides);
                        WealthPositionSnapshot {
                            position_key: format!("asset:{uuid}"),
                            isin: String::new(),
                            wkn: String::new(),
                            name: it.setup.name.clone(),
                            currency: a.currency.clone(),
                            value_cents: it.holding.value_cents,
                            quantity: Some(it.holding.quantity),
                            price_cents: (!it.value_date.is_empty())
                                .then_some(it.holding.current_price_cents),
                            classification,
                            asset_item_id: Some(it.id),
                        }
                    })
                    .collect();
                let tangible_items: Vec<AssetItem> = items.into_iter().map(|(_, it)| it).collect();
                let has_data = !unvalued;
                if !has_data {
                    missing_account_ids.push(a.id);
                } else if unvalued_items > 0 {
                    partially_itemized_depot_ids.push(a.id);
                }
                accounts.push(WealthAccountSnapshot {
                    account_id: a.id,
                    currency: a.currency.clone(),
                    balance_cents: if has_data { balance_cents } else { 0 },
                    has_data,
                    valuation_date: if has_data {
                        target_date.to_string()
                    } else {
                        String::new()
                    },
                    positions_itemized: has_data,
                    positions_complete: has_data && unvalued_items == 0,
                    positions: if has_data { positions } else { Vec::new() },
                    tangible_items: if has_data { tangible_items } else { Vec::new() },
                });
            } else {
                // Securities or crypto depot.
                let is_crypto = crate::crypto::is_crypto(db, a.id)?;
                match depot_total_on(db, a, target_date, today, &today_iso)? {
                    Some((val_date, source, total_cents)) => {
                        let positions =
                            depot_positions_on(db, a, &val_date, &source, is_crypto, &overrides)?;
                        // a total of 0 without positions is a known empty depot; with positions
                        // (e.g. long and short ones that cancel out) it is itemized like any other
                        let (positions_itemized, positions_complete) = if positions.is_empty() {
                            (total_cents == 0, total_cents == 0)
                        } else {
                            let pos_sum: i64 = positions.iter().map(|p| p.value_cents).sum();
                            let scale = total_cents.unsigned_abs().max(pos_sum.unsigned_abs());
                            let relative = (scale / 1_000).min(100) as i64;
                            let tolerance = (positions.len() as i64).max(relative);
                            (true, (total_cents - pos_sum).abs() <= tolerance)
                        };
                        if !positions_itemized {
                            unitemized_depot_ids.push(a.id);
                        } else if !positions_complete {
                            partially_itemized_depot_ids.push(a.id);
                        }
                        accounts.push(WealthAccountSnapshot {
                            account_id: a.id,
                            currency: a.currency.clone(),
                            balance_cents: total_cents,
                            has_data: true,
                            valuation_date: val_date,
                            positions_itemized,
                            positions_complete,
                            positions,
                            tangible_items: Vec::new(),
                        });
                    }
                    None => {
                        missing_account_ids.push(a.id);
                        accounts.push(WealthAccountSnapshot {
                            account_id: a.id,
                            currency: a.currency.clone(),
                            balance_cents: 0,
                            has_data: false,
                            valuation_date: String::new(),
                            positions_itemized: false,
                            positions_complete: false,
                            positions: Vec::new(),
                            tangible_items: Vec::new(),
                        });
                    }
                }
            }
        } else if let Some(loan_res) = manual_loans.get(&a.id) {
            match loan_res {
                Some((bal, as_of)) => {
                    accounts.push(WealthAccountSnapshot {
                        account_id: a.id,
                        currency: a.currency.clone(),
                        balance_cents: *bal,
                        has_data: true,
                        valuation_date: as_of.clone(),
                        positions_itemized: false,
                        positions_complete: false,
                        positions: Vec::new(),
                        tangible_items: Vec::new(),
                    });
                }
                None => {
                    missing_account_ids.push(a.id);
                    accounts.push(WealthAccountSnapshot {
                        account_id: a.id,
                        currency: a.currency.clone(),
                        balance_cents: 0,
                        has_data: false,
                        valuation_date: String::new(),
                        positions_itemized: false,
                        positions_complete: false,
                        positions: Vec::new(),
                        tangible_items: Vec::new(),
                    });
                }
            }
        } else if a.balance_derived
            && a.opening_balance_cents.is_some()
            && target_date < a.opening_balance_date.as_str()
        {
            // a computed balance starts at its opening date: before it the balance is unknown,
            // not the opening amount (a cleared opening balance keeps its date but counts no more)
            missing_account_ids.push(a.id);
            accounts.push(WealthAccountSnapshot {
                account_id: a.id,
                currency: a.currency.clone(),
                balance_cents: 0,
                has_data: false,
                valuation_date: String::new(),
                positions_itemized: false,
                positions_complete: false,
                positions: Vec::new(),
                tangible_items: Vec::new(),
            });
        } else if a.balance_unknown {
            // No balance was ever fetched: keep the zero placeholder out of totals and coverage.
            missing_account_ids.push(a.id);
            accounts.push(WealthAccountSnapshot {
                account_id: a.id,
                currency: a.currency.clone(),
                balance_cents: 0,
                has_data: false,
                valuation_date: String::new(),
                positions_itemized: false,
                positions_complete: false,
                positions: Vec::new(),
                tangible_items: Vec::new(),
            });
        } else {
            // Cash, credit card or bank loan: exact backward walk matching `balance_history`.
            let mut bal = if a.balance_derived {
                a.balance_cents
            } else {
                crate::vault::accounts::bank_balance_today(db, a, &today_iso)?
            };
            bal -= delta_after.get(&a.id).copied().unwrap_or(0);
            accounts.push(WealthAccountSnapshot {
                account_id: a.id,
                currency: a.currency.clone(),
                balance_cents: bal,
                has_data: true,
                valuation_date: target_date.to_string(),
                positions_itemized: false,
                positions_complete: false,
                positions: Vec::new(),
                tangible_items: Vec::new(),
            });
        }
    }

    Ok(WealthSnapshot {
        date: target_date.to_string(),
        accounts,
        missing_account_ids,
        unitemized_depot_ids,
        partially_itemized_depot_ids,
    })
}

/// Strict `YYYY-MM-DD` ASCII digits check (rejects signed years like `+026-01-05` or timestamps).
fn is_strict_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..10].iter().all(u8::is_ascii_digit)
}

#[uniffi::export]
impl Vault {
    /// Complete historical wealth snapshot as of end-of-day `date` (`YYYY-MM-DD`).
    /// Empty `account_ids` covers all accounts included in totals on that day (each keeping its
    /// own currency): the active ones, and archived ones up to the day before their archive day,
    /// like the aggregate histories (#2781). A non-empty list scopes to those specific accounts.
    pub fn wealth_snapshot_on(
        &self,
        date: String,
        account_ids: Vec<i64>,
    ) -> Result<WealthSnapshot, CoreError> {
        let trimmed = date.trim();
        let Some(parsed) = is_strict_iso_date(trimmed)
            .then(|| crate::dates::parse_iso(trimmed))
            .flatten()
        else {
            return Err(CoreError::invalid(trf("Ungültiges Datum: {0}", &[&date])));
        };
        if parsed > crate::dates::today() {
            return Err(CoreError::invalid(tr(
                "Der Stichtag darf nicht in der Zukunft liegen.",
            )));
        }
        let iso = crate::dates::iso(parsed);
        let db = self.db()?;
        build_snapshot(&db, &iso, &account_ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_classification::{AssetClass, InstrumentKind};
    use crate::assets::{AssetInterpolation, AssetItemSetup};
    use crate::connectors::{FetchResult, RemoteAccount, RemoteHolding, store_fetch};
    use crate::depot_values::observations::{
        KIND_POSITION, KIND_TOTAL, ObservedValue, record_import,
    };
    use crate::loans::LoanSetup;
    use crate::models::ConnectorKind;
    use crate::test_support::{day_ago, insert_account, insert_tx, open};

    #[test]
    fn cash_and_liabilities_match_balance_history_to_the_exact_cent() {
        let (_dir, v) = open("ws-cash");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let d5 = day_ago(5);
        let d2 = day_ago(2);
        let d1 = day_ago(1);
        let today = day_ago(0);

        // Bank-synced checking with older balance_date (tests booked_after + pending exclusion)
        let giro = insert_account(
            &v,
            "Giro",
            AccountKind::Checking,
            "EUR",
            100_000,
            &d5,
            Some(conn),
        );
        insert_tx(&v, giro, &d10, 50_000, "EUR", false);
        insert_tx(&v, giro, &d2, -12_345, "EUR", false);
        insert_tx(&v, giro, &d1, -9_999, "EUR", true); // pending -> ignored on bank balance
        insert_tx(&v, giro, &d1, 5_000, "USD", false); // foreign currency -> ignored

        // Derived offline savings with opening balance
        let save = insert_account(
            &v,
            "Sparkonto",
            AccountKind::Savings,
            "EUR",
            0,
            &today,
            None,
        );
        insert_tx(&v, save, &d10, 20_000, "EUR", false);
        insert_tx(&v, save, &d2, 30_000, "EUR", false);
        v.set_account_opening_balance(save, Some(10_000), d10.clone())
            .unwrap();

        // Credit card liability
        let card = insert_account(
            &v,
            "Karte",
            AccountKind::CreditCard,
            "EUR",
            -25_000,
            &today,
            Some(conn),
        );
        insert_tx(&v, card, &d5, -15_000, "EUR", false);
        insert_tx(&v, card, &d1, -10_000, "EUR", false);

        // Bank loan
        let bank_loan = insert_account(
            &v,
            "Hauskredit",
            AccountKind::Loan,
            "EUR",
            -10_000_00,
            &today,
            Some(conn),
        );
        insert_tx(&v, bank_loan, &d2, 50_000, "EUR", false);

        // Foreign currency account (kept with its own currency)
        let usd = insert_account(
            &v,
            "USD Konto",
            AccountKind::Checking,
            "USD",
            50_000,
            &today,
            Some(conn),
        );
        insert_tx(&v, usd, &d1, 10_000, "USD", false);

        let cash_ids = vec![giro, save];
        let hist = v.balance_history(cash_ids.clone(), 15).unwrap();

        for target in [&d10, &d5, &d2, &d1, &today] {
            let snap = v.wealth_snapshot_on(target.clone(), vec![]).unwrap();
            let snap_cash: i64 = snap
                .accounts
                .iter()
                .filter(|a| cash_ids.contains(&a.account_id))
                .map(|a| a.balance_cents)
                .sum();
            let hist_pt = hist.iter().find(|p| &p.date == target).unwrap();
            assert_eq!(
                snap_cash, hist_pt.balance_cents,
                "cash mismatch on {target}"
            );
        }

        // Check individual balances on d5:
        // giro: bank balance 100_000 on d5, d2 booking -12_345 walked back => 100_000
        // save: opening 10_000 + d10 (+20_000) = 30_000
        // card: -25_000 - (-10_000 on d1) = -15_000
        // bank_loan: -10_000_00 - (+50_000 on d2) = -10_500_00
        // usd: 50_000 - 10_000 = 40_000 (currency USD preserved)
        let snap_d5 = v.wealth_snapshot_on(d5.clone(), vec![]).unwrap();
        let by_id: HashMap<i64, &WealthAccountSnapshot> =
            snap_d5.accounts.iter().map(|a| (a.account_id, a)).collect();
        assert_eq!(by_id[&giro].balance_cents, 100_000);
        assert_eq!(by_id[&save].balance_cents, 30_000);
        assert_eq!(by_id[&card].balance_cents, -15_000);
        assert_eq!(by_id[&bank_loan].balance_cents, -10_500_00);
        assert_eq!(by_id[&usd].balance_cents, 40_000);
        assert_eq!(by_id[&usd].currency, "USD");
    }

    fn archive(v: &Vault, account_id: i64, days_back: i64) {
        let day = crate::dates::today() - crate::dates::days(days_back);
        let ts = jiff::tz::TimeZone::system()
            .to_ambiguous_timestamp(day.at(12, 0, 0, 0))
            .compatible()
            .unwrap()
            .as_second();
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET archived_unix = ?1, archived_ms = ?2 WHERE id = ?3",
                params![ts, ts * 1000, account_id],
            )
            .unwrap();
    }

    #[test]
    fn archived_accounts_count_until_the_day_before_their_archive_day() {
        let (_dir, v) = open("ws-archived");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let today = day_ago(0);
        let add = |name: &str, kind: AccountKind, balance: i64| {
            insert_account(&v, name, kind, "EUR", balance, &today, Some(conn))
        };
        let active = add("Giro", AccountKind::Checking, 100_000);
        let old_giro = add("Altes Giro", AccountKind::Checking, 20_000);
        insert_tx(&v, old_giro, &day_ago(5), 7_000, "EUR", false);
        let old_loan = add("Altes Darlehen", AccountKind::Loan, -500_000);
        insert_tx(&v, old_loan, &day_ago(5), 10_000, "EUR", false);
        let excluded = add("Ausgenommen", AccountKind::Checking, 9_000);
        let archived_today = add("Heute archiviert", AccountKind::Savings, 3_000);
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET include_in_total = 0 WHERE id = ?1",
                params![excluded],
            )
            .unwrap();
        for id in [old_giro, old_loan, excluded] {
            archive(&v, id, 2);
        }
        archive(&v, archived_today, 0);

        let balances = |days_back: i64| -> HashMap<i64, i64> {
            v.wealth_snapshot_on(day_ago(days_back), vec![])
                .unwrap()
                .accounts
                .iter()
                .map(|a| (a.account_id, a.balance_cents))
                .collect()
        };
        // before the bookings of day -5: the balances of that day, not the last ones
        assert_eq!(
            balances(6),
            HashMap::from([
                (active, 100_000),
                (old_giro, 13_000),
                (old_loan, -510_000),
                (archived_today, 3_000),
            ])
        );
        // the last day before the archive day still counts them
        assert_eq!(
            balances(3),
            HashMap::from([
                (active, 100_000),
                (old_giro, 20_000),
                (old_loan, -500_000),
                (archived_today, 3_000),
            ])
        );
        // gone from the archive day on; one archived today leaves today's total
        for day in [2, 1] {
            assert_eq!(
                balances(day),
                HashMap::from([(active, 100_000), (archived_today, 3_000)])
            );
        }
        assert_eq!(balances(0), HashMap::from([(active, 100_000)]));

        // every day adds up to the point of the history chart
        let loans = [old_loan];
        for p in v.balance_history(vec![], 8).unwrap() {
            let snap = v.wealth_snapshot_on(p.date.clone(), vec![]).unwrap();
            let sum: i64 = snap.accounts.iter().map(|a| a.balance_cents).sum();
            assert_eq!(sum, p.balance_cents, "all accounts on {}", p.date);
        }
        for p in v.balance_history_aggregate(loans.to_vec(), 8).unwrap() {
            let snap = v.wealth_snapshot_on(p.date.clone(), vec![]).unwrap();
            let debt: i64 = snap
                .accounts
                .iter()
                .filter(|a| loans.contains(&a.account_id))
                .map(|a| a.balance_cents)
                .sum();
            assert_eq!(debt, p.balance_cents, "loan on {}", p.date);
        }

        // asked for by id, an archived account keeps its balance on every day
        let single = v.wealth_snapshot_on(day_ago(1), vec![old_loan]).unwrap();
        assert_eq!(single.accounts[0].balance_cents, -500_000);
    }

    #[test]
    fn manual_loan_replays_repayments_up_to_date_and_marks_missing_before_anchor() {
        let (_dir, v) = open("ws-manual-loan");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d20 = day_ago(20);
        let d10 = day_ago(10);
        let d5 = day_ago(5);
        let d1 = day_ago(1);

        let giro = insert_account(
            &v,
            "Giro",
            AccountKind::Checking,
            "EUR",
            500_000,
            &d1,
            Some(conn),
        );
        let db = v.db().unwrap();
        for (date, amt) in [(&d5, -50_000), (&d1, -50_000)] {
            db.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents, currency, counterparty, purpose)
                 VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', 'Autobank', 'Rate')",
                params![giro, uuid::Uuid::new_v4().to_string(), date, amt],
            )
            .unwrap();
        }
        drop(db);

        let loan = v
            .create_manual_loan(LoanSetup {
                name: "Autokredit".into(),
                original_cents: Some(1_000_000),
                anchor_date: d10.clone(),
                anchor_balance_cents: 500_000,
                interest_rate_ppm: None,
                match_expr: "Autobank".into(),
            })
            .unwrap();

        // Before anchor -> missing!
        let before = v.wealth_snapshot_on(d20, vec![loan]).unwrap();
        assert!(!before.accounts[0].has_data);
        assert_eq!(before.missing_account_ids, vec![loan]);
        assert_eq!(before.accounts[0].balance_cents, 0);

        // On anchor -> anchor balance
        let on_anchor = v.wealth_snapshot_on(d10, vec![loan]).unwrap();
        assert!(on_anchor.accounts[0].has_data);
        assert_eq!(on_anchor.accounts[0].balance_cents, -500_000);

        // On d5 -> 1 payment applied
        let on_d5 = v.wealth_snapshot_on(d5, vec![loan]).unwrap();
        assert!(on_d5.accounts[0].has_data);
        assert_eq!(on_d5.accounts[0].balance_cents, -450_000);

        // On d1 -> 2 payments applied
        let on_d1 = v.wealth_snapshot_on(d1, vec![loan]).unwrap();
        assert!(on_d1.accounts[0].has_data);
        assert_eq!(on_d1.accounts[0].balance_cents, -400_000);
    }

    #[test]
    fn depots_handle_historical_sold_positions_confirmed_zero_missing_and_total_only() {
        let (_dir, v) = open("ws-depots");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();

        let d30 = day_ago(30);
        let d20 = day_ago(20);
        let d15 = day_ago(15);
        let d10 = day_ago(10);
        let d5 = day_ago(5);
        let d1 = day_ago(1);

        // Depot A: fetched on d20 (2 ETFs), fetched on d10 (sold EM ETF), fetched on d5 (confirmed 0!)
        let make_fetch = |date: &str, bal: i64, holdings: Vec<Holding>| FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "dep-a".into(),
                name: "Depot A".into(),
                owner: String::new(),
                iban: String::new(),
                account_number: "dep-a".into(),
                currency: "EUR".into(),
                kind: AccountKind::Brokerage,
                balance_cents: bal,
                balance_date: date.into(),
            }],
            holdings: holdings
                .into_iter()
                .map(|h| RemoteHolding {
                    account_ref: "dep-a".into(),
                    holding: h,
                    ..Default::default()
                })
                .collect(),
            holdings_fetched: vec!["dep-a".into()],
            ..Default::default()
        };

        let world = Holding {
            isin: "IE00B4L5Y983".into(),
            name: "iShares Core MSCI World UCITS ETF".into(),
            quantity: 10.0,
            current_price_cents: 10_000,
            value_cents: 100_000,
            ..Default::default()
        };
        let em = Holding {
            isin: "IE00BKM4GZ66".into(),
            name: "iShares Core MSCI EM IMI UCITS ETF".into(),
            quantity: 5.0,
            current_price_cents: 4_000,
            value_cents: 20_000,
            ..Default::default()
        };

        store_fetch(
            &v,
            ConnectorKind::Comdirect,
            conn,
            make_fetch(&d20, 120_000, vec![world.clone(), em.clone()]),
        )
        .unwrap();
        store_fetch(
            &v,
            ConnectorKind::Comdirect,
            conn,
            make_fetch(
                &d10,
                110_000,
                vec![Holding {
                    value_cents: 110_000,
                    current_price_cents: 11_000,
                    ..world.clone()
                }],
            ),
        )
        .unwrap();
        store_fetch(
            &v,
            ConnectorKind::Comdirect,
            conn,
            make_fetch(&d5, 0, vec![]),
        )
        .unwrap();

        let dep_a = v.list_accounts().unwrap()[0].id;
        // User override on the sold ISIN must still apply historically!
        v.set_asset_class_override("isin:IE00BKM4GZ66".into(), Some(AssetClass::MultiAsset))
            .unwrap();

        // Depot B: total-only import on d20 (no position rows), NEVER fall back to today's holdings!
        let dep_b = insert_account(
            &v,
            "Depot B",
            AccountKind::Brokerage,
            "EUR",
            999_999,
            &d1,
            Some(conn),
        );
        {
            let db = v.db().unwrap();
            db.execute(
                "INSERT INTO holdings(account_id, isin, wkn, name, quantity, current_price_cents, purchase_price_cents, value_cents)
                 VALUES (?1, 'US0378331005', '', 'Apple Inc.', 10, 20000, 10000, 999999)",
                [dep_b],
            )
            .unwrap();
            record_import(
                &db,
                dep_b,
                &[ObservedValue {
                    kind: KIND_TOTAL,
                    position: String::new(),
                    source_ref: String::new(),
                    name: String::new(),
                    currency: "EUR".into(),
                    observed_ms: 1_000,
                    value_date: d20.clone(),
                    value_cents: 75_000,
                }],
            )
            .unwrap();
            crate::depot_values::rebuild(&db, dep_b, None).unwrap();
        }

        // Before first observation (d30): BOTH depots MUST be marked missing, NOT today's values!
        let snap_30 = v.wealth_snapshot_on(d30, vec![]).unwrap();
        let mut missing_30 = snap_30.missing_account_ids.clone();
        missing_30.sort();
        let mut expected_missing = vec![dep_a, dep_b];
        expected_missing.sort();
        assert_eq!(missing_30, expected_missing);
        for a in &snap_30.accounts {
            assert!(!a.has_data);
            assert_eq!(a.balance_cents, 0);
            assert!(a.positions.is_empty());
        }

        // On d15 (carries forward from d20):
        // Depot A: 120_000 with BOTH World and since-sold EM ETF (with user override!),
        // Depot B: 75_000 total-only (unitemized, does NOT leak today's Apple holding!)
        let snap_15 = v.wealth_snapshot_on(d15.clone(), vec![]).unwrap();
        assert!(snap_15.missing_account_ids.is_empty());
        assert_eq!(snap_15.unitemized_depot_ids, vec![dep_b]);
        let sa = snap_15
            .accounts
            .iter()
            .find(|a| a.account_id == dep_a)
            .unwrap();
        assert!(sa.has_data);
        assert!(sa.positions_itemized);
        assert_eq!(sa.balance_cents, 120_000);
        assert_eq!(sa.valuation_date, d20);
        assert_eq!(sa.positions.len(), 2);
        let em_pos = sa
            .positions
            .iter()
            .find(|p| p.isin == "IE00BKM4GZ66")
            .unwrap();
        assert_eq!(em_pos.value_cents, 20_000);
        assert_eq!(em_pos.quantity, Some(5.0));
        assert_eq!(em_pos.price_cents, Some(4_000));
        assert_eq!(em_pos.classification.asset_class, AssetClass::MultiAsset);
        assert_eq!(em_pos.classification.instrument, InstrumentKind::Etf);

        let sb = snap_15
            .accounts
            .iter()
            .find(|a| a.account_id == dep_b)
            .unwrap();
        assert!(sb.has_data);
        assert!(!sb.positions_itemized);
        assert_eq!(sb.balance_cents, 75_000);
        assert!(
            sb.positions.is_empty(),
            "must never fall back to today's holdings"
        );

        // On d10: EM was sold, only World remains
        let snap_10 = v.wealth_snapshot_on(d10, vec![dep_a]).unwrap();
        assert_eq!(snap_10.accounts[0].balance_cents, 110_000);
        assert_eq!(snap_10.accounts[0].positions.len(), 1);
        assert_eq!(snap_10.accounts[0].positions[0].isin, "IE00B4L5Y983");

        // On d1: confirmed 0 from d5 -> has_data = true, balance = 0, positions_itemized = true
        let snap_1 = v.wealth_snapshot_on(d1, vec![dep_a]).unwrap();
        assert!(snap_1.accounts[0].has_data);
        assert!(snap_1.accounts[0].positions_itemized);
        assert_eq!(snap_1.accounts[0].balance_cents, 0);
        assert!(snap_1.accounts[0].positions.is_empty());
        assert!(snap_1.missing_account_ids.is_empty());
        assert!(snap_1.unitemized_depot_ids.is_empty());

        // Verify exact match with `depot_value_history` on d15
        let dhist = v.depot_value_history(vec![dep_a, dep_b], 40).unwrap();
        let pt = dhist.iter().find(|p| p.date == d15).unwrap();
        assert_eq!(pt.value_cents, 120_000 + 75_000);
        assert_eq!(pt.covered_depots, 2);
    }

    #[test]
    fn import_source_vs_fetch_precedence_and_duplicate_rows() {
        let (_dir, v) = open("ws-source-prec");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let dep = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            0,
            &d10,
            Some(conn),
        );
        let db = v.db().unwrap();
        // Import has two rows for the same ISIN on d10 (largest non-zero wins)
        record_import(
            &db,
            dep,
            &[
                ObservedValue {
                    kind: KIND_TOTAL,
                    position: String::new(),
                    source_ref: String::new(),
                    name: String::new(),
                    currency: "EUR".into(),
                    observed_ms: 100,
                    value_date: d10.clone(),
                    value_cents: 50_000,
                },
                ObservedValue {
                    kind: KIND_POSITION,
                    position: "IE00B4L5Y983".into(),
                    source_ref: "1".into(),
                    name: "MSCI World ETF".into(),
                    currency: "EUR".into(),
                    observed_ms: 100,
                    value_date: d10.clone(),
                    value_cents: 10_000,
                },
                ObservedValue {
                    kind: KIND_POSITION,
                    position: "IE00B4L5Y983".into(),
                    source_ref: "2".into(),
                    name: "MSCI World ETF".into(),
                    currency: "EUR".into(),
                    observed_ms: 100,
                    value_date: d10.clone(),
                    value_cents: 50_000,
                },
            ],
        )
        .unwrap();
        crate::depot_values::rebuild(&db, dep, None).unwrap();
        drop(db);

        let snap = v.wealth_snapshot_on(d10, vec![dep]).unwrap();
        assert_eq!(snap.accounts[0].balance_cents, 50_000);
        assert_eq!(snap.accounts[0].positions.len(), 1);
        assert_eq!(snap.accounts[0].positions[0].value_cents, 50_000);
        assert_eq!(snap.accounts[0].positions[0].quantity, None);
        assert_eq!(snap.accounts[0].positions[0].price_cents, None);
    }

    #[test]
    fn tangibles_reconstruct_historical_quantities_values_sales_and_classifications() {
        let (_dir, v) = open("ws-tangibles");
        let acc = v.create_tangible_account("Sachwerte".into()).unwrap();
        let d40 = day_ago(40);
        let d30 = day_ago(30);
        let d20 = day_ago(20);
        let d10 = day_ago(10);
        let d5 = day_ago(5);

        // Manual item with linear interpolation, bought on d30, revalued on d10, sold on d5
        let item_id = v
            .save_asset_item(
                acc,
                None,
                AssetItemSetup {
                    name: "Wohnung".into(),
                    price_source: "manual".into(),
                    weight_grams: 0.0,
                    purity_permille: 1000.0,
                    interpolation: AssetInterpolation::Linear,
                    purchase_date: d30.clone(),
                    quantity: 1.0,
                    purchase_price_cents: Some(10_000_000),
                    start_value_cents: Some(10_000_000),
                    note: String::new(),
                    symbol: String::new(),
                },
            )
            .unwrap();
        v.set_asset_value(item_id, d10.clone(), 12_000_000).unwrap();
        v.set_asset_quantity(item_id, d5.clone(), 0.0).unwrap();

        let uuid: String = v
            .db()
            .unwrap()
            .query_row(
                "SELECT uuid FROM asset_items WHERE id = ?1",
                [item_id],
                |r| r.get(0),
            )
            .unwrap();
        v.set_asset_class_override(format!("asset:{uuid}"), Some(AssetClass::RealEstate))
            .unwrap();

        // Before purchase (d40): 0 €, no items held
        let s40 = v.wealth_snapshot_on(d40, vec![acc]).unwrap();
        assert!(s40.accounts[0].has_data);
        assert_eq!(s40.accounts[0].balance_cents, 0);
        assert!(s40.accounts[0].tangible_items.is_empty());

        // Midpoint (d20): linearly interpolated to 11_000_000, held (even though sold later on d5!)
        let s20 = v.wealth_snapshot_on(d20, vec![acc]).unwrap();
        assert!(s20.accounts[0].has_data);
        assert_eq!(s20.accounts[0].balance_cents, 11_000_000);
        assert_eq!(s20.accounts[0].tangible_items.len(), 1);
        assert!(!s20.accounts[0].tangible_items[0].sold);
        assert_eq!(s20.accounts[0].positions.len(), 1);
        assert_eq!(
            s20.accounts[0].positions[0].classification.asset_class,
            AssetClass::RealEstate
        );
        assert_eq!(
            s20.accounts[0].positions[0].classification.instrument,
            InstrumentKind::DirectHolding
        );

        // After sale (d5): 0 €, sold
        let s5 = v.wealth_snapshot_on(d5, vec![acc]).unwrap();
        assert_eq!(s5.accounts[0].balance_cents, 0);
        assert!(s5.accounts[0].tangible_items.is_empty());
    }

    #[test]
    fn demo_vault_snapshot_matches_balance_and_depot_histories() {
        let (_dir, v) = open("ws-demo");
        v.seed_demo_data().unwrap();
        let accounts = v.list_accounts().unwrap();
        let account = |name: &str| accounts.iter().find(|a| a.name == name).unwrap().id;
        let tangible: HashSet<i64> = v.list_tangible_account_ids().unwrap().into_iter().collect();
        let cash_ids: Vec<i64> = accounts
            .iter()
            .filter(|a| {
                a.in_total
                    && a.currency == "EUR"
                    && matches!(
                        a.kind,
                        AccountKind::Checking
                            | AccountKind::Savings
                            | AccountKind::TimeDeposit
                            | AccountKind::BuildingSavings
                            | AccountKind::Cash
                            | AccountKind::PaymentService
                            | AccountKind::Order
                    )
            })
            .map(|a| a.id)
            .collect();
        let depot_ids: Vec<i64> = accounts
            .iter()
            .filter(|a| {
                a.in_total
                    && a.currency == "EUR"
                    && a.kind == AccountKind::Brokerage
                    && !tangible.contains(&a.id)
            })
            .map(|a| a.id)
            .collect();

        let cash_hist = v.balance_history(cash_ids.clone(), 1600).unwrap();
        let depot_hist = v.depot_value_history(depot_ids.clone(), 1600).unwrap();

        // Check multiple dates including before the Einzeltitel-Depot's first buy (about 1470
        // days ago, the Welt-Depot's about 1680) and before Welt-Depot sold its EM ETF (>60d ago).
        for ago in [1550, 180, 90, 65, 30, 1] {
            let target = day_ago(ago);
            let snap = v.wealth_snapshot_on(target.clone(), vec![]).unwrap();

            let snap_cash: i64 = snap
                .accounts
                .iter()
                .filter(|a| cash_ids.contains(&a.account_id))
                .map(|a| a.balance_cents)
                .sum();
            let ch = cash_hist.iter().find(|p| p.date == target).unwrap();
            assert_eq!(snap_cash, ch.balance_cents, "demo cash mismatch at -{ago}d");

            let snap_depot_sum: i64 = snap
                .accounts
                .iter()
                .filter(|a| depot_ids.contains(&a.account_id) && a.has_data)
                .map(|a| a.balance_cents)
                .sum();
            let snap_depot_covered = snap
                .accounts
                .iter()
                .filter(|a| depot_ids.contains(&a.account_id) && a.has_data)
                .count() as u32;
            let dh = depot_hist.iter().find(|p| p.date == target).unwrap();
            assert_eq!(
                snap_depot_sum, dh.value_cents,
                "demo depot mismatch at -{ago}d"
            );
            assert_eq!(
                snap_depot_covered, dh.covered_depots,
                "demo coverage mismatch at -{ago}d"
            );
            // The demo's gold has no stored price (tests never ask the price API): the
            // Sachwerte account next to its valued house and car is partial, not complete.
            let sachwerte = snap
                .accounts
                .iter()
                .find(|a| tangible.contains(&a.account_id))
                .unwrap();
            assert!(sachwerte.has_data && !sachwerte.positions_complete);
            // the totals cover everything held, so a day with an unreported holding is partial:
            // the Einzeltitel-Depot's gold (bought 1000 days ago, never itemized) and the three
            // weeks without the Welt-Depot's Vanguard ETF
            let mut partial = vec![sachwerte.account_id];
            for a in &snap.accounts {
                let id = a.account_id;
                let without_gold = id == account("Einzeltitel-Depot") && a.has_data && ago < 1000;
                let in_gap = id == account("Welt-Depot ETF")
                    && crate::dates::parse_iso(&a.valuation_date).is_some_and(|d| {
                        (70..=90).contains(&crate::dates::days_between(d, crate::dates::today()))
                    });
                if without_gold || in_gap {
                    partial.push(id);
                }
            }
            let mut found = snap.partially_itemized_depot_ids.clone();
            found.sort_unstable();
            partial.sort_unstable();
            assert_eq!(found, partial, "partially itemized at -{ago}d");

            if ago == 1550 {
                // only the Welt-Depot holds anything yet -> the others must be flagged missing!
                assert_eq!(snap_depot_covered, 1);
                assert!(
                    snap.missing_account_ids
                        .iter()
                        .any(|id| depot_ids.contains(id))
                );
            }
            if ago == 65 {
                // EM ETF sold 60 days ago -> must be present on -65d!
                let has_em = snap
                    .accounts
                    .iter()
                    .flat_map(|a| &a.positions)
                    .any(|p| p.isin == "IE00BKM4GZ66");
                assert!(has_em, "sold EM ETF must appear in snapshot 65 days ago");
            }
        }
        // Reject invalid date
        assert!(v.wealth_snapshot_on("not-a-date".into(), vec![]).is_err());
    }

    #[test]
    fn crypto_account_classifies_direct_crypto_and_respects_incomplete_open_end() {
        let (_dir, v) = open("ws-crypto");
        let cid = v.create_crypto_account("Crypto".into()).unwrap();
        let d10 = day_ago(10);
        let d5 = day_ago(5);
        let d1 = day_ago(1);
        {
            let db = v.db().unwrap();
            // Seed a priced BTC position and historical fetch observation on d10
            db.execute(
                "INSERT INTO crypto_prices(symbol, price_eur, fetched_ms) VALUES ('BTC', 50000.0, 1000)",
                [],
            )
            .unwrap();
        }
        v.save_crypto_position(cid, None, "BTC".into(), 0.5, Some(40_000.0))
            .unwrap();
        {
            let db = v.db().unwrap();
            // Re-stamp the recorded fetch observation to d10 and rebuild
            db.execute(
                "UPDATE depot_observations SET value_date = ?1 WHERE account_id = ?2",
                params![d10, cid],
            )
            .unwrap();
            crate::depot_values::rebuild(&db, cid, None).unwrap();
        }
        // Complete on d5 (carries forward from d10): 25_000 EUR, classified as Crypto / DirectHolding
        let s5 = v.wealth_snapshot_on(d5.clone(), vec![cid]).unwrap();
        assert!(s5.accounts[0].has_data);
        assert_eq!(s5.accounts[0].balance_cents, 2_500_000);
        assert_eq!(s5.accounts[0].positions.len(), 1);
        assert_eq!(
            s5.accounts[0].positions[0].classification.asset_class,
            AssetClass::Crypto
        );
        assert_eq!(
            s5.accounts[0].positions[0].classification.instrument,
            InstrumentKind::DirectHolding
        );

        // Add an unpriced ticker -> crypto account becomes incomplete; after d10 its total is unknown!
        v.save_crypto_position(cid, None, "SOL".into(), 10.0, None)
            .unwrap();
        let s1 = v.wealth_snapshot_on(d1, vec![cid]).unwrap();
        assert!(!s1.accounts[0].has_data);
        assert_eq!(s1.missing_account_ids, vec![cid]);
        // On d10 itself (at/before the last complete point), the historical value is still known!
        let s10 = v.wealth_snapshot_on(d10, vec![cid]).unwrap();
        assert!(s10.accounts[0].has_data);
        assert_eq!(s10.accounts[0].balance_cents, 2_500_000);
    }

    #[test]
    fn partial_itemization_flags_partially_itemized_depot_ids() {
        let (_dir, v) = open("ws-partial-itemization");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let d5 = day_ago(5);
        let dep = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            0,
            &d5,
            Some(conn),
        );
        {
            let db = v.db().unwrap();
            // d10: depot total 100_000, EUR position covers only 60_000 (+ USD position excluded from EUR sums)
            // d5: depot total 100_050, EUR position 100_000 (within rounding tolerance of 100 cents)
            record_import(
                &db,
                dep,
                &[
                    ObservedValue {
                        kind: KIND_TOTAL,
                        position: String::new(),
                        source_ref: String::new(),
                        name: String::new(),
                        currency: "EUR".into(),
                        observed_ms: 100,
                        value_date: d10.clone(),
                        value_cents: 100_000,
                    },
                    ObservedValue {
                        kind: KIND_POSITION,
                        position: "IE00B4L5Y983".into(),
                        source_ref: "1".into(),
                        name: "MSCI World ETF".into(),
                        currency: "EUR".into(),
                        observed_ms: 100,
                        value_date: d10.clone(),
                        value_cents: 60_000,
                    },
                    ObservedValue {
                        kind: KIND_POSITION,
                        position: "US0378331005".into(),
                        source_ref: "2".into(),
                        name: "Apple Inc.".into(),
                        currency: "USD".into(),
                        observed_ms: 100,
                        value_date: d10.clone(),
                        value_cents: 40_000,
                    },
                    ObservedValue {
                        kind: KIND_TOTAL,
                        position: String::new(),
                        source_ref: String::new(),
                        name: String::new(),
                        currency: "EUR".into(),
                        observed_ms: 200,
                        value_date: d5.clone(),
                        value_cents: 100_050,
                    },
                    ObservedValue {
                        kind: KIND_POSITION,
                        position: "IE00B4L5Y983".into(),
                        source_ref: "1".into(),
                        name: "MSCI World ETF".into(),
                        currency: "EUR".into(),
                        observed_ms: 200,
                        value_date: d5.clone(),
                        value_cents: 100_000,
                    },
                ],
            )
            .unwrap();
            crate::depot_values::rebuild(&db, dep, None).unwrap();
        }

        let s10 = v.wealth_snapshot_on(d10, vec![dep]).unwrap();
        assert!(s10.accounts[0].positions_itemized);
        assert!(!s10.accounts[0].positions_complete);
        assert!(s10.unitemized_depot_ids.is_empty());
        assert_eq!(s10.partially_itemized_depot_ids, vec![dep]);
        assert_eq!(s10.accounts[0].positions.len(), 1);

        let s5 = v.wealth_snapshot_on(d5, vec![dep]).unwrap();
        assert!(s5.accounts[0].positions_itemized);
        assert!(s5.accounts[0].positions_complete);
        assert!(s5.partially_itemized_depot_ids.is_empty());
    }

    #[test]
    fn total_only_fetch_falls_back_to_same_day_import_positions() {
        let (_dir, v) = open("ws-fetch-import-fallback");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let dep = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            100_000,
            &d10,
            Some(conn),
        );
        {
            let db = v.db().unwrap();
            // Import has total + position on d10; fetch has total ONLY (no positions) on d10.
            record_import(
                &db,
                dep,
                &[
                    ObservedValue {
                        kind: KIND_TOTAL,
                        position: String::new(),
                        source_ref: String::new(),
                        name: String::new(),
                        currency: "EUR".into(),
                        observed_ms: 100,
                        value_date: d10.clone(),
                        value_cents: 99_000,
                    },
                    ObservedValue {
                        kind: KIND_POSITION,
                        position: "IE00B4L5Y983".into(),
                        source_ref: "1".into(),
                        name: "MSCI World ETF".into(),
                        currency: "EUR".into(),
                        observed_ms: 100,
                        value_date: d10.clone(),
                        value_cents: 100_000,
                    },
                ],
            )
            .unwrap();
            crate::depot_values::record_fetch(&db, dep, None, &[], true, 200).unwrap();
            crate::depot_values::rebuild(&db, dep, None).unwrap();
        }

        let snap = v.wealth_snapshot_on(d10, vec![dep]).unwrap();
        assert_eq!(snap.accounts[0].balance_cents, 100_000, "fetch total wins");
        assert!(snap.accounts[0].positions_itemized);
        assert!(snap.accounts[0].positions_complete);
        assert!(snap.unitemized_depot_ids.is_empty());
        assert_eq!(snap.accounts[0].positions.len(), 1);
        assert_eq!(snap.accounts[0].positions[0].isin, "IE00B4L5Y983");
    }

    #[test]
    fn confirmed_empty_fetch_inventory_never_falls_back_to_import_positions() {
        let (_dir, v) = open("ws-fetch-confirmed-empty");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let dep = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            100_000,
            &d10,
            Some(conn),
        );
        {
            let db = v.db().unwrap();
            // Import has a position on d10; the fetch of the same day delivered its inventory
            // (`Some`), and it was empty, next to a total that is not 0.
            record_import(
                &db,
                dep,
                &[
                    ObservedValue {
                        kind: KIND_TOTAL,
                        position: String::new(),
                        source_ref: String::new(),
                        name: String::new(),
                        currency: "EUR".into(),
                        observed_ms: 100,
                        value_date: d10.clone(),
                        value_cents: 99_000,
                    },
                    ObservedValue {
                        kind: KIND_POSITION,
                        position: "IE00B4L5Y983".into(),
                        source_ref: "1".into(),
                        name: "MSCI World ETF".into(),
                        currency: "EUR".into(),
                        observed_ms: 100,
                        value_date: d10.clone(),
                        value_cents: 100_000,
                    },
                ],
            )
            .unwrap();
            crate::depot_values::record_fetch(&db, dep, Some(&[]), &[], true, 200).unwrap();
            crate::depot_values::rebuild(&db, dep, None).unwrap();
        }

        let snap = v.wealth_snapshot_on(d10, vec![dep]).unwrap();
        assert_eq!(snap.accounts[0].balance_cents, 100_000, "fetch total wins");
        assert!(
            snap.accounts[0].positions.is_empty(),
            "a delivered empty inventory must not borrow the import's positions"
        );
        assert!(!snap.accounts[0].positions_itemized);
        assert!(!snap.accounts[0].positions_complete);
        assert_eq!(snap.unitemized_depot_ids, vec![dep]);
        assert!(snap.partially_itemized_depot_ids.is_empty());
    }

    #[test]
    fn future_dated_bookings_never_count_in_snapshot() {
        let (_dir, v) = open("ws-derived-future");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let d6 = day_ago(6);
        let d5 = day_ago(5);
        let d1 = day_ago(1);
        let today = day_ago(0);
        let tomorrow = day_ago(-1);

        // Offline account: its stored balance is the opening balance plus ALL bookings,
        // tomorrow's included.
        let cash = insert_account(&v, "Bargeld", AccountKind::Cash, "EUR", 0, &today, None);
        insert_tx(&v, cash, &d5, 20_000, "EUR", false);
        insert_tx(&v, cash, &tomorrow, 7_000, "EUR", false);
        v.set_account_opening_balance(cash, Some(10_000), d10.clone())
            .unwrap();
        let stored = v
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.id == cash)
            .unwrap();
        assert!(stored.balance_derived);
        assert_eq!(stored.balance_cents, 37_000);

        // Bank balance of today: a booked row the bank dates tomorrow is no part of it.
        let giro = insert_account(
            &v,
            "Giro",
            AccountKind::Checking,
            "EUR",
            100_000,
            &today,
            Some(conn),
        );
        insert_tx(&v, giro, &d5, -4_000, "EUR", false);
        insert_tx(&v, giro, &tomorrow, 5_000, "EUR", false);

        for (day, cash_cents, giro_cents) in [
            (&d1, 30_000, 100_000),
            (&d5, 30_000, 100_000),
            (&d6, 10_000, 104_000),
            (&d10, 10_000, 104_000),
        ] {
            let snap = v.wealth_snapshot_on(day.clone(), vec![cash, giro]).unwrap();
            let by_id: HashMap<i64, &WealthAccountSnapshot> =
                snap.accounts.iter().map(|a| (a.account_id, a)).collect();
            assert!(by_id[&cash].has_data);
            assert_eq!(
                by_id[&cash].balance_cents, cash_cents,
                "tomorrow's booking must not be part of {day}"
            );
            assert_eq!(
                by_id[&giro].balance_cents, giro_cents,
                "tomorrow's booking must not be added to the bank balance on {day}"
            );
        }
    }

    #[test]
    fn derived_balance_is_unknown_before_its_opening_date() {
        let (_dir, v) = open("ws-derived-opening");
        let d20 = day_ago(20);
        let d11 = day_ago(11);
        let d10 = day_ago(10);
        let d5 = day_ago(5);
        let today = day_ago(0);

        let cash = insert_account(&v, "Bargeld", AccountKind::Cash, "EUR", 0, &today, None);
        insert_tx(&v, cash, &d20, 99_000, "EUR", false); // older than the opening: not counted
        insert_tx(&v, cash, &d10, 20_000, "EUR", false); // on the opening date: counted
        insert_tx(&v, cash, &d5, 5_000, "EUR", false);
        v.set_account_opening_balance(cash, Some(10_000), d10.clone())
            .unwrap();

        for day in [&d20, &d11] {
            let before = v.wealth_snapshot_on(day.clone(), vec![cash]).unwrap();
            assert!(!before.accounts[0].has_data, "unknown on {day}");
            assert_eq!(before.accounts[0].balance_cents, 0);
            assert!(before.accounts[0].valuation_date.is_empty());
            assert_eq!(before.missing_account_ids, vec![cash]);
        }

        let on_opening = v.wealth_snapshot_on(d10.clone(), vec![cash]).unwrap();
        assert!(on_opening.accounts[0].has_data);
        assert_eq!(on_opening.accounts[0].balance_cents, 30_000);
        assert!(on_opening.missing_account_ids.is_empty());
        let later = v.wealth_snapshot_on(d5.clone(), vec![cash]).unwrap();
        assert_eq!(later.accounts[0].balance_cents, 35_000);

        // A cleared opening balance keeps its date in the row but counts no more: the balance
        // is the sum of all bookings again, known on every day.
        v.set_account_opening_balance(cash, None, d10).unwrap();
        let cleared = v.wealth_snapshot_on(d11, vec![cash]).unwrap();
        assert!(cleared.accounts[0].has_data);
        assert_eq!(cleared.accounts[0].balance_cents, 99_000);
        assert!(cleared.missing_account_ids.is_empty());
    }

    #[test]
    fn tangible_account_with_an_unvalued_held_item_is_partial_not_complete() {
        let (_dir, v) = open("ws-tangible-unvalued");
        let acc = v.create_tangible_account("Sachwerte".into()).unwrap();
        let d40 = day_ago(40);
        let d30 = day_ago(30);
        let d20 = day_ago(20);
        let d10 = day_ago(10);
        let d5 = day_ago(5);

        let setup = |name: &str, source: &str, start: Option<i64>| AssetItemSetup {
            name: name.into(),
            price_source: source.into(),
            weight_grams: 31.1034768,
            purity_permille: 1000.0,
            interpolation: AssetInterpolation::Step,
            purchase_date: d30.clone(),
            quantity: 2.0,
            purchase_price_cents: None,
            start_value_cents: start,
            note: String::new(),
            symbol: String::new(),
        };
        let art = v
            .save_asset_item(acc, None, setup("Bild", "manual", Some(50_000)))
            .unwrap();
        let gold = v
            .save_asset_item(acc, None, setup("Goldmünze", "XAU", None))
            .unwrap();
        // the first gold price the vault knows is from d10
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO asset_prices(symbol, date, price_cents) VALUES ('XAU', ?1, 200000)",
                [&d10],
            )
            .unwrap();

        // d20: the picture has a value, the gold has none on or before that day
        let s20 = v.wealth_snapshot_on(d20, vec![acc]).unwrap();
        let a = &s20.accounts[0];
        assert!(a.has_data);
        assert_eq!(a.balance_cents, 100_000, "only the valued item counts");
        assert!(a.positions_itemized);
        assert!(!a.positions_complete, "an unvalued item is not a known 0");
        assert_eq!(s20.partially_itemized_depot_ids, vec![acc]);
        assert!(s20.missing_account_ids.is_empty());
        let pos = |id: i64| {
            a.positions
                .iter()
                .find(|p| p.asset_item_id == Some(id))
                .unwrap()
        };
        assert_eq!(pos(art).price_cents, Some(50_000));
        assert_eq!(pos(gold).price_cents, None, "no price: unknown, not 0");
        assert_eq!(pos(gold).value_cents, 0);
        assert_eq!(pos(gold).quantity, Some(2.0));
        let item = |id: i64| a.tangible_items.iter().find(|i| i.id == id).unwrap();
        assert!(item(gold).value_date.is_empty());
        assert!(!item(art).value_date.is_empty());

        // d5: both are valued, the account is complete again
        let s5 = v.wealth_snapshot_on(d5, vec![acc]).unwrap();
        assert_eq!(s5.accounts[0].balance_cents, 100_000 + 400_000);
        assert!(s5.accounts[0].positions_complete);
        assert!(s5.partially_itemized_depot_ids.is_empty());

        // d40: nothing held yet is a known 0, complete and neither missing nor partial
        let s40 = v.wealth_snapshot_on(d40, vec![acc]).unwrap();
        assert!(s40.accounts[0].has_data);
        assert_eq!(s40.accounts[0].balance_cents, 0);
        assert!(s40.accounts[0].positions_complete);
        assert!(s40.missing_account_ids.is_empty());
        assert!(s40.partially_itemized_depot_ids.is_empty());
    }

    #[test]
    fn zero_total_depot_lists_offsetting_positions_and_is_empty_only_without_rows() {
        let (_dir, v) = open("ws-zero-total");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d5 = day_ago(5);
        let position = |isin: &str, name: &str, quantity: f64, value: i64| Holding {
            isin: isin.into(),
            name: name.into(),
            quantity,
            current_price_cents: 3_000,
            value_cents: value,
            ..Default::default()
        };

        // a long and a short position that cancel out: the bank reports a total of 0
        let hedged = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            0,
            &d5,
            Some(conn),
        );
        // the same total without any position: an empty depot
        let empty = insert_account(
            &v,
            "Leer",
            AccountKind::Brokerage,
            "EUR",
            0,
            &d5,
            Some(conn),
        );
        {
            let db = v.db().unwrap();
            let long = position("IE00B4L5Y983", "MSCI World ETF", 10.0, 30_000);
            let short = position("DE000A0S9GB0", "Short-Zertifikat", -10.0, -30_000);
            crate::depot_values::record_fetch(&db, hedged, Some(&[&long, &short]), &[], true, 100)
                .unwrap();
            crate::depot_values::record_fetch(&db, empty, Some(&[]), &[], true, 100).unwrap();
        }

        let snap = v.wealth_snapshot_on(d5, vec![hedged, empty]).unwrap();
        let by_id: HashMap<i64, &WealthAccountSnapshot> =
            snap.accounts.iter().map(|a| (a.account_id, a)).collect();
        let h = by_id[&hedged];
        assert!(h.has_data);
        assert_eq!(h.balance_cents, 0);
        let mut values: Vec<i64> = h.positions.iter().map(|p| p.value_cents).collect();
        values.sort();
        assert_eq!(values, vec![-30_000, 30_000], "both legs stay visible");
        assert!(h.positions_itemized);
        assert!(h.positions_complete);

        let e = by_id[&empty];
        assert!(e.has_data);
        assert!(e.positions.is_empty());
        assert!(e.positions_itemized, "a confirmed 0 without rows is empty");
        assert!(e.positions_complete);

        assert!(snap.missing_account_ids.is_empty());
        assert!(snap.unitemized_depot_ids.is_empty());
        assert!(snap.partially_itemized_depot_ids.is_empty());
    }

    /// A depot whose bank reports `balance` on `date` (what the next `record_fetch` records).
    fn set_depot_balance(v: &Vault, id: i64, balance: i64, date: &str) {
        v.db()
            .unwrap()
            .execute(
                "UPDATE accounts SET balance_cents = ?1, balance_date = ?2 WHERE id = ?3",
                params![balance, date, id],
            )
            .unwrap();
    }

    fn security(isin: &str, name: &str, quantity: f64, price: i64, value: i64) -> Holding {
        Holding {
            isin: isin.into(),
            name: name.into(),
            quantity,
            current_price_cents: price,
            value_cents: value,
            ..Default::default()
        }
    }

    fn import_day(date: &str, total: i64, isin: &str, value: i64) -> [ObservedValue; 2] {
        [
            ObservedValue {
                kind: KIND_TOTAL,
                position: String::new(),
                source_ref: String::new(),
                name: String::new(),
                currency: "EUR".into(),
                observed_ms: 100,
                value_date: date.into(),
                value_cents: total,
            },
            ObservedValue {
                kind: KIND_POSITION,
                position: isin.into(),
                source_ref: "1".into(),
                name: "MSCI World ETF".into(),
                currency: "EUR".into(),
                observed_ms: 100,
                value_date: date.into(),
                value_cents: value,
            },
        ]
    }

    #[test]
    fn total_only_fetch_with_a_closing_row_still_falls_back_to_import_positions() {
        let (_dir, v) = open("ws-fetch-closing-row");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d11 = day_ago(11);
        let d10 = day_ago(10);
        let dep = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            20_000,
            &d11,
            Some(conn),
        );
        let old = security("IE00BKM4GZ66", "EM ETF", 5.0, 4_000, 20_000);
        {
            let db = v.db().unwrap();
            crate::depot_values::record_fetch(&db, dep, Some(&[&old]), &[], true, 50).unwrap();
            record_import(&db, dep, &import_day(&d10, 99_000, "IE00B4L5Y983", 100_000)).unwrap();
            crate::depot_values::rebuild(&db, dep, None).unwrap();
        }
        // d10: a fetch with an inventory closes the old position (value 0, quantity 0) ...
        set_depot_balance(&v, dep, 0, &d10);
        {
            let db = v.db().unwrap();
            crate::depot_values::record_fetch(
                &db,
                dep,
                Some(&[]),
                &["IE00BKM4GZ66".to_string()],
                true,
                100,
            )
            .unwrap();
        }
        // ... and a later one of the same day reports a total only: it wins.
        set_depot_balance(&v, dep, 100_000, &d10);
        {
            let db = v.db().unwrap();
            crate::depot_values::record_fetch(&db, dep, None, &[], true, 200).unwrap();
        }

        let snap = v.wealth_snapshot_on(d10, vec![dep]).unwrap();
        let a = &snap.accounts[0];
        assert_eq!(a.balance_cents, 100_000, "fetch total wins");
        assert_eq!(a.positions.len(), 1, "the closing row is no position");
        assert_eq!(a.positions[0].isin, "IE00B4L5Y983");
        assert!(a.positions_itemized && a.positions_complete);
        assert!(snap.unitemized_depot_ids.is_empty());
    }

    #[test]
    fn zero_value_holding_with_a_quantity_is_held_and_missing_figures_are_unknown() {
        let (_dir, v) = open("ws-unpriced");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let d5 = day_ago(5);
        let rights = security("FR0000120271", "Bezugsrechte", 5.0, 0, 0);
        // the bank delivered a value but no price (FinTS MT535 stores the price as 0) ...
        let unpriced = security("IE00B4L5Y983", "MSCI World ETF", 10.0, 0, 50_000);
        // ... or no quantity
        let uncounted = security("IE00BKM4GZ66", "EM ETF", 0.0, 4_000, 20_000);
        let dep = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            70_000,
            &d10,
            Some(conn),
        );
        let keys: Vec<String> = [&rights, &unpriced, &uncounted]
            .iter()
            .map(|h| h.isin.clone())
            .collect();
        {
            let db = v.db().unwrap();
            crate::depot_values::record_fetch(
                &db,
                dep,
                Some(&[&rights, &unpriced, &uncounted]),
                &[],
                true,
                100,
            )
            .unwrap();
        }
        let s10 = v.wealth_snapshot_on(d10.clone(), vec![dep]).unwrap();
        let a = &s10.accounts[0];
        let pos = |isin: &str| a.positions.iter().find(|p| p.isin == isin).unwrap();
        assert_eq!(
            a.positions.len(),
            3,
            "the rights worth 0 are held, not sold"
        );
        assert_eq!(pos("FR0000120271").value_cents, 0);
        assert_eq!(pos("FR0000120271").quantity, Some(5.0));
        assert_eq!(pos("FR0000120271").price_cents, None, "no price, not 0,00");
        assert_eq!(pos("IE00B4L5Y983").value_cents, 50_000);
        assert_eq!(pos("IE00B4L5Y983").quantity, Some(10.0));
        assert_eq!(
            pos("IE00B4L5Y983").price_cents,
            None,
            "a price of 0 was not delivered"
        );
        assert_eq!(pos("IE00BKM4GZ66").price_cents, Some(4_000));
        assert_eq!(
            pos("IE00BKM4GZ66").quantity,
            None,
            "a quantity of 0 was not delivered"
        );
        assert!(a.positions_itemized && a.positions_complete);

        // d5: everything but the rights is sold; the depot is worth 0 and still holds them
        set_depot_balance(&v, dep, 0, &d5);
        {
            let db = v.db().unwrap();
            crate::depot_values::record_fetch(&db, dep, Some(&[&rights]), &keys, true, 200)
                .unwrap();
        }
        let s5 = v.wealth_snapshot_on(d5, vec![dep]).unwrap();
        let a = &s5.accounts[0];
        assert!(a.has_data);
        assert_eq!(a.balance_cents, 0);
        assert_eq!(a.positions.len(), 1);
        assert_eq!(a.positions[0].isin, "FR0000120271");
        assert_eq!(a.positions[0].quantity, Some(5.0));
        assert_eq!(a.positions[0].price_cents, None);
        assert!(a.positions_itemized && a.positions_complete);
        assert!(s5.unitemized_depot_ids.is_empty());
        assert!(s5.partially_itemized_depot_ids.is_empty());
    }

    #[test]
    fn card_open_amount_leaves_out_a_purchase_dated_tomorrow_in_snapshot() {
        let (_dir, v) = open("ws-card-future");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d4 = day_ago(4);
        let d3 = day_ago(3);
        let d1 = day_ago(1);
        let today = day_ago(0);
        let tomorrow = day_ago(-1);
        let card = insert_account(
            &v,
            "Karte",
            AccountKind::CreditCard,
            "EUR",
            0,
            &today,
            Some(conn),
        );
        insert_tx(&v, card, &d3, -2_000, "EUR", false);
        insert_tx(&v, card, &tomorrow, -5_000, "EUR", false);
        for (day, expected) in [(&today, -2_000), (&d1, -2_000), (&d3, -2_000), (&d4, 0)] {
            let snap = v.wealth_snapshot_on(day.clone(), vec![card]).unwrap();
            assert_eq!(
                snap.accounts[0].balance_cents, expected,
                "tomorrow's purchase must not show on {day}"
            );
        }
    }

    #[test]
    fn small_depot_missing_small_position_is_marked_incomplete() {
        let (_dir, v) = open("ws-small-depot-tolerance");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        // Small depot: total 2.00 €, only one 1.20 € position recorded (missing a 0.80 € position).
        // With a flat 1.00 € tolerance this would falsely appear complete; scaled tolerance catches it.
        let dep = insert_account(
            &v,
            "Kleines Depot",
            AccountKind::Brokerage,
            "EUR",
            200,
            &d10,
            Some(conn),
        );
        {
            let db = v.db().unwrap();
            record_import(&db, dep, &import_day(&d10, 200, "IE00B4L5Y983", 120)).unwrap();
            crate::depot_values::rebuild(&db, dep, None).unwrap();
        }
        let snap = v.wealth_snapshot_on(d10, vec![dep]).unwrap();
        let a = &snap.accounts[0];
        assert!(a.has_data);
        assert!(a.positions_itemized);
        assert!(
            !a.positions_complete,
            "missing 0.80 € out of 2.00 € must not pass as complete"
        );
        assert_eq!(snap.partially_itemized_depot_ids, vec![dep]);
    }

    #[test]
    fn confirmed_total_of_zero_restates_unchanged_positions_it_still_holds() {
        let (_dir, v) = open("ws-restated");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let dep = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            10_000,
            &d10,
            Some(conn),
        );
        let rights = security("FR0000120271", "Bezugsrechte", 5.0, 0, 0);
        let world = security("IE00B4L5Y983", "MSCI World ETF", 1.0, 10_000, 10_000);
        {
            let db = v.db().unwrap();
            crate::depot_values::record_fetch(&db, dep, Some(&[&rights, &world]), &[], true, 100)
                .unwrap();
        }
        // later that day the ETF is sold; the rights are unchanged and the total is 0 now
        set_depot_balance(&v, dep, 0, &d10);
        {
            let db = v.db().unwrap();
            let previous = ["FR0000120271".to_string(), "IE00B4L5Y983".to_string()];
            crate::depot_values::record_fetch(&db, dep, Some(&[&rights]), &previous, true, 200)
                .unwrap();
        }
        let snap = v.wealth_snapshot_on(d10, vec![dep]).unwrap();
        let a = &snap.accounts[0];
        assert_eq!(a.balance_cents, 0);
        assert_eq!(a.positions.len(), 1, "the unchanged rights are still held");
        assert_eq!(a.positions[0].isin, "FR0000120271");
        assert_eq!(a.positions[0].quantity, Some(5.0));
        assert!(a.positions_itemized && a.positions_complete);
    }

    #[test]
    fn a_price_is_known_only_when_it_was_delivered() {
        let (_dir, v) = open("ws-delivered-price");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        let d10 = day_ago(10);
        let today = day_ago(0);
        // FinTS: 100 units worth 0,75 € and no price. A price of 0 would look like a quote
        // below one cent, but none was delivered.
        let dep = insert_account(
            &v,
            "Depot",
            AccountKind::Brokerage,
            "EUR",
            75,
            &d10,
            Some(conn),
        );
        let penny = security("US0000000001", "Pennystock", 100.0, 0, 75);
        {
            let db = v.db().unwrap();
            crate::depot_values::record_fetch(&db, dep, Some(&[&penny]), &[], true, 100).unwrap();
        }
        let position = |v: &Vault| {
            v.wealth_snapshot_on(d10.clone(), vec![dep])
                .unwrap()
                .accounts[0]
                .positions[0]
                .clone()
        };
        assert_eq!(position(&v).price_cents, None);
        assert_eq!(position(&v).quantity, Some(100.0));
        // a row with NULL price reads the same
        v.db()
            .unwrap()
            .execute(
                "UPDATE depot_observations SET price_cents = NULL WHERE account_id = ?1 AND kind = 'position'",
                [dep],
            )
            .unwrap();
        assert_eq!(position(&v).price_cents, None);

        // Crypto: one token quoted at 0,001 €. Value and price round to 0 cents, but the quote
        // was delivered.
        let cid = v.create_crypto_account("Crypto".into()).unwrap();
        v.db()
            .unwrap()
            .execute(
                "INSERT INTO crypto_prices(symbol, price_eur, fetched_ms) VALUES ('SHIB', 0.001, 1000)",
                [],
            )
            .unwrap();
        v.save_crypto_position(cid, None, "SHIB".into(), 1.0, None)
            .unwrap();
        let snap = v.wealth_snapshot_on(today, vec![cid]).unwrap();
        let a = &snap.accounts[0];
        assert!(a.has_data);
        assert_eq!(a.balance_cents, 0);
        assert_eq!(
            a.positions.len(),
            1,
            "a token worth less than a cent is held"
        );
        assert_eq!(a.positions[0].value_cents, 0);
        assert_eq!(a.positions[0].quantity, Some(1.0));
        assert_eq!(
            a.positions[0].price_cents,
            Some(0),
            "a delivered quote below one cent"
        );
    }

    #[test]
    fn rejects_future_and_malformed_dates() {
        let (_dir, v) = open("ws-date-validation");
        let tomorrow = crate::dates::iso(crate::dates::today() + crate::dates::days(1));
        assert!(v.wealth_snapshot_on(tomorrow, vec![]).is_err());
        assert!(
            v.wealth_snapshot_on("2026-01-01T12:00:00".into(), vec![])
                .is_err()
        );
        assert!(v.wealth_snapshot_on("2026-1-1".into(), vec![]).is_err());
        assert!(v.wealth_snapshot_on("2026-02-30".into(), vec![]).is_err());
        assert!(v.wealth_snapshot_on("+026-01-05".into(), vec![]).is_err());
    }

    #[test]
    fn unknown_balance_keeps_non_depot_out_of_wealth_snapshot() {
        let (_dir, v) = open("ws-unknown-balance");
        let conn = v
            .add_bank_connection(ConnectorKind::Comdirect, String::new(), "u".into())
            .unwrap();
        store_fetch(
            &v,
            ConnectorKind::Comdirect,
            conn,
            FetchResult {
                accounts: vec![RemoteAccount {
                    external_ref: "save-unknown".into(),
                    name: "Sparkonto".into(),
                    owner: String::new(),
                    iban: String::new(),
                    account_number: "save-unknown".into(),
                    currency: "EUR".into(),
                    kind: AccountKind::Savings,
                    balance_cents: 0,
                    balance_date: String::new(),
                }],
                balances_unknown: vec!["save-unknown".into()],
                ..Default::default()
            },
        )
        .unwrap();
        let snap = v.wealth_snapshot_on(day_ago(0), vec![]).unwrap();
        assert_eq!(snap.accounts.len(), 1);
        assert!(
            !snap.accounts[0].has_data,
            "unknown balance must not claim data"
        );
        assert_eq!(snap.accounts[0].balance_cents, 0);
        assert!(snap.accounts[0].valuation_date.is_empty());
        assert_eq!(snap.missing_account_ids, vec![snap.accounts[0].account_id]);
    }
}
