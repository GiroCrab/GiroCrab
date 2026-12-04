//! Depot positions the user keeps by hand (#867): an ETF at a broker GiroCrab
//! is not connected to, a share from an inheritance, a fund held at a bank
//! whose interface is not supported.
//!
//! A manual depot is a securities depot without a bank connection
//! (`kind = 'brokerage'`, `external_ref = "manual-<uuid>"`), exactly like a
//! crypto holding ([`crate::crypto`]). Its positions (ISIN, quantity, purchase
//! price per unit) live in `manual_positions` and travel with the vault merge
//! (newest edit wins, soft deletes).
//!
//! Nothing is fetched from the internet for the valuation: the price of a
//! position is the price **the same ISIN has in a connected depot**. Every
//! fetch that stores such a position also prices the manual one
//! ([`apply_prices`]`). Where no connection knows the ISIN, the price entered
//! by hand stays. So a manual depot follows the value of a connected one
//! without a second, separate price feed.
//!
//! After every change ([`materialize`]) the positions are written into
//! `holdings` and the account balance, and the depot value history records them
//! like a bank fetch. So the rest of the app sees an ordinary depot: positions,
//! gain, composition and net worth.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use crate::asset_classification::normalized_isin;
use crate::dates::{now_ms, today_iso};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::{AccountKind, Holding};
use crate::schema::has_table;
use crate::vault::Vault;

/// Schema step 57 (#867): positions of a depot without a bank connection.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS manual_positions (
    id                   INTEGER PRIMARY KEY,
    uuid                 TEXT    NOT NULL UNIQUE,     -- identity across devices (vault merge)
    account_id           INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    isin                 TEXT    NOT NULL,            -- normalized, upper case
    name                 TEXT    NOT NULL DEFAULT '', -- as the user or a depot names it
    quantity             REAL    NOT NULL,
    purchase_price_cents INTEGER,                     -- per unit in EUR; NULL = unknown
    price_cents          INTEGER,                     -- last known EUR price per unit
    price_ms             INTEGER,                     -- when that price was taken
    price_source         TEXT    NOT NULL DEFAULT '', -- depot that gave it, empty = entered by hand
    changed_ms           INTEGER NOT NULL DEFAULT 0,  -- last edit (vault merge: newest wins)
    deleted_ms           INTEGER                      -- soft delete, so a merge can't bring it back
);
CREATE INDEX IF NOT EXISTS manual_positions_account ON manual_positions(account_id);
CREATE INDEX IF NOT EXISTS manual_positions_isin ON manual_positions(isin, deleted_ms);
";

const EXTERNAL_REF_PREFIX: &str = "manual-";
const MAX_NAME_CHARS: usize = 100;
/// More than any share of a fund a person holds; keeps quantity × price in range.
const MAX_QUANTITY: f64 = 1e12;
/// The largest value of one position (10 trillion EUR), as in [`crate::crypto`].
const MAX_VALUE_CENTS: i64 = 1_000_000_000_000_000;

/// A position of a manual depot, with its last known price.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ManualPosition {
    pub isin: String,
    pub name: String,
    pub quantity: f64,
    /// Per unit in EUR cents; `None` = unknown.
    pub purchase_price_cents: Option<i64>,
    /// EUR per unit; `None` = no price yet.
    pub price_cents: Option<i64>,
    /// When that price was taken, also when it is not usable.
    pub price_ms: Option<i64>,
    /// The depot the price came from; "" = entered by hand.
    pub price_source: String,
    /// Quantity × price in EUR cents; 0 without a price.
    pub value_cents: i64,
}

