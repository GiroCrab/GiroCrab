//! Standing orders (Dauerauftrag Bestand): fetches them with HKCDB and reads
//! HICDB (v1/v2) and the pain.001 it carries. Field layout after the public DK
//! specification (as mirrored in hbci4java): header, KTI, SEPA descriptor,
//! pain.001 (binary), order id, schedule (first date, M/W, interval, execution
//! day, [v2: time,] last date), suspension, "may change", "may skip", "may
//! delete" (the three flags are optional: empty means the bank does not forbid it).

use super::syntax::{Segment, SegmentBuilder};
use super::{FinTsConnector, SepaAccount, camt, sepa};
use crate::connectors::{ConnectContext, RemoteStandingOrder};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;

/// One HICDB segment; `None` when it lacks account, schedule or payment.
fn parse_hicdb(seg: &Segment, account_ref: &str) -> Option<RemoteStandingOrder> {
    let first = super::fints_date(seg.get(5, 0))?;
    let time_unit = seg.get(5, 1).to_string();
    if time_unit != "M" && time_unit != "W" {
        return None;
    }
    let interval: u32 = seg.get(5, 2).parse().ok().filter(|n| *n > 0)?;
    let exec_day: u32 = seg.get(5, 3).parse().ok()?;
    // DauerDetails: v1 ends with the last date (component 4); v2 puts the time of
    // day (HHMMSS) in between, so the last date is component 5. An entered but
    // unreadable last date would make the order look endless: skip it then.
    let last_cell = seg.get(5, if seg.version() >= 2 { 5 } else { 4 });
    let last = if last_cell.is_empty() {
        None
    } else {
        Some(super::fints_date(last_cell)?)
    };
    let xml = crate::text::decode_xml_bytes(seg.binary(3)?);
    let pay = pain_payment(&xml)?;
    // Optional elements: some banks (seen at the Berliner Sparkasse) leave all three empty.
    // Only an explicit "N" forbids; the order job still checks BPD, UPD and the bank's reply.
    let not_forbidden = |e: usize| seg.get(e, 0) != "N";
    Some(RemoteStandingOrder {
        account_ref: account_ref.to_string(),
        order_id: seg.get(4, 0).to_string(),
        recipient_name: pay.name,
        recipient_iban: pay.iban,
        amount_cents: pay.cents,
        purpose: pay.purpose,
        first_date: first,
        last_date: last,
        time_unit,
        interval,
        exec_day,
        can_change: not_forbidden(7) && !pay.structured_reference,
        can_delete: not_forbidden(9),
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct PainPayment {
    pub name: String,
    pub iban: String,
    pub cents: i64,
    pub purpose: String,
    /// Has a structured reference (`Strd`). `build_pain001` writes only `Ustrd`, so a changed
    /// order would lose it: such an order is not offered for changing (#4097).
    pub structured_reference: bool,
}

/// First payment of a pain.001: creditor name, IBAN, amount, purpose. A
/// small tag scanner (namespace prefixes ignored): the file is only read.
pub(super) fn pain_payment(xml: &str) -> Option<PainPayment> {
    let tx = tag_start(xml, "CdtTrfTxInf", 0)?;
    let amount = tag_text(xml, "InstdAmt", tx)?;
    let cents = crate::money::decimal(&amount, '.').and_then(crate::money::cents)?;
    let cdtr = tag_start(xml, "Cdtr", tx).unwrap_or(tx);
    let name = tag_text(xml, "Nm", cdtr).unwrap_or_default();
    let acct = tag_start(xml, "CdtrAcct", tx).unwrap_or(tx);
    let iban = tag_text(xml, "IBAN", acct)?;
    let purpose = tag_text(xml, "Ustrd", tx).unwrap_or_default();
    Some(PainPayment {
        name,
        iban: iban.replace(' ', ""),
        cents,
        purpose,
        structured_reference: tag_start(xml, "Strd", tx).is_some(),
    })
}

/// Offset just after the first `<Tag …>` at or after `from` (any prefix).
pub(super) fn tag_start(xml: &str, tag: &str, from: usize) -> Option<usize> {
    let mut pos = from;
    while let Some(i) = xml[pos..].find('<') {
        let open = pos + i + 1;
        let end = xml[open..].find('>')? + open;
        let inner = xml[open..end].trim_end_matches('/');
        let name = inner.split_whitespace().next().unwrap_or("");
        let local = name.rsplit(':').next().unwrap_or(name);
        if local == tag && !name.starts_with('/') {
            return Some(end + 1);
        }
        pos = end + 1;
    }
    None
}

pub(super) fn tag_text(xml: &str, tag: &str, from: usize) -> Option<String> {
    let start = tag_start(xml, tag, from)?;
    let end = xml[start..].find('<')? + start;
    Some(camt::unescape(xml[start..end].trim()))
}

/// The bank answered 9040 ("Fehlende Berechtigung") for the HKCDB segment itself (#3310): it does
/// not let this dialog read standing orders. A refused login never gets this far (the dialog init
/// fails first), so nothing is wrong with the PIN and the next fetch may be allowed again.
/// Only when that is all the reply says (with the message-level 9050 "teilweise fehlerhaft"):
/// any other error in it stays a warning. `BankReply::check` joins the codes with " / ".
pub(super) fn refused_for_this_dialog(e: &CoreError) -> bool {
    refused_job(e, "HKCDB")
}

/// [`refused_for_this_dialog`] for any job (HKCSB reads scheduled transfers the same way).
pub(super) fn refused_job(e: &CoreError, job: &str) -> bool {
    let CoreError::Bank { message, .. } = e else {
        return false;
    };
    let refusal = format!("9040 [{job} #");
    message.contains(&refusal)
        && message
            .split(" / ")
            .all(|part| part.starts_with(&refusal) || part.starts_with("9050 [Nachricht]"))
}

impl FinTsConnector {
    /// HKCDB: the standing orders of an account (all pages) and how many HICDB
    /// the client could not read (no schedule or no payment in the pain.001).
    /// Those are left out of the list; the caller says so (#1902).
    pub(super) async fn standing_orders(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
        label: &str,
    ) -> CoreResult<(Vec<RemoteStandingOrder>, usize)> {
        let v = self.version("HKCDB");
        let descriptor = self
            .pain_version("HKCDB")
            .unwrap_or(sepa::PainVersion::V03)
            .descriptor();
        let mut out = Vec::new();
        let mut unreadable = 0;
        let mut touchdown: Option<String> = None;
        for _ in 0..20 {
            let mut seg = SegmentBuilder::new("HKCDB", 3, v)
                .raw(&Self::kti(acc))
                .de(&[descriptor]);
            if let Some(t) = &touchdown {
                // order id and max. entries empty, then the touchdown
                seg = seg.raw("").raw("").de(&[t]);
            }
            let r = self.request(ctx, "HKCDB", seg.build()).await?;
            for s in r.all("HICDB") {
                match parse_hicdb(s, label) {
                    Some(o) => out.push(o),
                    None => unreadable += 1,
                }
            }
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                return Ok((out, unreadable));
            }
        }
        // 20 pages and the bank still has more: not complete, so the caller keeps the stored list
        Err(CoreError::Bank {
            code: "HKCDB".into(),
            message: tr("Die Bank lieferte die Daueraufträge nicht vollständig (zu viele Seiten).")
                .into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::fints::syntax::parse_response;

    fn bank_err(message: &str) -> CoreError {
        CoreError::Bank {
            code: "9050".into(),
            message: message.into(),
        }
    }

    #[test]
    fn a_hkcdb_refusal_alone_is_recognised() {
        assert!(refused_for_this_dialog(&bank_err(
            "9050 [Nachricht] Teilweise liegen Fehler vor. / 9040 [HKCDB #3] Fehlende Berechtigung (missing-permission)"
        )));
    }

    #[test]
    fn another_error_in_the_same_reply_keeps_it_a_warning() {
        // a second error would vanish into the hint
        assert!(!refused_for_this_dialog(&bank_err(
            "9050 [Nachricht] Teilweise liegen Fehler vor. / 9040 [HKCDB #3] Fehlende Berechtigung / 9010 [HKCDB #3] Verarbeitung nicht möglich"
        )));
        // 9040 on another segment is no refusal of the standing orders
        assert!(!refused_for_this_dialog(&bank_err(
            "9040 [HKKAZ #3] Fehlende Berechtigung"
        )));
        assert!(!refused_for_this_dialog(&CoreError::SessionClosed));
    }

    const PAIN: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Document xmlns="urn:iso:std:iso:20022:tech:xsd:pain.001.001.03"><CstmrCdtTrfInitn><GrpHdr><MsgId>X</MsgId></GrpHdr><PmtInf><Dbtr><Nm>Ich</Nm></Dbtr><DbtrAcct><Id><IBAN>DE02120300000000202051</IBAN></Id></DbtrAcct><CdtTrfTxInf><Amt><InstdAmt Ccy="EUR">850.00</InstdAmt></Amt><Cdtr><Nm>Hausverwaltung &amp; Co</Nm></Cdtr><CdtrAcct><Id><IBAN>DE89370400440532013000</IBAN></Id></CdtrAcct><RmtInf><Ustrd>Miete Dezember</Ustrd></RmtInf></CdtTrfTxInf></PmtInf></CstmrCdtTrfInitn></Document>"#;

    #[test]
    fn reads_the_payment_of_a_pain001() {
        let p = pain_payment(PAIN).unwrap();
        assert_eq!(p.name, "Hausverwaltung & Co");
        assert_eq!(p.iban, "DE89370400440532013000");
        assert_eq!(p.cents, 85_000);
        assert_eq!(p.purpose, "Miete Dezember");
        // The debtor's data is not mistaken for the creditor's.
        assert!(pain_payment("<Document/>").is_none());
    }

    fn hicdb_v(version: u32, details: &str) -> Segment {
        hicdb_flags(version, details, "J+N+J")
    }

    /// `flags`: the elements "may change + may skip + may delete" as the bank sends them.
    fn hicdb_flags(version: u32, details: &str, flags: &str) -> Segment {
        hicdb_pain(PAIN, version, details, flags)
    }

    fn hicdb_pain(pain: &str, version: u32, details: &str, flags: &str) -> Segment {
        let mut raw = format!(
            "HICDB:5:{version}:3+DE02120300000000202051:BYLADEM1001:::280:12030000+urn?:iso?:std?:iso?:20022?:tech?:xsd?:pain.001.001.03+@{}@",
            pain.len()
        )
        .into_bytes();
        raw.extend_from_slice(pain.as_bytes());
        raw.extend_from_slice(format!("+AB12CD+{details}++{flags}'").as_bytes());
        parse_response(&raw).unwrap().remove(0)
    }

    fn hicdb(details: &str) -> Segment {
        hicdb_v(1, details)
    }

    #[test]
    fn reads_a_monthly_order_v1() {
        let o = parse_hicdb(&hicdb("20260101:M:1:1:20261201"), "acc").unwrap();
        assert_eq!(o.order_id, "AB12CD");
        assert_eq!(
            (o.first_date.as_str(), o.last_date.as_deref()),
            ("2026-01-01", Some("2026-12-01"))
        );
        assert_eq!((o.time_unit.as_str(), o.interval, o.exec_day), ("M", 1, 1));
        assert_eq!(
            (o.amount_cents, o.recipient_iban.as_str()),
            (85_000, "DE89370400440532013000")
        );
        assert!(o.can_change && o.can_delete);
    }

    #[test]
    fn open_ended_and_v2_with_time() {
        let o = parse_hicdb(&hicdb("20260105:W:2:3"), "acc").unwrap();
        assert_eq!(
            (o.time_unit.as_str(), o.interval, o.exec_day, o.last_date),
            ("W", 2, 3, None)
        );
        let o = parse_hicdb(&hicdb_v(2, "20260105:M:3:31:120000:20270101"), "acc").unwrap();
        assert_eq!(o.last_date.as_deref(), Some("2027-01-01"));
        // v2 without a last date but with a time: open-ended, the time is no end date.
        let o = parse_hicdb(&hicdb_v(2, "20260105:M:3:31:120000"), "acc").unwrap();
        assert_eq!(o.last_date, None);
    }

    #[test]
    fn empty_flags_do_not_forbid_changing_or_deleting() {
        // v2 as the Berliner Sparkasse sends it: the three flag elements are empty
        let o = parse_hicdb(&hicdb_flags(2, "20260105:M:1:1:120000", "++"), "acc").unwrap();
        assert!(o.can_change && o.can_delete);
    }

    #[test]
    fn an_explicit_n_still_forbids() {
        let o = parse_hicdb(&hicdb_flags(1, "20260105:M:1:1", "N+J+N"), "acc").unwrap();
        assert!(!o.can_change && !o.can_delete);
        let o = parse_hicdb(&hicdb_flags(1, "20260105:M:1:1", "J+J+N"), "acc").unwrap();
        assert!(o.can_change && !o.can_delete);
    }

    #[test]
    fn an_order_with_a_structured_reference_cannot_be_changed() {
        // A change would send the order back without the reference (#4097).
        let pain = PAIN.replace(
            "<Ustrd>Miete Dezember</Ustrd>",
            "<Strd><CdtrRefInf><Ref>RF18539007547034</Ref></CdtrRefInf></Strd>",
        );
        let o = parse_hicdb(&hicdb_pain(&pain, 1, "20260105:M:1:1", "J+N+J"), "acc").unwrap();
        assert!(!o.can_change && o.can_delete);
    }

    #[test]
    fn numeric_character_references_are_decoded() {
        let pain = PAIN
            .replace("Hausverwaltung &amp; Co", "M&#252;ller &amp; S&#xF6;hne")
            .replace("Miete Dezember", "A &amp;lt; B");
        let p = pain_payment(&pain).unwrap();
        assert_eq!(p.name, "Müller & Söhne");
        assert_eq!(p.purpose, "A &lt; B");
    }

    #[test]
    fn unreadable_last_date_is_skipped_not_endless() {
        assert!(parse_hicdb(&hicdb("20260101:M:1:1:2026-12"), "acc").is_none());
    }

    #[test]
    fn broken_schedule_is_skipped() {
        assert!(parse_hicdb(&hicdb("20260105:X:1:1"), "acc").is_none());
        assert!(parse_hicdb(&hicdb("20260105:M:0:1"), "acc").is_none());
    }
}
