//! Opt-in local diagnostics for not yet booked entries dated in the future that a
//! bank lists but GiroCrab does not show (#2800, Sparda-Bank Hessen).
//! Prints only dates, fixed protocol codes, counts and segment positions to stderr:
//! no names, IBANs, purposes, references or amounts.

pub(super) fn enabled() -> bool {
    std::env::var("GIROCRAB_DIAG_VORGEMERKT").as_deref() == Ok("1")
}

/// Last two characters of the account label, enough to tell the accounts apart.
fn mask(label: &str) -> String {
    let tail: String = label
        .chars()
        .rev()
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("…{tail}")
}

/// Only fixed protocol values may leave the parser in a diagnostic line.
fn code<'a>(value: &str, known: &[&'a str]) -> &'a str {
    let v = value.trim();
    if v.is_empty() {
        return "leer";
    }
    known
        .iter()
        .find(|k| k.eq_ignore_ascii_case(v))
        .copied()
        .unwrap_or("anderer Wert")
}

pub(super) fn request(label: &str, version: u32, format: &str, from: &str, to: &str) {
    if enabled() {
        let format = code(
            format,
            &[
                "urn:iso:std:iso:20022:tech:xsd:camt.052.001.02",
                "urn:iso:std:iso:20022:tech:xsd:camt.052.001.06",
                "urn:iso:std:iso:20022:tech:xsd:camt.052.001.08",
            ],
        );
        eprintln!(
            "GiroCrab Diagnose: Konto {}: HKCAZ v{version} angefragt, Format={format}, von={from:?}, bis={to:?}",
            mask(label)
        );
    }
}

/// End date (YYYYMMDD) of the second request: 30 days from `today` (YYYY-MM-DD).
pub(super) fn future_end(today: &str) -> Option<String> {
    let today = jiff::civil::Date::strptime("%Y-%m-%d", today).ok()?;
    let end = crate::dates::add_days(today, 30)?;
    Some(crate::dates::iso(end).replace('-', ""))
}

pub(super) fn second_request(label: &str) {
    if enabled() {
        eprintln!(
            "GiroCrab Diagnose: Konto {}: zweite Anfrage mit Bis-Datum in der Zukunft (nur gezählt, nicht gespeichert)",
            mask(label)
        );
    }
}

/// Numeric reply codes only, never the bank's texts.
fn code_list<'a>(codes: impl Iterator<Item = &'a str>) -> String {
    codes
        .filter(|c| c.len() == 4 && c.bytes().all(|b| b.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn codes<'a>(label: &str, codes: impl Iterator<Item = &'a str>) {
    if enabled() {
        eprintln!(
            "GiroCrab Diagnose: Konto {}: Rückmeldecodes [{}]",
            mask(label),
            code_list(codes)
        );
    }
}

pub(super) fn refused(label: &str, error: &crate::error::CoreError) {
    if !enabled() {
        return;
    }
    let reason = match error {
        crate::error::CoreError::Bank { code, .. } => {
            format!("Code [{}]", code_list(std::iter::once(code.as_str())))
        }
        crate::error::CoreError::Network { .. } => "Netzwerkfehler".into(),
        crate::error::CoreError::SessionClosed => "abgebrochen".into(),
        _ => "anderer Fehler".into(),
    };
    eprintln!(
        "GiroCrab Diagnose: Konto {}: zweite Anfrage ohne Ergebnis, {reason}",
        mask(label)
    );
}

pub(super) fn reply_segment(label: &str, elements: &[Vec<super::syntax::Value>]) {
    if !enabled() {
        return;
    }
    let shape: Vec<String> = elements
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, el)| {
            let binaries = el
                .iter()
                .filter(|v| matches!(v, super::syntax::Value::Binary(_)))
                .count();
            format!("{i}:{}Werte/{binaries}Binär", el.len())
        })
        .collect();
    eprintln!(
        "GiroCrab Diagnose: Konto {}: HICAZ-Segment, Datenelemente [{}]",
        mask(label),
        shape.join(", ")
    );
}

pub(super) fn document(label: &str, part: &str, booked: usize, pending: usize) {
    if enabled() {
        eprintln!(
            "GiroCrab Diagnose: Konto {}: {part}: {booked} gebuchte, {pending} vorgemerkte Einträge erkannt",
            mask(label)
        );
    }
}

/// One line per entry dated today or later (booking or value date), whatever its status.
pub(super) fn entry(
    all_pending: bool,
    status: &str,
    indicator: &str,
    booking_date: &str,
    value_date: &str,
) {
    if !enabled() {
        return;
    }
    let today = crate::connectors::today();
    if booking_date < today.as_str() && value_date < today.as_str() {
        return;
    }
    let part = if all_pending {
        "Vormerkungsteil"
    } else {
        "Buchungsteil"
    };
    eprintln!(
        "GiroCrab Diagnose: Eintrag ab heute im {part}: Buchungsdatum={booking_date:?}, Valuta={value_date:?}, Status={}, Soll/Haben={}",
        code(status, &["BOOK", "PDNG", "INFO", "FUTR"]),
        code(indicator, &["CRDT", "DBIT"]),
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_known_codes_leave_the_parser() {
        assert_eq!(super::code(" pdng ", &["PDNG"]), "PDNG");
        assert_eq!(super::code("Max Mustermann", &["PDNG"]), "anderer Wert");
        assert_eq!(super::code("", &["PDNG"]), "leer");
    }

    #[test]
    fn second_request_ends_thirty_days_from_today() {
        assert_eq!(super::future_end("2026-12-22").as_deref(), Some("20270121"));
        assert_eq!(super::future_end("kein Datum"), None);
    }

    #[test]
    fn only_numeric_reply_codes_are_listed() {
        let codes = ["0020", "Max Mustermann", "3040", "DE00"];
        assert_eq!(super::code_list(codes.into_iter()), "0020, 3040");
    }

    #[test]
    fn account_label_keeps_only_two_characters() {
        assert_eq!(super::mask("DE00123456789"), "…89");
        assert_eq!(super::mask("7"), "…7");
    }
}
