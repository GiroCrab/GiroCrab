//! The price series of a coin. A coin has no ISIN; its key is `crypto:<ticker>` (as in
//! `security_classifications`), so a share with the same short name never shares its prices.
//!
//! Depot observations know a coin under the name its source gives it: `name:btc` in a holding kept by
//! hand, `name:bitcoin` in a wallet. [`Scope`] joins them when prices are read; the rows stay as they are.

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

/// Names that stand for one coin only: a sold position has no ticker any more.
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

/// Every position without an ISIN that is a coin: account, position key, ticker. Held ones are confirmed by
/// their source and name their ticker. Sold ones are known in a holding kept by hand, and by an
/// unmistakable name where the source reports coins.
fn positions(conn: &Connection) -> CoreResult<Vec<(i64, String, String)>> {
    let mut out = Vec::new();
    let mut q = conn.prepare(
        "SELECT h.account_id, h.isin, h.name, h.wkn FROM holdings h
         JOIN holding_classifications c ON c.holding_id = h.id WHERE c.direct_crypto = 1",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (isin, name, wkn): (String, String, String) = (r.get(1)?, r.get(2)?, r.get(3)?);
        if let (Some(position), Ok(ticker)) = (position_key(&isin, &name), normalize_symbol(&wkn))
            && position.starts_with("name:")
        {
            out.push((r.get(0)?, position, ticker));
        }
    }
    let mut q = conn.prepare(
        "SELECT DISTINCT o.account_id, o.position, a.connection_id IS NULL FROM depot_observations o
         JOIN accounts a ON a.id = o.account_id
         LEFT JOIN bank_connections b ON b.id = a.connection_id
         WHERE o.kind = 'position' AND o.position >= 'name:' AND o.position < 'name;'
           AND ((a.connection_id IS NULL AND a.external_ref LIKE 'crypto-%')
                OR b.connector IN ('bitcoin', 'bitcoincore', 'ethereum', 'bitpanda', 'traderepublic'))",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (position, own): (String, bool) = (r.get(1)?, r.get(2)?);
        let ticker = if own {
            normalize_symbol(position.trim_start_matches("name:")).ok()
        } else {
            let known = NAMES.iter().find(|(name, _)| *name == position);
            known.map(|(_, t)| (*t).to_string())
        };
        if let Some(ticker) = ticker {
            out.push((r.get(0)?, position, ticker));
        }
    }
    Ok(out)
}

/// The price key of `position` in one of `accounts`; `None` if neither an ISIN nor a coin.
pub(super) fn key_of_position(
    conn: &Connection,
    accounts: &[i64],
    position: &str,
) -> CoreResult<Option<String>> {
    if let Some(key) = price_key(position) {
        return Ok(Some(key));
    }
    let coin = positions(conn)?
        .into_iter()
        .find(|(account, p, _)| p == position && accounts.contains(account));
    Ok(coin.map(|(_, _, ticker)| coin_key(&ticker)))
}

/// Where the depots know a price key, as parameters of [`Scope::OBSERVED`] and [`Scope::TRADED`].
pub(super) struct Scope {
    /// JSON `[[account or null, position], …]`; null: in every account.
    pub(super) positions: String,
    /// JSON list of ISINs.
    isins: String,
    /// "" for a security.
    ticker: String,
    /// JSON list of the accounts that hold or held the coin.
    accounts: String,
}

impl Scope {
    /// The rows of `depot_observations`; ?1 = `positions`.
    pub(super) const OBSERVED: &str = "(position IN (SELECT value ->> 1 FROM json_each(?1))
         AND EXISTS (SELECT 1 FROM json_each(?1) p WHERE p.value ->> 1 = position
                     AND IFNULL(p.value ->> 0, account_id) = account_id))";
    /// The rows of `security_transactions`; ?2 = `isins`, ?3 = `ticker`, ?4 = `accounts`.
    pub(super) const TRADED: &str = "(isin IN (SELECT value FROM json_each(?2))
         OR (?3 <> '' AND isin = '' AND upper(trim(wkn)) = ?3
             AND account_id IN (SELECT value FROM json_each(?4))))";

    /// The parameters ?1 to ?4 of both.
    pub(super) fn params(&self) -> [&str; 4] {
        [&self.positions, &self.isins, &self.ticker, &self.accounts]
    }

    pub(super) fn of(conn: &Connection, key: &str) -> CoreResult<Self> {
        let Some(ticker) = ticker(key) else {
            return Ok(Self {
                positions: serde_json::json!([[null, key]]).to_string(),
                isins: serde_json::json!([key]).to_string(),
                ticker: String::new(),
                accounts: "[]".into(),
            });
        };
        let mut at = positions(conn)?;
        at.retain(|(_, _, t)| t == ticker);
        let isins: Vec<&str> = ISINS
            .iter()
            .filter(|(_, t)| *t == ticker)
            .map(|(isin, _)| *isin)
            .collect();
        let accounts: Vec<i64> = at.iter().map(|(account, ..)| *account).collect();
        let positions: Vec<(Option<i64>, &str)> = at
            .iter()
            .map(|(account, p, _)| (Some(*account), p.as_str()))
            .chain(isins.iter().map(|isin| (None, *isin)))
            .collect();
        Ok(Self {
            positions: serde_json::to_string(&positions)?,
            isins: serde_json::to_string(&isins)?,
            ticker: ticker.to_string(),
            accounts: serde_json::to_string(&accounts)?,
        })
    }
}

/// Prices imported under the ISIN of a coin before coins had a key of their own move to its ticker; per day
/// and source the newer one stays. Also after a merge with a device that still has the old key.
pub(crate) fn adopt_isin_prices(conn: &Connection) -> CoreResult<()> {
    let list: Vec<String> = ISINS.iter().map(|(isin, _)| format!("'{isin}'")).collect();
    let list = list.join(", ");
    let any: bool = conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM security_prices WHERE key IN ({list}))"),
        [],
        |r| r.get(0),
    )?;
    if !any {
        return Ok(());
    }
    // a savepoint: called inside a merge and on its own
    conn.execute_batch("SAVEPOINT adopt_isin_prices")?;
    let moved = (|| -> CoreResult<()> {
        for (isin, ticker) in ISINS {
            conn.execute(
                &format!(
                    "INSERT INTO security_prices(key, date, price_micros, currency, source, units_date, imported_ms)
                     SELECT ?2, date, price_micros, currency, source, units_date, imported_ms
                     FROM security_prices WHERE key = ?1
                     {}",
                    super::NEWER_WINS
                ),
                [isin, &coin_key(ticker)],
            )?;
            conn.execute("DELETE FROM security_prices WHERE key = ?1", [isin])?;
        }
        Ok(())
    })();
    if moved.is_err() {
        conn.execute_batch("ROLLBACK TO adopt_isin_prices")?;
    }
    conn.execute_batch("RELEASE adopt_isin_prices")?;
    moved
}
