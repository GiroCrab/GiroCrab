//! Corrections by hand: a typed-in price outranks the imported one of its day and survives the next
//! import; a deleted day is gone until an import states it again.

use rusqlite::{Connection, params};

use super::csv::{changed_meanwhile, checked_key, is_currency, stored_from};
use super::{IMPORT, MANUAL, PriceCoverage, SERVICE, lookup_key};
use crate::dates::{iso, now_ms, parse_iso, today};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::vault::Vault;

fn imported(conn: &Connection, key: &str) -> CoreResult<PriceCoverage> {
    let mut q = conn.prepare(
        "SELECT currency, COUNT(*), MIN(date), MAX(date) FROM security_prices
         WHERE key = ?1 AND source = ?2 AND price_micros > 0 GROUP BY currency ORDER BY currency",
    )?;
    let mut rows = q.query([key, IMPORT])?;
    let mut out = PriceCoverage {
        days: 0,
        date_from: None,
        date_to: None,
        currencies: Vec::new(),
    };
    while let Some(r) = rows.next()? {
        let (from, to): (String, String) = (r.get(2)?, r.get(3)?);
        out.currencies.push(r.get(0)?);
        out.days += r.get::<_, u32>(1)?;
        out.date_from = Some(out.date_from.map_or(from.clone(), |d| d.min(from)));
        out.date_to = out.date_to.max(Some(to));
    }
    Ok(out)
}

#[uniffi::export]
impl Vault {
    /// Stores the user's own price of the security `key` for `date` (`YYYY-MM-DD`).
    pub fn set_security_price(
        &self,
        key: String,
        date: String,
        price_micros: i64,
        currency: String,
    ) -> CoreResult<()> {
        let key = checked_key(&key)?;
        let refuse = |why: &'static str| Err(CoreError::invalid(tr(why)));
        let day = match parse_iso(&date) {
            None => return refuse("Datum nicht lesbar"),
            Some(day) if day > today() => return refuse("Datum liegt in der Zukunft"),
            Some(day) => iso(day),
        };
        if price_micros <= 0 {
            return refuse("Kurs muss größer als 0 sein");
        }
        if !is_currency(&currency) {
            return refuse("Währung ist kein Code aus drei Großbuchstaben");
        }
        self.db()?.execute(
            "INSERT INTO security_prices(key, date, price_micros, currency, source, imported_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(key, date, source) DO UPDATE SET
                 price_micros = excluded.price_micros, currency = excluded.currency,
                 imported_ms = MAX(excluded.imported_ms, imported_ms + 1)",
            params![key, day, price_micros, currency, MANUAL, now_ms()],
        )?;
        Ok(())
    }

    /// Deletes the stored prices of `key` for `date`, imported and typed in. What a depot fetch
    /// states for the day is not stored here and stays.
    pub fn delete_security_price(&self, key: String, date: String) -> CoreResult<()> {
        self.db()?.execute(
            "UPDATE security_prices SET price_micros = 0, imported_ms = MAX(?3, imported_ms + 1)
             WHERE key = ?1 AND date = ?2 AND price_micros > 0",
            params![checked_key(&key)?, date, now_ms()],
        )?;
        Ok(())
    }

    /// The days of `key` with an imported price and their span, also where a typed-in one is shown.
    pub fn imported_price_coverage(&self, key: String) -> CoreResult<PriceCoverage> {
        imported(&*self.db()?, &lookup_key(&key))
    }

    /// Those days, oldest first: what [`Self::delete_imported_prices`] takes as confirmed.
    pub fn imported_price_days(&self, key: String) -> CoreResult<Vec<String>> {
        self.days_from(&key, IMPORT)
    }

    /// The days of a coin with a loaded price, like [`Self::imported_price_days`].
    pub fn loaded_price_days(&self, key: String) -> CoreResult<Vec<String>> {
        self.days_from(&key, SERVICE)
    }

    /// Deletes every imported price of `key`, all or nothing, and returns how many days that were.
    /// Typed-in prices and what depot fetches state stay; a new import brings the days back.
    /// `confirmed` are the days the user was asked about (`imported_price_days`): if they are others
    /// by now, nothing is deleted.
    pub fn delete_imported_prices(&self, key: String, confirmed: Vec<String>) -> CoreResult<u32> {
        self.delete_from(&key, IMPORT, &confirmed)
    }

    /// Deletes every loaded price of a coin, on the same terms as [`Self::delete_imported_prices`];
    /// `load_missing_prices` brings the days back.
    pub fn delete_loaded_prices(&self, key: String, confirmed: Vec<String>) -> CoreResult<u32> {
        self.delete_from(&key, SERVICE, &confirmed)
    }
}

impl Vault {
    fn days_from(&self, key: &str, source: &str) -> CoreResult<Vec<String>> {
        let stored = stored_from(&*self.db()?, &lookup_key(key), source)?;
        Ok(stored.into_keys().collect())
    }

    fn delete_from(&self, key: &str, source: &str, confirmed: &[String]) -> CoreResult<u32> {
        let key = checked_key(key)?;
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        if !stored_from(&tx, &key, source)?.keys().eq(confirmed) {
            return Err(changed_meanwhile());
        }
        tx.execute(
            "UPDATE security_prices SET price_micros = 0, imported_ms = MAX(?3, imported_ms + 1)
             WHERE key = ?1 AND source = ?2 AND price_micros > 0",
            params![key, source, now_ms()],
        )?;
        tx.commit()?;
        Ok(u32::try_from(confirmed.len()).unwrap_or(u32::MAX))
    }
}
