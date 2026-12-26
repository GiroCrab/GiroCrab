//! Ticker symbol per security (ISIN), kept apart from the holdings: a bank fetch replaces
//! holdings, and one security may sit in several depots. An empty symbol is a removed one; the
//! row stays so that the removal reaches the other devices.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::asset_classification::normalized_isin;
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::schema::has_table;
use crate::vault::Vault;

pub(crate) mod lookup;

/// A listing „Ermitteln“ found. It is only a proposal until the user saves it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SecuritySymbolHit {
    pub symbol: String,
    pub exchange: String,
    pub currency: String,
}

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS security_symbols (
    isin       TEXT PRIMARY KEY NOT NULL,
    symbol     TEXT NOT NULL,             -- '' = removed
    exchange   TEXT NOT NULL DEFAULT '',
    currency   TEXT NOT NULL DEFAULT '',  -- of the listing, '' = unknown
    source     TEXT NOT NULL,             -- user | auto
    changed_ms INTEGER NOT NULL           -- newest change wins on merge
) WITHOUT ROWID;";

/// Merge with another device's vault (attached as `other`): the newest change per ISIN wins. Equal
/// stamps are broken by symbol, source, exchange and currency (the greater one), so both devices end
/// up with the same row; a removal (empty symbol) therefore loses such a tie.
pub(crate) fn merge_attached(conn: &Connection) -> CoreResult<()> {
    if !has_table(conn, "other", "security_symbols")? {
        return Ok(());
    }
    conn.execute_batch(
        "INSERT INTO security_symbols
         SELECT * FROM other.security_symbols WHERE true
         ON CONFLICT(isin) DO UPDATE SET
             symbol = excluded.symbol, exchange = excluded.exchange, currency = excluded.currency,
             source = excluded.source, changed_ms = excluded.changed_ms
         WHERE (excluded.changed_ms, excluded.symbol, excluded.source, excluded.exchange,
                excluded.currency) > (changed_ms, symbol, source, exchange, currency);",
    )?;
    Ok(())
}

/// Whether `s` looks like a ticker symbol or exchange code (it may end up in a request path).
fn symbol_ok(s: &str) -> bool {
    s.len() <= 20
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-^=".contains(&b))
}

impl Vault {
    /// With `replaces`, a symbol the user typed is only overwritten when it is that one; `false`:
    /// nothing was written.
    fn store_security_symbol(
        &self,
        isin: &str,
        hit: &SecuritySymbolHit,
        source: &str,
        replaces: Option<&str>,
    ) -> CoreResult<bool> {
        // strictly after the stored change, also when this device's clock is behind
        let written = self.db()?.execute(
            "INSERT INTO security_symbols(isin, symbol, exchange, currency, source, changed_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(isin) DO UPDATE SET
                 symbol = excluded.symbol, exchange = excluded.exchange,
                 currency = excluded.currency, source = excluded.source,
                 changed_ms = MAX(excluded.changed_ms, changed_ms + 1)
             WHERE ?7 IS NULL OR source <> 'user' OR symbol = ?7",
            params![
                isin,
                hit.symbol,
                hit.exchange,
                hit.currency,
                source,
                crate::dates::now_ms(),
                replaces
            ],
        )?;
        Ok(written > 0)
    }
}

fn valid_isin(isin: &str) -> CoreResult<String> {
    normalized_isin(isin)
        .ok_or_else(|| CoreError::invalid(tr("Die ISIN ist ungültig (Prüfziffer stimmt nicht).")))
}