pub(crate) fn is_manual(conn: &Connection, account_id: i64) -> CoreResult<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM accounts WHERE id = ?1 AND connection_id IS NULL AND external_ref LIKE 'manual-%'
                AND kind = 'brokerage' AND deleted_ms IS NULL",
            [account_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn require_manual(conn: &Connection, account_id: i64) -> CoreResult<()> {
    if is_manual(conn, account_id)? {
        Ok(())
    } else {
        Err(CoreError::NotFound {
            what: trf("Manuelles Depot {0}", &[&account_id]),
        })
    }
}

/// The name of a position: trimmed, with the length the depot views allow.
fn trimmed_name(raw: &str) -> CoreResult<String> {
    let name = raw.trim();
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(CoreError::invalid(trf(
            "Der Name ist zu lang (höchstens {0} Zeichen).",
            &[&MAX_NAME_CHARS],
        )));
    }
    Ok(name.to_string())
}

/// A price is only usable within the range cents can hold; a price entered by
/// hand beyond that is refused, a depot price simply counts as none.
fn valid_price(cents: i64) -> bool {
    cents > 0 && cents <= MAX_VALUE_CENTS / 100
}

fn value_cents(quantity: f64, price_cents: i64) -> CoreResult<i64> {
    let v = (quantity * price_cents as f64).round();
    if v.is_finite() && v.abs() <= MAX_VALUE_CENTS as f64 {
        Ok(v as i64)
    } else {
        Err(too_large())
    }
}

fn too_large() -> CoreError {
    CoreError::invalid(tr("Der Wert des Bestands ist zu groß."))
}

/// Two devices that each added the same ISIN to an account hold two live
/// positions after a merge; the newest row per account and ISIN is the one
/// every device shows (see [`crate::crypto::NEWEST_OF_TICKER`] for the same
/// reasoning).
const NEWEST_OF_ISIN: &str = "NOT EXISTS (
    SELECT 1 FROM manual_positions o
     WHERE o.account_id = manual_positions.account_id AND o.isin = manual_positions.isin
       AND o.id <> manual_positions.id
       AND (o.changed_ms, o.uuid) > (manual_positions.changed_ms, manual_positions.uuid))";

/// The live position `isin` of `account_id` (the newest, see [`NEWEST_OF_ISIN`]).
fn position_id(conn: &Connection, account_id: i64, isin: &str) -> CoreResult<i64> {
    conn.query_row(
        &format!(
            "SELECT id FROM manual_positions WHERE account_id = ?1 AND isin = ?2 AND deleted_ms IS NULL
                AND {NEWEST_OF_ISIN}"
        ),
        params![account_id, isin],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| CoreError::NotFound {
        what: tr("Depotposition").into(),
    })
}

/// The user edits or deletes the position `id`: other live positions of its
/// ISIN (merged in from another device) are retired with it.
fn retire_twins(conn: &Connection, id: i64) -> CoreResult<()> {
    conn.execute(
        "UPDATE manual_positions SET deleted_ms = ?2
          WHERE deleted_ms IS NULL AND id <> ?1
            AND (account_id, isin) = (SELECT account_id, isin FROM manual_positions WHERE id = ?1)",
        params![id, now_ms()],
    )?;
    Ok(())
}

fn load(conn: &Connection, account_id: i64) -> CoreResult<Vec<ManualPosition>> {
    let mut st = conn.prepare(&format!(
        "SELECT isin, name, quantity, purchase_price_cents, price_cents, price_ms, price_source
           FROM manual_positions
          WHERE account_id = ?1 AND deleted_ms IS NULL AND {NEWEST_OF_ISIN} ORDER BY name, isin"
    ))?;
    let rows = st.query_map([account_id], |r| {
        let isin: String = r.get(0)?;
        let name: String = r.get(1)?;
        Ok(ManualPosition {
            isin: isin.clone(),
            // an unnamed position is called by its ISIN, like the depot table shows it
            name: if name.is_empty() { isin } else { name },
            quantity: r.get(2)?,
            purchase_price_cents: r.get(3)?,
            price_cents: r.get(4)?,
            price_ms: r.get(5)?,
            price_source: r.get(6)?,
            value_cents: 0,
        })
    })?;
    let mut out: Vec<ManualPosition> = rows.collect::<Result<_, _>>()?;
    for p in &mut out {
        match p
            .price_cents
            .filter(|price| valid_price(*price))
            .map(|price| value_cents(p.quantity, price))
        {
            Some(Ok(v)) => p.value_cents = v,
            _ => p.price_cents = None,
        }
    }
    Ok(out)
}

