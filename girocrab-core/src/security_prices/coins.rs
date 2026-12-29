//! The price series of a coin. Its key is `crypto:<ticker>` (as in `security_classifications`), so a share
//! with the same short name never shares its prices. Four coins are also known by an ISIN; their prices are
//! stored under that ([`storage_keys`]), where versions before the coin keys read and write them.
//!
//! Depot observations know a coin under the name its source gives it: `name:btc` in a holding kept by
//! hand, `name:bitcoin` in a wallet. [`Scope`] joins them when prices are read; the rows stay as they are.
//! A ticker that may stand for two things joins nothing ([`positions`]).

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

use crate::asset_classification::normalized_isin;
use crate::crypto::normalize_symbol;
use crate::depot_values::observations::position_key;
use crate::error::CoreResult;

const PREFIX: &str = "crypto:";

/// The ISINs Trade Republic uses for coins, only those confirmed by account statements or other projects.
const ISINS: [(&str, &str); 4] = [
    ("XF000BTC0017", "BTC"),
    ("XF000ETH0019", "ETH"),
    ("XF000SOL0012", "SOL"),
    ("XF000XRP0018", "XRP"),
];

/// The usual names of the common coins.
const NAMES: [(&str, &str); 7] = [
    ("name:bitcoin", "BTC"),
    ("name:ethereum", "ETH"),
    ("name:solana", "SOL"),
    ("name:cardano", "ADA"),
    ("name:xrp", "XRP"),
    ("name:litecoin", "LTC"),
    ("name:dogecoin", "DOGE"),
];

fn coin_key(ticker: &str) -> String {
    format!("{PREFIX}{ticker}")
}

/// The ticker of the key of a coin.
pub(super) fn ticker(key: &str) -> Option<&str> {
    key.strip_prefix(PREFIX)
}

/// The key prices are stored under: a valid ISIN in capitals or `crypto:<ticker>`, also for the ISIN of a coin.
pub(super) fn price_key(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if let Some(isin) = normalized_isin(raw) {
        let coin = ISINS.iter().find(|(i, _)| *i == isin);
        return Some(coin.map_or(isin, |(_, t)| coin_key(t)));
    }
    normalize_symbol(ticker(raw)?).ok().map(|t| coin_key(&t))
}

/// The keys the prices of a series may be stored under. All writes go to the first one: the ISIN of a coin
/// that has a known one, where older versions look. Reading takes both, per day and source the newer state.
pub(super) fn storage_keys(key: &str) -> [String; 2] {
    let isin = ticker(key).and_then(|ticker| ISINS.iter().find(|(_, t)| *t == ticker));
    [isin.map_or(key, |(i, _)| i).to_string(), key.to_string()]
}

/// Every position without an ISIN that is held or a sold coin: (account, position key) and the ticker of a coin.
///
/// Held ones are confirmed by their source and name their ticker. Left out is what may be something else:
/// a name that also stands for another holding of the depot, and a ticker that sources give to positions with
/// different names (tickers of coins are not unique); the usual name of a common coin settles that.
/// Sold ones no longer name a ticker. They are known in a holding kept by hand, where the name is the ticker,
/// and in a wallet, which holds nothing but its coin.
fn positions(conn: &Connection) -> CoreResult<BTreeMap<(i64, String), Option<String>>> {
    let mut held: BTreeMap<(i64, String), Option<String>> = BTreeMap::new();
    let mut names: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let usual = |position: &str, ticker: &str| {
        NAMES.contains(&(position, ticker))
            || position == format!("name:{}", ticker.to_lowercase())
                && NAMES.iter().any(|(_, t)| *t == ticker)
    };
    let mut q = conn.prepare(
        "SELECT h.account_id, h.isin, h.name, h.wkn, IFNULL(c.direct_crypto, 0),
                a.connection_id IS NULL AND a.external_ref LIKE 'crypto-%'
         FROM holdings h JOIN accounts a ON a.id = h.account_id
         LEFT JOIN holding_classifications c ON c.holding_id = h.id",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (isin, name, wkn): (String, String, String) = (r.get(1)?, r.get(2)?, r.get(3)?);
        let (coin, own): (bool, bool) = (r.get(4)?, r.get(5)?);
        let Some(position) = position_key(&isin, &name).filter(|p| p.starts_with("name:")) else {
            continue;
        };
        let ticker = normalize_symbol(&wkn).ok().filter(|_| coin);
        if let Some(t) = ticker.as_ref().filter(|t| !own && !usual(&position, t)) {
            names.entry(t.clone()).or_default().insert(position.clone());
        }
        held.entry((r.get(0)?, position))
            .and_modify(|known| {
                if *known != ticker {
                    *known = None;
                }
            })
            .or_insert(ticker);
    }
    for ((_, position), ticker) in &mut held {
        let unclear = ticker.as_ref().is_some_and(|t| {
            let common = NAMES.iter().any(|(_, known)| known == t);
            names
                .get(t)
                .is_some_and(|n| n.contains(position) && (common || n.len() > 1))
        });
        if unclear {
            *ticker = None;
        }
    }
    let mut q = conn.prepare(
        "SELECT DISTINCT o.account_id, o.position, IFNULL(b.connector, '') FROM depot_observations o
         JOIN accounts a ON a.id = o.account_id
         LEFT JOIN bank_connections b ON b.id = a.connection_id
         WHERE o.kind = 'position' AND o.position >= 'name:' AND o.position < 'name;'
           AND ((a.connection_id IS NULL AND a.external_ref LIKE 'crypto-%')
                OR b.connector IN ('bitcoin', 'bitcoincore', 'ethereum'))",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (position, connector): (String, String) = (r.get(1)?, r.get(2)?);
        let ticker = match (connector.as_str(), position.as_str()) {
            ("", p) => normalize_symbol(p.trim_start_matches("name:")).ok(),
            ("bitcoin" | "bitcoincore", "name:bitcoin") => Some("BTC".to_string()),
            ("ethereum", "name:ethereum") => Some("ETH".to_string()),
            _ => None,
        };
        held.entry((r.get(0)?, position)).or_insert(ticker);
    }
    Ok(held)
}

