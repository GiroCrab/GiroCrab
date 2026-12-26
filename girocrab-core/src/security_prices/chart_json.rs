//! Reads the answer of a price portal's chart endpoint saved as a file: `chart.result[0]` with
//! `meta`, `timestamp[]` and `indicators.quote[0].close[]`, one security per file.
//!
//! The day of a price is the day at the exchange (`meta.exchangeTimezoneName`, with summer time);
//! `meta.gmtoffset` is only today's offset and not used. The file has to say that its prices are
//! daily: a weekly or monthly close would stand on the wrong day. Prices in subunits (`GBp`, `ZAc`,
//! `ILA`) are converted to the main currency.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::Value;

use super::csv::{Parsed, Row, is_currency, main_unit};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;

fn invalid(de: &'static str) -> CoreError {
    CoreError::invalid(tr(de))
}

fn text<'a>(meta: &'a Value, field: &str) -> Option<&'a str> {
    let s = meta.get(field)?.as_str()?.trim();
    (!s.is_empty()).then_some(s)
}

fn day_in(zone: &TimeZone, seconds: i64) -> Option<Date> {
    let day = zone
        .to_datetime(Timestamp::from_second(seconds).ok()?)
        .date();
    (day.year() >= 1900).then_some(day)
}

/// `chosen` is the currency the user picked (upper case), for a file that names none.
pub(super) fn parse(file: &str, chosen: Option<&str>) -> CoreResult<Parsed> {
    let root: Value = serde_json::from_str(file)
        .map_err(|_| invalid("Die Datei ist keine gültige Kursantwort (JSON nicht lesbar)."))?;
    let chart = root
        .get("chart")
        .ok_or_else(|| invalid("Die Datei enthält keine Kursdaten („chart“ fehlt)."))?;
    if chart.get("error").is_some_and(|e| !e.is_null()) {
        return Err(invalid(
            "Der Kursdienst meldet einen Fehler statt Kursen (z. B. Symbol unbekannt). Prüfen Sie das Symbol und laden Sie die Datei neu.",
        ));
    }
    let result = chart
        .pointer("/result/0")
        .ok_or_else(|| invalid("Die Datei enthält keine Kursdaten (leere Antwort)."))?;
    let meta = result.get("meta").unwrap_or(&Value::Null);
    if text(meta, "dataGranularity") != Some("1d") {
        return Err(invalid(
            "Die Datei enthält keine Tageskurse. Laden Sie sie mit dem Intervall „1d“ und einem festen Zeitraum statt „max“ neu.",
        ));
    }
    let stamps = result.get("timestamp").and_then(Value::as_array);
    let closes = result
        .pointer("/indicators/quote/0/close")
        .and_then(Value::as_array);
    let (Some(stamps), Some(closes)) = (stamps, closes) else {
        return Err(invalid("Die Datei enthält keine Kurse für den Zeitraum."));
    };
    if stamps.len() != closes.len() {
        return Err(invalid(
            "Die Kursdaten sind unvollständig (Tage und Kurse passen nicht zusammen).",
        ));
    }
    let zone = text(meta, "exchangeTimezoneName").and_then(|name| TimeZone::get(name).ok());
    let zone = zone.ok_or_else(|| {
        invalid("In der Datei fehlt die Zeitzone der Börse; die Tage ließen sich nicht sicher zuordnen.")
    })?;

    let stated = text(meta, "currency");
    let subunit = stated.and_then(main_unit);
    let stated_main = subunit.or(stated);
    if let (Some(s), Some(c)) = (stated_main, chosen)
        && s != c
    {
        return Err(invalid(
            "Die gewählte Währung weicht von der Währung in der Datei ab.",
        ));
    }
    let today = zone.to_datetime(Timestamp::now()).date();
    // the portal states all prices in the units of the day the file was made
    let units_date = meta
        .get("regularMarketTime")
        .and_then(|t| day_in(&zone, t.as_i64()?))
        .filter(|d| *d <= today);
    let mut p = Parsed {
        json: true,
        symbol: text(meta, "symbol")
            .map(str::to_ascii_uppercase)
            .filter(|s| s.len() <= 20),
        units_date: units_date.map(|d| d.to_string()).unwrap_or_default(),
        ..Parsed::default()
    };
    let Some(currency) = stated_main.or(chosen) else {
        p.needs_currency = true;
        return Ok(p);
    };
    if !is_currency(currency) {
        return Err(invalid(
            "Die Währung muss ein Code aus drei Großbuchstaben sein, z. B. EUR.",
        ));
    }
    if subunit.is_some() {
        p.note = format!("{} → {currency} (÷ 100)", stated.unwrap_or_default());
    }
    let scale = if subunit.is_some() { 1e4 } else { 1e6 };
    for (i, (stamp, close)) in stamps.iter().zip(closes).enumerate() {
        let entry = i + 1;
        let Some(day) = stamp.as_i64().and_then(|s| day_in(&zone, s)) else {
            p.reject(entry, "Datum nicht lesbar");
            continue;
        };
        if day > today {
            p.reject(entry, "Datum liegt in der Zukunft");
            continue;
        }
        if close.is_null() {
            p.skip(entry, "Kein Schlusskurs für diesen Tag");
            continue;
        }
        let Some(price) = close.as_f64() else {
            p.reject(entry, "Kurs fehlt oder ist nicht lesbar");
            continue;
        };
        let micros = (price * scale).round();
        if micros < 1.0 {
            p.reject(entry, "Kurs muss größer als 0 sein");
            continue;
        }
        if micros > 1e18 {
            p.reject(entry, "Kurs fehlt oder ist nicht lesbar");
            continue;
        }
        p.rows.push(Row {
            date: day.to_string(),
            micros: micros as i64,
            currency: currency.to_string(),
        });
    }
    Ok(p)
}
