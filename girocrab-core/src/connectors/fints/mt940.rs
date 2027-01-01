//! SWIFT MT940 account statement parser (as delivered in HIKAZ), with the
//! German ":86:" structured purpose (GVC + ?nn sub-fields) and SEPA keys.

use jiff::civil::Date;

use crate::connectors::RemoteTransaction;
use crate::dates::{clamped_ymd, iso, year};
use crate::money::{cents, decimal};

#[derive(Debug, Default, Clone)]
pub struct Mt940Statement {
    pub account: String,
    /// Opening balance of the first statement.
    pub opening_balance_cents: Option<i64>,
    pub closing_balance_cents: Option<i64>,
    pub closing_date: Option<String>,
    pub currency: String,
    /// A `:61:` booking could not be read and was dropped.
    pub unreadable: bool,
}

fn digits(s: &str, len: usize) -> Option<&str> {
    s.get(..len)
        .filter(|d| d.bytes().all(|b| b.is_ascii_digit()))
}

/// The two-digit number at byte `i` of an all-digit field.
fn two(s: &str, i: usize) -> Option<u32> {
    s.get(i..i + 2)?.parse().ok()
}

/// The day a leading `YYMMDD` names. A day past the month's end is its last day:
/// banks that count interest 30/360 date bookings on 30.02, and those must not be lost.
fn yymmdd(s: &str) -> Option<Date> {
    let d = digits(s, 6)?;
    clamped_ymd(year(&d[..2])?, two(d, 2)?, two(d, 4)?)
}

/// The `MMDD` entry date of a `:61:` line, in the value date's year moved across New Year.
fn entry_date(mmdd: &str, value: Date) -> Option<Date> {
    let (m, d) = (two(mmdd, 0)?, two(mmdd, 2)?);
    let y = match (value.month(), m) {
        (12, 1) => value.year() + 1,
        (1, 12) => value.year() - 1,
        _ => value.year(),
    };
    clamped_ymd(y.into(), m, d)
}

/// Splits the statement into (tag, value) fields; continuation lines are
/// appended to the previous field.
pub(super) fn fields(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.split(['\n']) {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix(':')
            && let Some(end) = rest.find(':')
        {
            let tag = rest[..end].to_string();
            if tag.len() <= 3
                && tag
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
            {
                out.push((tag, line[end + 2..].to_string()));
                continue;
            }
        }
        if line == "-" || line.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            last.1.push('\n');
            last.1.push_str(line);
        }
    }
    out
}

/// The debit/credit mark a `:61:` goes on with after its dates (`RC`/`RD` = reversal of a
/// credit/debit), and what follows it.
pub(super) fn mark(rest: &str) -> Option<(&'static str, &str)> {
    ["RC", "RD", "C", "D"]
        .into_iter()
        .find_map(|m| rest.strip_prefix(m).map(|r| (m, r)))
}

/// Parsed ":86:" content.
#[derive(Debug, Default)]
pub struct Details {
    pub booking_text: String,
    pub purpose: String,
    pub counterparty: String,
    pub counterparty_iban: String,
    /// Geschäftsvorfallcode (first three digits of `:86:`), "" if absent.
    pub gvc: String,
    /// SEPA purpose code (`PURP+SALA` keyword), "" if absent.
    pub purpose_code: String,
    /// `ABWA+` (abweichender Auftraggeber, credits) and `ABWE+` (abweichender
    /// Zahlungsempfänger, debits) from the purpose text.
    pub ultimate_debtor: String,
    pub ultimate_creditor: String,
}

pub fn parse_86(raw: &str) -> Details {
    let s: String = raw.replace(['\r', '\n'], "");
    let mut d = Details::default();
    if s.len() < 4
        || !s
            .as_bytes()
            .get(3)
            .map(|&b| b == b'?' || b == b'/')
            .unwrap_or(false)
    {
        d.purpose = s.trim().to_string();
        return d;
    }
    if s.as_bytes()[..3].iter().all(u8::is_ascii_digit) {
        d.gvc = s[..3].to_string();
    }
    let sep = s.as_bytes()[3] as char;
    let mut purpose_parts = Vec::new();
    let mut name_parts = Vec::new();
    for part in s[4..].split(sep) {
        // Field keys are two ASCII digits; anything else (e.g. free text with
        // umlauts after a '/' separator) is no field – and must not panic on
        // a byte index inside a multi-byte character.
        let (Some(key), Some(val)) = (part.get(..2), part.get(2..)) else {
            continue;
        };
        match key {
            "00" => d.booking_text = val.trim().to_string(),
            "20" | "21" | "22" | "23" | "24" | "25" | "26" | "27" | "28" | "29" | "60" | "61"
            | "62" | "63" => purpose_parts.push(val.to_string()),
            "31" => d.counterparty_iban = val.trim().to_string(),
            "32" | "33" => name_parts.push(val.to_string()),
            _ => {}
        }
    }
    d.counterparty = name_parts.concat().trim().to_string();
    let joined = purpose_parts.concat();
    d.purpose_code = sepa_purpose_code(&joined);
    d.purpose = sepa_purpose(&joined);
    d.ultimate_debtor = sepa_keyword(&joined, "ABWA+");
    d.ultimate_creditor = sepa_keyword(&joined, "ABWE+");
    d
}