#[uniffi::export]
impl Vault {
    /// The ticker symbol of every ISIN that has one.
    pub fn security_symbols(&self) -> CoreResult<HashMap<String, String>> {
        let db = self.db()?;
        let mut q = db.prepare("SELECT isin, symbol FROM security_symbols WHERE symbol <> ''")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Stores the symbol the user typed for `isin`; an empty one removes it.
    pub fn set_security_symbol(&self, isin: String, symbol: String) -> CoreResult<()> {
        let isin = valid_isin(&isin)?;
        let symbol = symbol.trim().to_ascii_uppercase();
        if !symbol_ok(&symbol) {
            return Err(CoreError::invalid(tr(
                "Das Tickersymbol darf höchstens 20 Zeichen haben: Buchstaben, Ziffern und . - _ ^ =",
            )));
        }
        let hit = SecuritySymbolHit {
            symbol,
            exchange: String::new(),
            currency: String::new(),
        };
        self.store_security_symbol(&isin, &hit, "user", None)?;
        Ok(())
    }

    /// Saves a proposal of „Ermitteln“ the user accepted. `replaces` is the symbol the user saw
    /// when accepting it: another one typed meanwhile (on another device) stays.
    pub fn set_found_security_symbol(
        &self,
        isin: String,
        hit: SecuritySymbolHit,
        replaces: String,
    ) -> CoreResult<()> {
        let isin = valid_isin(&isin)?;
        let odd = hit.symbol.is_empty() || !symbol_ok(&hit.symbol) || !symbol_ok(&hit.exchange);
        if odd || !self.store_security_symbol(&isin, &hit, "auto", Some(&replaces))? {
            return Err(CoreError::invalid(tr(
                "Das Tickersymbol wurde inzwischen geändert. Bitte den Dialog neu öffnen.",
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::test_support::TempDir;

    const ISIN: &str = "IE00B4L5Y983";

    fn open(dir: &TempDir, file: &str) -> Arc<Vault> {
        Vault::open(dir.join(file).to_string_lossy().into(), vec![9u8; 32]).unwrap()
    }

    fn stamp(v: &Vault, ms: i64) {
        v.db()
            .unwrap()
            .execute("UPDATE security_symbols SET changed_ms = ?1", [ms])
            .unwrap();
    }

    fn symbol(v: &Vault) -> Option<String> {
        v.security_symbols().unwrap().remove(ISIN)
    }

    #[test]
    fn set_normalizes_replaces_and_removes() {
        let dir = TempDir::new("symbols");
        let v = open(&dir, "a.db");
        v.set_security_symbol(" ie00b4l5y983 ".into(), " eunl.de ".into())
            .unwrap();
        assert_eq!(symbol(&v).as_deref(), Some("EUNL.DE"));
        v.set_security_symbol(ISIN.into(), "IWDA.AS".into())
            .unwrap();
        assert_eq!(symbol(&v).as_deref(), Some("IWDA.AS"));
        v.set_security_symbol(ISIN.into(), "".into()).unwrap();
        assert_eq!(symbol(&v), None);
    }

    #[test]
    fn bad_input_stores_nothing_and_does_not_echo_it() {
        let dir = TempDir::new("symbols");
        let v = open(&dir, "a.db");
        for (isin, ticker) in [
            ("IE00B4L5Y984", "EUNL"),
            ("", "EUNL"),
            (ISIN, "EU NL"),
            (ISIN, "A<SCRIPT>"),
            (ISIN, "ABCDEFGHIJKLMNOPQRSTU"),
        ] {
            let error = v
                .set_security_symbol(isin.into(), ticker.into())
                .unwrap_err()
                .to_string();
            assert!(!error.contains(ticker), "{error}");
        }
        assert!(v.security_symbols().unwrap().is_empty());
    }

    #[test]
    fn merge_takes_the_newest_change_and_carries_removals() {
        let dir = TempDir::new("symbols-merge");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let merge = || a.merge_peer_snapshot(b.file_path()).unwrap().changes;
        a.set_security_symbol(ISIN.into(), "EUNL.DE".into())
            .unwrap();
        stamp(&a, 2_000);
        b.set_security_symbol(ISIN.into(), "IWDA.AS".into())
            .unwrap();
        stamp(&b, 1_000);
        merge();
        assert_eq!(symbol(&a).as_deref(), Some("EUNL.DE"));
        assert_eq!(merge(), 0, "a repeated merge changes nothing");
        stamp(&b, 3_000);
        merge();
        assert_eq!(symbol(&a).as_deref(), Some("IWDA.AS"));
        b.set_security_symbol(ISIN.into(), "".into()).unwrap();
        merge();
        assert_eq!(symbol(&a), None);
    }

    #[test]
    fn equal_stamps_end_up_the_same_on_both_devices() {
        let dir = TempDir::new("symbols-tie");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        let row = |v: &Vault| -> (String, String) {
            v.db()
                .unwrap()
                .query_row("SELECT symbol, source FROM security_symbols", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .unwrap()
        };
        let both_ways = || {
            a.merge_peer_snapshot(b.file_path()).unwrap();
            b.merge_peer_snapshot(a.file_path()).unwrap();
            assert_eq!(row(&a), row(&b));
            row(&a)
        };
        for (v, ticker) in [(&a, "EUNL.DE"), (&b, "")] {
            v.set_security_symbol(ISIN.into(), ticker.into()).unwrap();
            stamp(v, 1_000);
        }
        assert_eq!(both_ways().0, "EUNL.DE", "a removal loses the tie");
        // the same symbol, different metadata
        b.db()
            .unwrap()
            .execute("UPDATE security_symbols SET source = 'auto'", [])
            .unwrap();
        assert_eq!(both_ways().1, "user");
    }

    #[test]
    fn a_local_edit_counts_as_newer_when_the_clock_is_behind() {
        let dir = TempDir::new("symbols-clock");
        let (a, b) = (open(&dir, "a.db"), open(&dir, "b.db"));
        a.set_security_symbol(ISIN.into(), "EUNL.DE".into())
            .unwrap();
        stamp(&a, i64::MAX - 10);
        a.set_security_symbol(ISIN.into(), "IWDA.AS".into())
            .unwrap();
        b.set_security_symbol(ISIN.into(), "SWDA.MI".into())
            .unwrap();
        stamp(&b, i64::MAX - 10);
        a.merge_peer_snapshot(b.file_path()).unwrap();
        assert_eq!(symbol(&a).as_deref(), Some("IWDA.AS"));
    }

    #[test]
    fn a_found_symbol_replaces_a_typed_one_only_when_the_user_saw_it() {
        let dir = TempDir::new("symbols-found");
        let v = open(&dir, "a.db");
        let hit = SecuritySymbolHit {
            symbol: "EUNL.DE".into(),
            exchange: "GER".into(),
            currency: "EUR".into(),
        };
        v.set_security_symbol(ISIN.into(), "MINE".into()).unwrap();
        // the dialog showed an empty field: the symbol typed meanwhile stays
        assert!(
            v.set_found_security_symbol(ISIN.into(), hit.clone(), "".into())
                .is_err()
        );
        assert_eq!(symbol(&v).as_deref(), Some("MINE"));
        v.set_found_security_symbol(ISIN.into(), hit.clone(), "MINE".into())
            .unwrap();
        assert_eq!(symbol(&v).as_deref(), Some("EUNL.DE"));
        // a found symbol is no typed one: the next lookup may replace it
        v.set_found_security_symbol(ISIN.into(), hit.clone(), "".into())
            .unwrap();
        // removed meanwhile: a proposal made for the old symbol does not bring one back
        v.set_security_symbol(ISIN.into(), "".into()).unwrap();
        assert!(
            v.set_found_security_symbol(ISIN.into(), hit, "MINE".into())
                .is_err()
        );
        assert_eq!(symbol(&v), None);
    }
}