/// The price key of `position` in one of `accounts`; `None` if neither an ISIN nor clearly
/// a coin.
pub(super) fn key_of_position(
    conn: &Connection,
    accounts: &[i64],
    position: &str,
) -> CoreResult<Option<String>> {
    if let Some(key) = price_key(position) {
        return Ok(Some(key));
    }
    // a row of the wealth view may stand for several depots: all of them have to mean the same coin
    let found: BTreeSet<Option<String>> = positions(conn)?
        .into_iter()
        .filter(|((account, p), _)| p == position && accounts.contains(account))
        .map(|(_, ticker)| ticker)
        .collect();
    let [ticker] = &Vec::from_iter(found)[..] else {
        return Ok(None);
    };
    Ok(ticker.as_deref().map(coin_key))
}

/// Where the depots know a price key, as parameters of [`Scope::OBSERVED`] and [`Scope::TRADED`].
pub(super) struct Scope {
    /// JSON `[[account or null, position], …]`; null: in every account.
    pub(super) positions: String,
    /// JSON list of ISINs.
    isins: String,
    /// "" for a security.
    ticker: String,
    /// JSON `[[account, name], …]` of the trades without an ISIN that name one of `positions`.
    trades: String,
}

impl Scope {
    /// The rows of `depot_observations`; ?1 = `positions`.
    pub(super) const OBSERVED: &str = "(position IN (SELECT value ->> 1 FROM json_each(?1))
         AND EXISTS (SELECT 1 FROM json_each(?1) p WHERE p.value ->> 1 = position
                     AND IFNULL(p.value ->> 0, account_id) = account_id))";
    /// The rows of `security_transactions`; ?2 = `isins`, ?3 = `ticker`, ?4 = `trades`. The ticker
    /// alone does not do: a share of the same depot may have the same.
    pub(super) const TRADED: &str = "(isin IN (SELECT value FROM json_each(?2))
         OR (?3 <> '' AND isin = '' AND upper(trim(wkn)) = ?3
             AND EXISTS (SELECT 1 FROM json_each(?4) t
                         WHERE t.value ->> 0 = account_id AND t.value ->> 1 = name)))";

    /// The parameters ?1 to ?4 of both.
    pub(super) fn params(&self) -> [&str; 4] {
        [&self.positions, &self.isins, &self.ticker, &self.trades]
    }

    pub(super) fn of(conn: &Connection, key: &str) -> CoreResult<Self> {
        let Some(ticker) = ticker(key) else {
            return Ok(Self {
                positions: serde_json::json!([[null, key]]).to_string(),
                isins: serde_json::json!([key]).to_string(),
                ticker: String::new(),
                trades: "[]".into(),
            });
        };
        let mut at = positions(conn)?;
        at.retain(|_, t| t.as_deref() == Some(ticker));
        let mut q = conn.prepare(
            "SELECT DISTINCT account_id, name FROM security_transactions
             WHERE isin = '' AND upper(trim(wkn)) = ?1",
        )?;
        let trades: Vec<(i64, String)> = q
            .query_map([ticker], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let trades: Vec<_> = trades
            .into_iter()
            .filter(|(account, name)| {
                position_key("", name).is_some_and(|p| at.contains_key(&(*account, p)))
            })
            .collect();
        let isins: Vec<&str> = ISINS
            .iter()
            .filter(|(_, t)| *t == ticker)
            .map(|(isin, _)| *isin)
            .collect();
        let positions: Vec<(Option<i64>, &str)> = at
            .keys()
            .map(|(account, p)| (Some(*account), p.as_str()))
            .chain(isins.iter().map(|isin| (None, *isin)))
            .collect();
        Ok(Self {
            positions: serde_json::to_string(&positions)?,
            isins: serde_json::to_string(&isins)?,
            ticker: ticker.to_string(),
            trades: serde_json::to_string(&trades)?,
        })
    }
}