/// Value of one SEPA keyword (`ABWE+…`) up to the next keyword, "" if absent.
fn sepa_keyword(text: &str, key: &str) -> String {
    let Some(pos) = text.find(key) else {
        return String::new();
    };
    let rest = &text[pos + key.len()..];
    let end = SEPA_KEYS
        .iter()
        .filter_map(|k| rest.find(k))
        .min()
        .unwrap_or(rest.len());
    rest[..end].trim().to_string()
}

/// SEPA purpose code from a `PURP+XXXX` keyword (some banks put it into `:86:`).
fn sepa_purpose_code(text: &str) -> String {
    text.find("PURP+")
        .map(|p| &text[p + 5..])
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect::<String>()
        })
        .filter(|c| c.len() == 4)
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or_default()
}

const SEPA_KEYS: [&str; 10] = [
    "EREF+", "KREF+", "MREF+", "CRED+", "DEBT+", "SVWZ+", "ABWA+", "ABWE+", "IBAN+", "PURP+",
];

/// Extracts the human purpose ("SVWZ+") from SEPA keyword text if present.
pub(crate) fn sepa_purpose(text: &str) -> String {
    if let Some(pos) = text.find("SVWZ+") {
        let rest = &text[pos + 5..];
        let end = SEPA_KEYS
            .iter()
            .filter_map(|k| rest.find(k))
            .min()
            .unwrap_or(rest.len());
        return rest[..end].trim().to_string();
    }
    text.trim().to_string()
}

/// Signed amount of a balance (`C250131EUR1234,56`).
fn balance_cents(value: &str) -> Option<i64> {
    let amount = decimal(value.get(10..)?, ',').and_then(cents)?;
    match value.starts_with('D') {
        true => amount.checked_neg(),
        false => Some(amount),
    }
}

/// Whether every booking lies between the opening and the closing balance of its statement and
/// the statements come oldest first: these balances can be read and their days never go back.
pub(super) fn complete_and_oldest_first(text: &str) -> bool {
    let (mut open, mut last) = (false, None);
    for (tag, value) in fields(text) {
        let opens = match tag.as_str() {
            "20" if !open => continue,
            "61" if open => continue,
            "60F" | "60M" if !open => true,
            "62F" | "62M" if open => false,
            "20" | "61" | "60F" | "60M" | "62F" | "62M" => return false,
            _ => continue,
        };
        let day = value.trim().get(1..).and_then(yymmdd);
        if day.is_none() || day < last || balance_cents(value.trim()).is_none() {
            return false;
        }
        (open, last) = (opens, day);
    }
    !open
}

/// Parses MT940 text into transactions for `account_ref`.
pub fn parse(
    text: &str,
    account_ref: &str,
    currency: &str,
) -> (Vec<RemoteTransaction>, Mt940Statement) {
    parse_with_booking(text, account_ref, currency, |_, _, _| {})
}