/// The newest EUR price of `isin` in a connected depot: cents, when it was
/// fetched, the connection reporting it, and the name that depot uses. A depot
/// in another currency is not used — its price is in that currency
/// (multi-currency rule #569).
pub(crate) fn depot_price(conn: &Connection, isin: &str) -> CoreResult<Option<DepotPrice>> {
    Ok(conn.query_row(
        "SELECT h.current_price_cents, COALESCE(a.last_fetch_unix, 0) * 1000, COALESCE(bc.display_name, a.name), h.name
           FROM holdings h
           JOIN accounts a ON a.id = h.account_id
           LEFT JOIN bank_connections bc ON bc.id = a.connection_id
          WHERE upper(h.isin) = ?1 AND a.connection_id IS NOT NULL AND a.deleted_ms IS NULL
            AND a.kind = 'brokerage' AND a.currency = 'EUR' AND h.current_price_cents > 0
          ORDER BY COALESCE(a.last_fetch_unix, 0) DESC, a.id
          LIMIT 1",
        [isin],
        |r| Ok(DepotPrice {
            price_cents: r.get(0)?,
            fetched_ms: r.get(1)?,
            source: r.get(2)?,
            name: r.get(3)?,
        }),
    )
    .optional()?)
}

/// What a connected depot reports for one ISIN, see [`depot_price`]. `fetched_ms`
/// is the millisecond stamp of that depot's last fetch.
pub(crate) struct DepotPrice {
    price_cents: i64,
    fetched_ms: i64,
    source: String,
    name: String,
}

/// Writes the positions of the manual depot `account_id` into `holdings` and
/// its balance, and records them in the depot value history like a fetch.
///
/// `fresh` (after prices from a connected depot): only these ISINs got a new
/// price, so the history records only their positions and a total only when
/// every position is among them — a price taken earlier is no observation of
/// today. An empty set (a vault merge, a hand-entered price) records nothing.
pub(crate) fn materialize(
    conn: &Connection,
    account_id: i64,
    fresh: Option<&HashSet<String>>,
) -> CoreResult<()> {
    if !is_manual(conn, account_id)? {
        return Ok(());
    }
    let positions = load(conn, account_id)?;
    let held: HashSet<String> = positions
        .iter()
        .filter_map(|p| crate::depot_values::observations::position_key(&p.isin, &p.name))
        .collect();
    let previous: Vec<String> = crate::depot_values::positions::held_keys(conn, account_id)?
        .into_iter()
        .filter(|k| !held.contains(k))
        .collect();
    let holdings: Vec<Holding> = positions
        .iter()
        .map(|p| {
            Ok(Holding {
                isin: p.isin.clone(),
                name: if p.name.is_empty() {
                    p.isin.clone()
                } else {
                    p.name.clone()
                },
                quantity: p.quantity,
                current_price_cents: p.price_cents.unwrap_or(0),
                purchase_price_cents: p.purchase_price_cents.unwrap_or(0),
                value_cents: p.value_cents,
                ..Default::default()
            })
        })
        .collect::<CoreResult<_>>()?;
    conn.execute("DELETE FROM holdings WHERE account_id = ?1", [account_id])?;
    for h in &holdings {
        conn.execute(
            "INSERT INTO holdings(account_id, isin, wkn, name, quantity, current_price_cents, purchase_price_cents, value_cents)
             VALUES (?1, ?2, '', ?3, ?4, ?5, ?6, ?7)",
            params![account_id, h.isin, h.name, h.quantity, h.current_price_cents, h.purchase_price_cents, h.value_cents],
        )?;
    }
    let total = positions
        .iter()
        .try_fold(0i64, |sum, p| sum.checked_add(p.value_cents))
        .ok_or_else(too_large)?;
    conn.execute(
        "UPDATE accounts SET balance_cents = ?1, balance_date = ?2 WHERE id = ?3",
        params![total, today_iso(), account_id],
    )?;
    if fresh.is_some_and(|f| f.is_empty()) {
        return Ok(()); // a vault merge: no observation of its own, not even a closing total
    }
    let observed_now =
        |p: &ManualPosition| p.price_cents.is_some() && fresh.is_none_or(|f| f.contains(&p.isin));
    let priced: Vec<&Holding> = holdings
        .iter()
        .zip(&positions)
        .filter(|(_, p)| observed_now(p))
        .map(|(h, _)| h)
        .collect();
    let all_observed = positions.iter().all(observed_now);
    // a price handover sells nothing: a position left out of `priced` is not closed
    let previous = if fresh.is_some() {
        Vec::new()
    } else {
        previous
    };
    let last: Option<i64> = conn.query_row(
        "SELECT MAX(observed_ms) FROM depot_observations WHERE account_id = ?1",
        [account_id],
        |r| r.get(0),
    )?;
    let observed = now_ms().max(last.map_or(0, |l| l + 1));
    crate::depot_values::record_fetch(
        conn,
        account_id,
        Some(priced.as_slice()),
        &previous,
        all_observed,
        observed,
    )
}

