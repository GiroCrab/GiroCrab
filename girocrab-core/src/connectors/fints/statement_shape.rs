//! What a statements answer looks like, for the `GIROCRAB_DEPOT_DEBUG=1` log (#1834, #3707):
//! how many bookings carry which marks. Only fixed words and counts leave this module, never
//! a value the bank sent (no dates, amounts, names, references).

use std::collections::BTreeMap;

use super::{camt, mt940};

/// `value` if it is one of the known codes, else a fixed word.
fn known(value: Option<&str>, codes: &[&'static str]) -> &'static str {
    match value.map(str::trim) {
        None | Some("") => "none",
        Some(v) => codes.iter().find(|c| **c == v).copied().unwrap_or("other"),
    }
}

fn reference(value: Option<&str>) -> &'static str {
    match known(value, &["NONREF", "NOTPROVIDED"]) {
        "other" => "set",
        word => word,
    }
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn counted(rows: impl Iterator<Item = String>) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0;
    for row in rows {
        *counts.entry(row).or_default() += 1;
        total += 1;
    }
    let groups: Vec<String> = counts.iter().map(|(k, n)| format!("{n}x[{k}]")).collect();
    format!("entries={total} {}", groups.join(" "))
        .trim_end()
        .to_string()
}

/// Bookings (`:61:`) of an MT940 text by debit/credit mark, reference and `:86:` details.
pub(super) fn mt940(text: &str) -> String {
    let fields = mt940::fields(text);
    counted(fields.iter().enumerate().filter_map(|(i, (tag, value))| {
        if tag != "61" {
            return None;
        }
        let details = fields.get(i + 1).is_some_and(|(next, _)| next == "86");
        let line = value.lines().next().unwrap_or("").trim();
        // value date, then an optional entry date
        let marked = line
            .get(6..)
            .map(|r| r.trim_start_matches(|c: char| c.is_ascii_digit()));
        let (mark, rest) = marked.and_then(mt940::mark).unwrap_or(("other", ""));
        // [funds code]amount, four characters of transaction type, reference[//bank reference]
        let reference_text = rest
            .find(|c: char| c.is_ascii_digit())
            .and_then(|start| rest.get(start..))
            .map(|r| r.trim_start_matches(|c: char| c.is_ascii_digit() || c == ',' || c == '.'))
            .and_then(|r| r.get(4..))
            .and_then(|r| r.split("//").next());
        Some(format!(
            "{mark} ref={} details={}",
            reference(reference_text),
            yes_no(details)
        ))
    }))
}

/// Entries of a camt document by status, debit/credit mark, reversal, reference and details.
pub(super) fn camt(xml: &str) -> String {
    counted(camt::entry_marks(xml).into_iter().map(|e| {
        format!(
            "{} {} reversal={} ref={} details={}",
            known(e.status.as_deref(), &["BOOK", "PDNG", "INFO", "FUTR"]),
            known(e.indicator.as_deref(), &["CRDT", "DBIT"]),
            known(e.reversal.as_deref(), &["true", "false", "1", "0"]),
            reference(e.reference.as_deref()),
            yes_no(e.details)
        )
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn mt940_rows_are_counted_by_their_marks_without_content() {
        let text = ":20:STARTUMSE\r\n:25:52090000/0012345678\r\n:60F:C261101EUR1000,00\r\n\
            :61:2611181118RD50,00NDDTNONREF\r\n\
            :61:2611191119RDR51,00NDDTNONREF\r\n\
            :61:2611201120DR23,45NDDTKUNDE77//BANK88\r\n:86:105?00LASTSCHRIFT?20Einkauf?32Musterladen\r\n\
            :61:kaputt\r\n\
            :62F:C261120EUR3476,55\r\n";
        let s = super::mt940(text);
        assert_eq!(
            s,
            "entries=4 1x[D ref=set details=yes] 2x[RD ref=NONREF details=no] \
             1x[other ref=none details=no]"
        );
    }

    #[test]
    fn camt_entries_are_counted_by_their_marks_without_content() {
        let xml = "<Document><Rpt><Ntry><Amt Ccy=\"EUR\">50.00</Amt><CdtDbtInd>CRDT</CdtDbtInd>\
            <RvslInd>true</RvslInd><Sts><Cd>BOOK</Cd></Sts><AcctSvcrRef>NONREF</AcctSvcrRef></Ntry>\
            <Ntry><Amt Ccy=\"EUR\">7.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>Geheim</Sts>\
            <NtryDtls><TxDtls><Refs><AcctSvcrRef>REF123</AcctSvcrRef></Refs>\
            <CdtDbtInd>CRDT</CdtDbtInd></TxDtls></NtryDtls></Ntry></Rpt></Document>";
        assert_eq!(
            super::camt(xml),
            "entries=2 1x[BOOK CRDT reversal=true ref=NONREF details=no] \
             1x[other DBIT reversal=none ref=none details=yes]"
        );
        assert_eq!(super::camt(""), "entries=0");
    }
}
