//! Opt-in local diagnostics for PDF statements a bank offers but GiroCrab does not
//! receive (#2378, Sparda-Bank Hessen). With `GIROCRAB_DIAG_AUSZUEGE=1` the statement
//! fetch prints to stderr only transaction names, return codes, segment ids, counts and
//! value classes: no account data, bank texts, statement numbers, contents or PDFs.
//! It also asks for the statement overview (HKKAU), which lists statements without
//! downloading them, and reports only how many entries it has.

use super::syntax::{self, SegmentBuilder};
use super::{BankReply, FinTsConnector, SepaAccount};
use crate::connectors::ConnectContext;
use crate::error::CoreError;

fn enabled() -> bool {
    std::env::var("GIROCRAB_DIAG_AUSZUEGE").as_deref() == Ok("1")
}

/// Last two characters of the account label, enough to tell the accounts apart.
fn mask(label: &str) -> String {
    let tail: Vec<char> = label.chars().rev().take(2).collect();
    format!("…{}", tail.into_iter().rev().collect::<String>())
}

/// A segment id (`HIEKA`, `HKTAN`) or nothing: other text from the bank never passes.
fn segment_id(s: &str) -> Option<&str> {
    (s.len() <= 6 && !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase())).then_some(s)
}

/// A four-digit return code or nothing.
fn return_code(s: &str) -> Option<&str> {
    (s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
}

/// Return codes of a reply as `code@segment` (the request segment they refer to),
/// global ones without `@`. Never the bank's text or parameters.
fn codes(reply: &BankReply) -> String {
    reply
        .codes
        .iter()
        .map(|(code, reference, _text, _params)| {
            let code = return_code(code).unwrap_or("????");
            match reference
                .and_then(|n| reply.sent.get(&n))
                .and_then(|id| segment_id(id))
            {
                Some(id) => format!("{code}@{id}"),
                None => code.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Segment ids of a reply, in order, each once.
fn reply_segments(reply: &BankReply) -> String {
    let mut ids: Vec<&str> = Vec::new();
    for id in reply.segments.iter().filter_map(|s| segment_id(s.id())) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids.join(" ")
}

/// Class of a field value, never the value itself.
fn class(v: &syntax::Value) -> &'static str {
    match v {
        syntax::Value::Binary(b) if b.starts_with(b"%PDF") => "PDF",
        syntax::Value::Binary(_) => "Binär",
        syntax::Value::Text(t) => match t.trim() {
            "" => "leer",
            "J" => "J",
            "N" => "N",
            t if t.len() == 8 && t.bytes().all(|b| b.is_ascii_digit()) => "Datum",
            t if t.bytes().all(|b| b.is_ascii_digit()) => "Zahl",
            _ => "Text",
        },
    }
}

/// Layout of a segment as value classes per data element: `1:Zahl 2:J 3:Datum/Datum`.
fn layout(s: &syntax::Segment) -> String {
    s.elements
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, el)| {
            let parts: Vec<&str> = el.iter().map(class).collect();
            format!("{i}:{}", parts.join("/"))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn request(label: &str, tx: &str, version: u32, kti: bool, page: usize) {
    if enabled() {
        eprintln!(
            "GiroCrab Diagnose: Konto {}: {tx} v{version} angefragt (Seite {}, Konto als {})",
            mask(label),
            page + 1,
            if kti { "KTI/IBAN" } else { "KTV/Kontonummer" }
        );
    }
}

pub(super) fn reply(label: &str, tx: &str, reply: &BankReply, reply_id: &str, pdfs: usize) {
    if !enabled() {
        return;
    }
    let statements: Vec<&syntax::Segment> = reply.all(reply_id).collect();
    eprintln!(
        "GiroCrab Diagnose: Konto {}: Antwort auf {tx}: Codes [{}], Segmente [{}], {} {reply_id}, {pdfs} PDF",
        mask(label),
        codes(reply),
        reply_segments(reply),
        statements.len()
    );
    for s in statements {
        eprintln!(
            "GiroCrab Diagnose: Konto {}: {reply_id} v{}: {}",
            mask(label),
            s.version(),
            layout(s)
        );
    }
}

pub(super) fn failed(label: &str, tx: &str, e: &CoreError) {
    if enabled() {
        let code = match e {
            CoreError::Bank { code, .. } => return_code(code).unwrap_or("????"),
            _ => "kein Bankcode",
        };
        eprintln!(
            "GiroCrab Diagnose: Konto {}: {tx} abgelehnt ({code})",
            mask(label)
        );
    }
}

impl FinTsConnector {
    /// Asks for the statement overview (HKKAU) and reports how many entries it lists
    /// and the layout of the first one. Downloads nothing; an error is only reported.
    pub(super) async fn diagnose_statement_overview(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
        label: &str,
    ) {
        if !enabled() {
            return;
        }
        if !self.bank_supports("HKKAU") {
            eprintln!(
                "GiroCrab Diagnose: Konto {}: HKKAU nicht angeboten",
                mask(label)
            );
            return;
        }
        let v = self.version("HKKAU");
        let mut touchdown: Option<String> = None;
        let mut total = 0;
        for page in 0..12 {
            request(label, "HKKAU", v, true, page);
            let mut b = SegmentBuilder::new("HKKAU", 3, v)
                .raw(&Self::kti(acc))
                .raw("");
            if let Some(t) = &touchdown {
                b = b.de(&[t]);
            }
            let r = match self.request(ctx, "HKKAU", b.build()).await {
                Ok(r) => r,
                Err(e) => {
                    failed(label, "HKKAU", &e);
                    return;
                }
            };
            let entries: Vec<&syntax::Segment> = r.all("HIKAU").collect();
            total += entries.len();
            eprintln!(
                "GiroCrab Diagnose: Konto {}: Antwort auf HKKAU: Codes [{}], Segmente [{}], {} HIKAU",
                mask(label),
                codes(&r),
                reply_segments(&r),
                entries.len()
            );
            // the layout tells the fields apart (number, year, collected J/N …)
            for s in entries {
                eprintln!(
                    "GiroCrab Diagnose: Konto {}: HIKAU v{}: {}",
                    mask(label),
                    s.version(),
                    layout(s)
                );
            }
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                break;
            }
        }
        eprintln!(
            "GiroCrab Diagnose: Konto {}: Auszugsübersicht: {total} Einträge",
            mask(label)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_protocol_values_pass() {
        assert_eq!(segment_id("HIEKA"), Some("HIEKA"));
        assert_eq!(segment_id("Max M"), None);
        assert_eq!(segment_id("DE0012"), None);
        assert_eq!(return_code("3040"), Some("3040"));
        assert_eq!(return_code("Kein Auszug"), None);
    }

    #[test]
    fn values_are_reported_as_classes() {
        let t = |s: &str| syntax::Value::Text(s.into());
        assert_eq!(class(&t("Max Mustermann")), "Text");
        assert_eq!(class(&t("DE00123456789")), "Text");
        assert_eq!(class(&t("20261130")), "Datum");
        assert_eq!(class(&t("11")), "Zahl");
        assert_eq!(class(&t("J")), "J");
        assert_eq!(class(&t("")), "leer");
        assert_eq!(class(&syntax::Value::Binary(b"%PDF-1.4".to_vec())), "PDF");
        assert_eq!(class(&syntax::Value::Binary(vec![1, 2])), "Binär");
    }

    #[test]
    fn codes_keep_neither_text_nor_parameters() {
        let reply = BankReply {
            segments: Vec::new(),
            codes: vec![
                ("3060".into(), None, "Bitte beachten Sie".into(), vec![]),
                (
                    "3040".into(),
                    Some(3),
                    "Konto DE00123456789".into(),
                    vec!["Max Mustermann".into()],
                ),
                ("Max".into(), Some(9), String::new(), vec![]),
            ],
            sent: [(3, "HKEKA".to_string())].into_iter().collect(),
        };
        assert_eq!(codes(&reply), "3060, 3040@HKEKA, ????");
    }

    #[test]
    fn account_label_keeps_only_two_characters() {
        assert_eq!(mask("DE00123456789"), "…89");
        assert_eq!(mask("7"), "…7");
    }
}