/// Observe accepted :61: rows before :86: can replace the reference. Pairing raw
/// rows with the final transactions by index would shift after a malformed row.
pub(super) fn parse_with_booking(
    text: &str,
    account_ref: &str,
    currency: &str,
    mut observe: impl FnMut(&RemoteTransaction, &'static str, bool),
) -> (Vec<RemoteTransaction>, Mt940Statement) {
    let mut txs: Vec<RemoteTransaction> = Vec::new();
    let mut stmt = Mt940Statement {
        currency: currency.to_string(),
        ..Default::default()
    };
    let mut occurrences: std::collections::HashMap<String, u32> = Default::default();
    // A `:61:` that could not be read is dropped; its `:86:` details must then be
    // dropped too, not attached to the previous booking.
    let mut skip_86 = false;
    let mut bookings = 0;
    // (index, abweichende Gegenpartei) per booking, applied once ids exist.
    let mut ultimate: Vec<(usize, String)> = Vec::new();
    let mut fields = fields(text).into_iter().peekable();
    while let Some((tag, value)) = fields.next() {
        match tag.as_str() {
            "25" => stmt.account = value.trim().to_string(),
            "60F" | "60M" if stmt.opening_balance_cents.is_none() => {
                stmt.opening_balance_cents = balance_cents(value.trim());
            }
            "62F" | "62M" => {
                // C250131EUR1234,56
                let v = value.trim();
                if let (Some(date), Some(cur)) = (v.get(1..7), v.get(7..10)) {
                    stmt.currency = cur.to_string();
                    // without an amount the balance before it stays, with its own day
                    if let Some(c) = balance_cents(v) {
                        stmt.closing_date = yymmdd(date).map(iso);
                        stmt.closing_balance_cents = Some(c);
                    }
                }
            }
            "61" => {
                skip_86 = true;
                bookings += 1;
                let v = value.lines().next().unwrap_or("").trim();
                let Some(value_date) = yymmdd(v) else {
                    continue;
                };
                let Some(mut rest) = v.get(6..) else {
                    continue;
                };
                let mut booking_date = value_date;
                if let Some(mmdd) = digits(rest, 4) {
                    booking_date = entry_date(mmdd, value_date).unwrap_or(value_date);
                    rest = &rest[4..];
                }
                let Some((mark, rest)) = mark(rest) else {
                    continue;
                };
                let sign = if matches!(mark, "C" | "RD") { 1 } else { -1 };
                // optional funds code (third currency letter)
                let rest = if rest
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_alphabetic())
                    .unwrap_or(false)
                {
                    &rest[1..]
                } else {
                    rest
                };
                // MT940 amounts use a decimal comma only. A dot ("12.50") would end the
                // scan at "12" and book whole euros, so it is scanned and rejected.
                let amount_end = rest
                    .find(|c: char| !(c.is_ascii_digit() || c == ',' || c == '.'))
                    .unwrap_or(rest.len());
                let Some(amount) = decimal(&rest[..amount_end], ',').and_then(cents) else {
                    continue;
                };
                let reference = rest[amount_end..].to_string();
                skip_86 = false;
                let tx = RemoteTransaction {
                    account_ref: account_ref.to_string(),
                    external_id: String::new(),
                    booking_date: iso(booking_date),
                    value_date: iso(value_date),
                    amount_cents: sign * amount,
                    currency: stmt.currency.clone(),
                    counterparty: String::new(),
                    counterparty_iban: String::new(),
                    purpose: String::new(),
                    booking_text: reference
                        .split("//")
                        .next()
                        .unwrap_or("")
                        .chars()
                        .skip(4)
                        .collect(),
                    ..Default::default()
                };
                observe(&tx, mark, fields.peek().is_some_and(|(tag, _)| tag == "86"));
                txs.push(tx);
            }
            "86" if skip_86 => skip_86 = false,
            "86" => {
                let last = txs.len().wrapping_sub(1);
                if let Some(t) = txs.last_mut() {
                    let d = parse_86(&value);
                    if !d.booking_text.is_empty() {
                        t.booking_text = d.booking_text;
                    }
                    t.purpose = d.purpose;
                    t.counterparty = d.counterparty;
                    // After the id is derived below the ultimate party replaces it.
                    ultimate.push((
                        last,
                        if t.amount_cents < 0 {
                            d.ultimate_creditor
                        } else {
                            d.ultimate_debtor
                        },
                    ));
                    t.counterparty_iban = d.counterparty_iban;
                    t.gvc = d.gvc;
                    t.purpose_code = d.purpose_code;
                }
            }
            _ => {}
        }
    }
    stmt.unreadable = bookings != txs.len();
    for t in &mut txs {
        let key = format!(
            "{}{}{}{}",
            t.booking_date, t.amount_cents, t.counterparty, t.purpose
        );
        let n = occurrences.entry(key).or_insert(0);
        t.external_id = t.content_id(*n);
        *n += 1;
    }
    for (i, name) in ultimate {
        if !name.is_empty() {
            txs[i].original_counterparty = std::mem::replace(&mut txs[i].counterparty, name);
        }
    }
    (txs, stmt)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = ":20:STARTUMSE\r\n:25:52090000/0012345678\r\n:28C:00000/001\r\n:60F:C250101EUR1000,00\r\n\
:61:2501020102DR23,45NDDTNONREF\r\n:86:105?00FOLGELASTSCHRIFT?20EREF+123 MREF+M1 CRED+DE1?21SVWZ+Einkauf REWE Markt?22 Kassel?30GENODEF1S08?31DE02520900000000000001?32REWE Markt GmbH\r\n\
:61:2501030103CR2500,00NTRFNONREF\r\n:86:166?00GUTSCHRIFT?20SVWZ+Gehalt Januar?32Muster GmbH\r\n:62F:C250103EUR3476,55\r\n-\r\n";

    #[test]
    fn dotted_amount_is_dropped_not_booked_as_whole_euros() {
        let text = ":20:X\r\n:25:52090000/1\r\n:61:2501020102DR12.50NDDTNONREF\r\n:86:105?00LASTSCHRIFT?20SVWZ+Kaffee\r\n:62F:C250102EUR0,00\r\n-\r\n";
        let (txs, stmt) = parse(text, "acc", "EUR");
        assert!(txs.is_empty(), "{txs:?}");
        assert!(stmt.unreadable);
        assert!(!parse(SAMPLE, "acc", "EUR").1.unreadable);
    }

    #[test]
    fn details_of_a_dropped_booking_do_not_land_on_the_previous_one() {
        let text = ":20:X\r\n:25:52090000/1\r\n\
:61:2501020102DR23,45NDDTNONREF\r\n:86:105?00LASTSCHRIFT?20SVWZ+Echt?32Haendler\r\n\
:61:xxxxxx\r\n:86:105?00LASTSCHRIFT?20SVWZ+Fremd?32Angreifer\r\n:62F:C250102EUR0,00\r\n-\r\n";
        let (txs, _) = parse(text, "acc", "EUR");
        assert_eq!(txs.len(), 1);
        assert_eq!(txs[0].purpose, "Echt");
        assert_eq!(txs[0].counterparty, "Haendler");
    }

    #[test]
    fn ultimate_party_replaces_the_counterparty_by_direction() {
        let text = ":20:X\r\n:25:52090000/1\r\n\
:61:2501020102DR10,00NDDTNONREF\r\n:86:105?00LASTSCHRIFT?20SVWZ+Paket ABWE+Muster Versand?21 GmbH?32Beispielbank AG\r\n\
:61:2501030103CR20,00NTRFNONREF\r\n:86:166?00GUTSCHRIFT?20SVWZ+Erstattung ABWA+Muster Shop?32Beispielbank AG\r\n\
:61:2501040104DR5,00NDDTNONREF\r\n:86:105?00LASTSCHRIFT?20SVWZ+Ohne ABWA+Falsche Richtung?32Beispielbank AG\r\n\
:62F:C250104EUR0,00\r\n-\r\n";
        let (txs, _) = parse(text, "acc", "EUR");
        assert_eq!(txs[0].counterparty, "Muster Versand GmbH");
        assert_eq!(txs[0].purpose, "Paket");
        assert_eq!(txs[1].counterparty, "Muster Shop");
        // wrong direction or no keyword: fall back to the name field
        assert_eq!(txs[2].counterparty, "Beispielbank AG");
        // the id does not depend on the ultimate party (synced bookings keep it)
        let plain = text.replace("ABWE+Muster Versand?21 GmbH", "");
        assert_eq!(
            parse(&plain, "acc", "EUR").0[0].external_id,
            txs[0].external_id
        );
    }

    #[test]
    fn keeps_gvc_and_purpose_code() {
        let d = parse_86("153?00LOHN/GEHALT?20SVWZ+Gehalt 10/2026 ?21PURP+SALA?32ACME GmbH");
        assert_eq!(d.gvc, "153");
        assert_eq!(d.purpose_code, "SALA");
        assert_eq!(d.purpose, "Gehalt 10/2026");
        let (txs, _) = parse(SAMPLE, "acc", "EUR");
        assert_eq!(txs[0].gvc, "105");
        assert_eq!(txs[1].gvc, "166");
        assert!(parse_86("free text").gvc.is_empty());
    }

    #[test]
    fn out_of_range_dates_are_clamped_or_dropped() {
        let dates = |line: &str| {
            let (txs, _) = parse(&format!(":25:x\r\n:61:{line}\r\n-\r\n"), "acc", "EUR");
            txs.iter()
                .map(|t| (t.booking_date.clone(), t.value_date.clone()))
                .collect::<Vec<_>>()
        };
        let one = |b: &str, v: &str| vec![(b.to_string(), v.to_string())];
        // 30.02 (30/360 interest) is the month's last day, a booking is never dropped for it
        assert_eq!(
            dates("2402280230DR1,00NDDTNONREF"),
            one("2024-02-29", "2024-02-28")
        );
        assert_eq!(
            dates("2502300230DR1,00NDDTNONREF"),
            one("2025-02-28", "2025-02-28")
        );
        // an entry date that names no month falls back to the value date
        assert_eq!(
            dates("2402281328DR1,00NDDTNONREF"),
            one("2024-02-28", "2024-02-28")
        );
        // a value date that names no month drops the line
        assert!(dates("2513010101DR1,00NDDTNONREF").is_empty());
        // the entry date moves across New Year
        assert_eq!(
            dates("2412310102DR1,00NDDTNONREF"),
            one("2025-01-02", "2024-12-31")
        );
        assert_eq!(
            dates("2501021231DR1,00NDDTNONREF"),
            one("2024-12-31", "2025-01-02")
        );
        assert_eq!(
            dates("991231DR1,00NDDTNONREF"),
            one("1999-12-31", "1999-12-31")
        );
    }

    #[test]
    fn parses_sample() {
        let (txs, st) = parse(SAMPLE, "acc", "EUR");
        assert_eq!(txs.len(), 2);
        assert_eq!(txs[0].amount_cents, -2345);
        assert_eq!(txs[0].booking_date, "2025-01-02");
        assert_eq!(txs[0].counterparty, "REWE Markt GmbH");
        assert_eq!(txs[0].purpose, "Einkauf REWE Markt Kassel");
        assert_eq!(txs[0].booking_text, "FOLGELASTSCHRIFT");
        assert_eq!(txs[1].amount_cents, 250000);
        assert_eq!(st.closing_balance_cents, Some(347655));
        assert_ne!(txs[0].external_id, txs[1].external_id);
    }

    #[test]
    fn statements_are_complete_and_oldest_first() {
        let (open, close) = (":20:1\n:60F:C250102EUR1,\n", ":62F:C250102EUR1,\n");
        let (next_open, next_close) = (":20:2\n:60M:C250103EUR1,\n", ":62M:C250103EUR1,\n");
        let booking = ":61:2501020102C1,\n";
        let good = [
            [open, booking, close, next_open, next_close],
            [open, close, open, booking, close], // twice on one day
            // interest counted 30/360: 30 February is the last day of the month
            [":60F:C250228EUR1,\n", ":62F:C250230EUR1,\n", "", "", ""],
        ];
        for fields in good {
            assert!(complete_and_oldest_first(&fields.concat()), "{fields:?}");
        }
        let bad = [
            [next_open, next_close, open, booking, close], // newest first
            [open, booking, open, booking, close],         // first one not closed
            [open, close, open, booking, ""],              // last one not closed
            [open, booking, ":20:2\n", booking, close],    // one balance each
            [":20:0\n", booking, open, booking, close],    // first one without balances
            [open, booking, ":62F:C259999EUR1,\n", "", ""], // no such day
            [open, booking, ":62F:C250102EUR?\n", "", ""], // amount not readable
        ];
        for fields in bad {
            assert!(!complete_and_oldest_first(&fields.concat()), "{fields:?}");
        }
    }

    #[test]
    fn a_closing_balance_without_an_amount_does_not_date_the_one_before_it() {
        let (_, stmt) = parse(":62F:C250102EUR5,\n:62F:C250103EUR?", "", "EUR");
        assert_eq!(stmt.closing_balance_cents, Some(500));
        assert_eq!(stmt.closing_date.as_deref(), Some("2025-01-02"));
    }

    #[test]
    fn non_ascii_fields_do_not_panic() {
        for t in [
            ":25:1\n:61:12345é\n:62F:C25013€EURabc",
            ":61:250131ééC1,\n:86:x",
            ":62F:Cäää0131EUR1,5",
            ":60F:D250101EUR-92233720368547758,08",
            ":61:2501310131Cé1,",
        ] {
            let _ = parse(t, "", "EUR");
        }
    }
}

#[cfg(test)]
mod utf8_tests {
    #[test]
    fn umlaut_after_separator_does_not_panic() {
        // '/' separator, free text "1ä…": byte 2 lies inside 'ä'
        let d = super::parse_86("166/1äpfel/20Miete/32Müller");
        assert_eq!(d.gvc, "166");
        assert_eq!(d.counterparty, "Müller");
        let d = super::parse_86("166?00GUTSCHRIFT? Über?20Zweck");
        assert_eq!(d.booking_text, "GUTSCHRIFT");
        assert_eq!(d.purpose, "Zweck");
    }
}