/// A depot fetch stored these positions: (ISIN, EUR price per unit, the name the
/// depot uses, the connection it came from). Every manual position of the same
/// ISIN gets that price, and the depot's name when the user left the position
/// unnamed. Returns how many manual positions were priced.
pub(crate) fn apply_prices(
    conn: &Connection,
    fetched: &[(String, i64, String, String)],
) -> CoreResult<u32> {
    if fetched.is_empty() {
        return Ok(0);
    }
    // no manual depot: the fetch does not touch anything
    if conn
        .query_row(
            "SELECT 1 FROM manual_positions WHERE deleted_ms IS NULL LIMIT 1",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_none()
    {
        return Ok(0);
    }
    let now = now_ms();
    let mut fresh = HashSet::new();
    let mut updated = 0u32;
    for (isin, price, label, source) in fetched {
        if !valid_price(*price) {
            continue;
        }
        let taken: Vec<i64> = conn
            .prepare(&format!(
                "UPDATE manual_positions SET price_cents = ?2, price_ms = ?3, price_source = ?4,
                            name = CASE WHEN name = '' THEN ?5 ELSE name END
              WHERE isin = ?1 AND deleted_ms IS NULL AND {NEWEST_OF_ISIN}
                    AND quantity * ?2 <= {MAX_VALUE_CENTS}
              RETURNING account_id"
            ))?
            .query_map(params![isin, price, now, source, label], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        if !taken.is_empty() {
            updated += taken.len() as u32;
            fresh.insert(isin.clone());
        }
    }
    if fresh.is_empty() {
        return Ok(0);
    }
    let accounts: Vec<i64> = conn
        .prepare(&format!(
            "SELECT DISTINCT account_id FROM manual_positions
              WHERE deleted_ms IS NULL AND isin IN (SELECT value FROM json_each(?1)) AND {NEWEST_OF_ISIN}"
        ))?
        .query_map([serde_json::to_string(&fresh)?], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for id in &accounts {
        materialize(conn, *id, Some(&fresh))?;
    }
    Ok(updated)
}

fn isin_of(raw: &str) -> CoreResult<String> {
    normalized_isin(raw).ok_or_else(|| {
        CoreError::invalid(tr(
            "Bitte eine gültige ISIN angeben (12 Zeichen, z. B. IE00BK5BQT80).",
        ))
    })
}

/// Ids of all manual depots.
fn manual_account_ids(conn: &Connection) -> CoreResult<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT id FROM accounts WHERE connection_id IS NULL AND external_ref LIKE 'manual-%'
            AND kind = 'brokerage' AND deleted_ms IS NULL ORDER BY id",
    )?;
    let rows = st.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Takes over positions from an attached vault (`other`): by uuid, the newer
/// edit wins, soft deletes travel along (on equal stamps a deletion wins, then
/// the larger values, and last the fresher quote — a fetched price does not bump
/// the edit stamp — so both devices agree). Then the manual depots the merge
/// changed are written again; an untouched one keeps its state, so a merge
/// records no valuation of its own.
pub(crate) fn merge_attached(conn: &Connection, acc_map: &HashMap<i64, i64>) -> CoreResult<()> {
    if !has_table(conn, "other", "manual_positions")? {
        return Ok(());
    }
    let rows: Vec<(i64, i64)> = conn
        .prepare("SELECT id, account_id FROM other.manual_positions")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut touched: HashSet<i64> = HashSet::new();
    for (oid, oacc) in rows {
        let Some(acc) = acc_map.get(&oacc) else {
            continue;
        };
        let n = conn.execute(
            "INSERT INTO manual_positions(uuid, account_id, isin, name, quantity, purchase_price_cents,
                                        price_cents, price_ms, price_source, changed_ms, deleted_ms)
             SELECT uuid, ?2, isin, name, quantity, purchase_price_cents,
                    price_cents, price_ms, price_source, changed_ms, deleted_ms
               FROM other.manual_positions WHERE id = ?1
             ON CONFLICT(uuid) DO UPDATE SET isin = excluded.isin, name = excluded.name,
                    quantity = excluded.quantity, purchase_price_cents = excluded.purchase_price_cents,
                    price_cents = excluded.price_cents, price_ms = excluded.price_ms,
                    price_source = excluded.price_source,
                    changed_ms = excluded.changed_ms, deleted_ms = excluded.deleted_ms
              WHERE excluded.changed_ms > manual_positions.changed_ms
                 OR (excluded.changed_ms = manual_positions.changed_ms
                     AND (excluded.deleted_ms IS NOT NULL, excluded.quantity,
                          IFNULL(excluded.purchase_price_cents, -1), excluded.isin,
                          IFNULL(excluded.price_ms, -1))
                       > (manual_positions.deleted_ms IS NOT NULL, manual_positions.quantity,
                          IFNULL(manual_positions.purchase_price_cents, -1), manual_positions.isin,
                          IFNULL(manual_positions.price_ms, -1)))",
            params![oid, acc],
        )?;
        if n > 0 {
            touched.insert(*acc);
        }
    }
    // positions and balance follow the merged data; the history does not record
    // them again: the device that made the change recorded it, and its
    // observations come along with the merge
    let nothing_fresh = HashSet::new();
    for id in manual_account_ids(conn)? {
        if touched.contains(&id) {
            materialize(conn, id, Some(&nothing_fresh))?;
        }
    }
    Ok(())
}

#[uniffi::export]
impl Vault {
    /// Creates an empty manual depot (a depot without a bank connection).
    /// An empty name becomes "Depot". Returns the account id.
    pub fn create_manual_depot(&self, name: String) -> Result<i64, CoreError> {
        let name = name.trim();
        let name = if name.is_empty() { "Depot" } else { name };
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(CoreError::invalid(trf(
                "Der Name ist zu lang (höchstens {0} Zeichen).",
                &[&MAX_NAME_CHARS],
            )));
        }
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let (group, sym, order) = crate::connectors::group_for(AccountKind::Brokerage);
        let gid = Vault::ensure_group(&tx, group, sym, order)?;
        tx.execute(
            "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, sf_symbol, balance_date, sort_order)
             VALUES (NULL, ?1, ?2, ?3, 'brokerage', 'chart.line.uptrend.xyaxis', ?4,
                     (SELECT IFNULL(MAX(sort_order),0)+1 FROM accounts))",
            params![gid, format!("{EXTERNAL_REF_PREFIX}{}", uuid::Uuid::new_v4()), name, today_iso()],
        )?;
        let id = tx.last_insert_rowid();
        crate::user_groups::place_new_account(&tx, id)?;
        tx.commit()?;
        Ok(id)
    }

    /// Ids of all manual depots.
    pub fn list_manual_depot_ids(&self) -> Result<Vec<i64>, CoreError> {
        manual_account_ids(&*self.db()?)
    }

    /// The positions of a manual depot, by ISIN.
    pub fn list_manual_positions(&self, account_id: i64) -> Result<Vec<ManualPosition>, CoreError> {
        let db = self.db()?;
        require_manual(&db, account_id)?;
        load(&db, account_id)
    }

    /// Takes the last price every connected depot reported and prices all manual
    /// positions whose ISIN one of them holds. Nothing is fetched; the stored
    /// depot prices are used. Returns the number of positions that were priced.
    pub fn refresh_manual_prices(&self) -> Result<u32, CoreError> {
        let db = self.db()?;
        // one quote per ISIN: the newest EUR price a connected depot reported. Taking
        // every depot row would let the row order decide which of two depots prices
        // the same security.
        let isins: Vec<String> = db
            .prepare("SELECT DISTINCT isin FROM manual_positions WHERE deleted_ms IS NULL")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let quoted: Vec<(String, i64, String, String)> = isins
            .into_iter()
            .filter_map(|isin| {
                depot_price(&db, &isin)
                    .ok()
                    .flatten()
                    .map(|p| (isin, p.price_cents, p.name, p.source))
            })
            .collect();
        let tx = db.unchecked_transaction()?;
        let updated = apply_prices(&tx, &quoted)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Adds a position (`previous_isin` = None) or changes the one held under
    /// `previous_isin`. An ISIN is held once per depot. The price of a new or
    /// changed quantity comes from a connected depot holding the same ISIN;
    /// without one, `price_cents` (entered by hand) is used.
    pub fn save_manual_position(
        &self,
        account_id: i64,
        previous_isin: Option<String>,
        isin: String,
        name: String,
        quantity: f64,
        purchase_price_cents: Option<i64>,
        price_cents: Option<i64>,
    ) -> Result<(), CoreError> {
        let isin = isin_of(&isin)?;
        if !quantity.is_finite() || quantity <= 0.0 {
            return Err(CoreError::invalid(tr(
                "Die Stückzahl muss größer als 0 sein.",
            )));
        }
        if quantity > MAX_QUANTITY {
            return Err(too_large());
        }
        if purchase_price_cents.is_some_and(|c| c < 0) {
            return Err(CoreError::invalid(tr(
                "Der Einstandskurs darf nicht negativ sein.",
            )));
        }
        // 0 means unknown, as everywhere for depot positions (`holdings.purchase_price_cents`)
        let purchase_price_cents = purchase_price_cents.filter(|c| *c > 0);
        if let Some(c) = purchase_price_cents {
            value_cents(quantity, c)?;
        }
        let known: Option<DepotPrice> = {
            let db = self.db()?;
            depot_price(&db, &isin)?
        }
        .filter(|p| valid_price(p.price_cents));
        // no name entered: the name the depot uses for this ISIN. A depot name longer
        // than the field allows is not the user's fault, so the ISIN names the position.
        let name = match (name.trim(), &known) {
            ("", Some(p)) => trimmed_name(&p.name).unwrap_or_else(|_| isin.clone()),
            (n, _) => trimmed_name(n)?,
        };
        // what a depot reports wins over what the user typed
        let (source, price_ms, new_price) = match known {
            Some(p) => (p.source, p.fetched_ms, Some(p.price_cents)),
            None => (String::new(), now_ms(), price_cents),
        };
        // a price nobody entered and no depot reports has no timestamp either
        let price_ms = new_price.map(|_| price_ms);
        // the price that will value the position: a new one, or – as long as the ISIN
        // stays the same – the one already on the row. It has to give a value with the
        // quantity, otherwise the position leaves the range.
        let same_isin = previous_isin
            .as_ref()
            .map(|p| normalized_isin(p) == Some(isin.clone()))
            .unwrap_or(false);
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        require_manual(&tx, account_id)?;
        let previous = match previous_isin {
            Some(p) => Some(position_id(
                &tx,
                account_id,
                &normalized_isin(&p).unwrap_or_default(),
            )?),
            None => None,
        };
        let stored: Option<(Option<i64>, Option<i64>)> = match previous {
            Some(id) => tx
                .query_row(
                    "SELECT price_cents, price_ms FROM manual_positions WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?,
            None => None,
        };
        // the price that will value the position: a new one, or – as long as the ISIN
        // stays the same – the one already on the row. It has to give a value with the
        // quantity, otherwise the position leaves the range.
        let kept = if same_isin { stored } else { None };
        if let Some(p) = new_price.or(kept.and_then(|(p, _)| p)) {
            if !valid_price(p) {
                return Err(too_large());
            }
            value_cents(quantity, p)?;
        }
        let taken: bool = tx.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM manual_positions WHERE account_id = ?1 AND isin = ?2
                    AND deleted_ms IS NULL AND id IS NOT ?3 AND {NEWEST_OF_ISIN})"
            ),
            params![account_id, isin, previous],
            |r| r.get(0),
        )?;
        if taken {
            return Err(CoreError::invalid(trf(
                "{0} ist bereits in diesem Depot.",
                &[&isin],
            )));
        }
        match previous {
            Some(id) => {
                // a duplicate of this ISIN merged in from another device goes with it (#867)
                retire_twins(&tx, id)?;
                // the quote of the old ISIN must not survive an ISIN change: without a
                // quote for the new one the price, its time and its source are cleared
                tx.execute(
                    "UPDATE manual_positions SET isin = ?1, name = ?2, quantity = ?3, purchase_price_cents = ?4,
                            price_cents = CASE WHEN isin = ?1 THEN COALESCE(?5, price_cents) ELSE ?5 END,
                            price_ms = CASE WHEN isin = ?1 THEN COALESCE(?6, price_ms) ELSE ?6 END,
                            price_source = CASE WHEN isin = ?1 THEN (CASE WHEN ?5 IS NULL THEN price_source ELSE ?7 END) ELSE ?7 END,
                            changed_ms = MAX(?8, changed_ms + 1,
                                (SELECT IFNULL(MAX(o.changed_ms), 0) + 1 FROM manual_positions o
                                  WHERE o.account_id = manual_positions.account_id AND o.isin = ?1))
                      WHERE id = ?9",
                    params![isin, name, quantity, purchase_price_cents, new_price, price_ms, source, now_ms(), id],
                )?
            },
            None => tx.execute(
                "INSERT INTO manual_positions(uuid, account_id, isin, name, quantity, purchase_price_cents,
                                            price_cents, price_ms, price_source, changed_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
                         MAX(?10, (SELECT IFNULL(MAX(changed_ms), 0) + 1
                             FROM manual_positions WHERE account_id = ?2 AND isin = ?3)))",
                params![
                    uuid::Uuid::new_v4().to_string(), account_id, isin, name, quantity,
                    purchase_price_cents, new_price, price_ms, source, now_ms()
                ],
            )?,
        };
        materialize(&tx, account_id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Removes the position `isin` (soft delete, so a vault merge does not
    /// bring it back).
    pub fn delete_manual_position(&self, account_id: i64, isin: String) -> Result<(), CoreError> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        require_manual(&tx, account_id)?;
        let id = position_id(&tx, account_id, &normalized_isin(&isin).unwrap_or_default())?;
        retire_twins(&tx, id)?;
        tx.execute(
            "UPDATE manual_positions SET deleted_ms = ?1, changed_ms = MAX(?1, changed_ms + 1) WHERE id = ?2",
            params![now_ms(), id],
        )?;
        materialize(&tx, account_id, None)?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
