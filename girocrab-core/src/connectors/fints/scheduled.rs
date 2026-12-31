//! Scheduled transfers (Terminüberweisungen): fetched with HKCSB and read from HICSB (v1).
//! Field layout after the public DK specification (as mirrored in hbci4java): header, KTI,
//! SEPA descriptor, pain.001 (binary), order id, "may delete", "may change". The execution
//! date is the `ReqdExctnDt` of the pain.001. The two flags are optional: empty means the bank
//! does not forbid it (the Berliner Sparkasse leaves them empty on standing orders, too).

use super::standing::{pain_payment, refused_job, tag_start, tag_text};
use super::standing_order::StandingTail;
use super::syntax::{Segment, SegmentBuilder};
use super::{FinTsConnector, PreparedOrder, SepaAccount, sepa};
use crate::connectors::{ConnectContext, Phase, RemoteScheduledTransfer, ScheduledTransferJob};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::models::ScheduledTransferAction;

/// One HICSB segment; `None` when the pain.001 holds no single readable payment with a date.
fn parse_hicsb(seg: &Segment, account_ref: &str) -> Option<RemoteScheduledTransfer> {
    let xml = crate::text::decode_xml_bytes(seg.binary(3)?);
    let pay = pain_payment(&xml)?;
    let tx = tag_start(&xml, "CdtTrfTxInf", 0)?;
    // one payment per order: a collective order cannot be shown or changed as one line
    if tag_start(&xml, "CdtTrfTxInf", tx).is_some() {
        return None;
    }
    let end_to_end_id = tag_text(&xml, "EndToEndId", tx)
        .filter(|id| !id.eq_ignore_ascii_case("NOTPROVIDED"))
        .unwrap_or_default();
    // Which of the two flags means "delete" and which "change" differs between format versions
    // and banks; only an order both forbid is shown as fixed. A bank refusing the other one says so.
    let allowed = seg.get(5, 0) != "N" || seg.get(6, 0) != "N";
    Some(RemoteScheduledTransfer {
        account_ref: account_ref.to_string(),
        order_id: seg.get(4, 0).to_string(),
        end_to_end_id,
        recipient_name: pay.name,
        recipient_iban: pay.iban,
        amount_cents: pay.cents,
        purpose: pay.purpose,
        execution_date: execution_date(&xml)?,
        can_delete: allowed,
        can_change: allowed && !pay.structured_reference,
    })
}

/// `ReqdExctnDt` of a pain.001: the date itself (`.03`) or, in `.09`, in a `Dt` below it.
fn execution_date(xml: &str) -> Option<String> {
    let at = tag_start(xml, "ReqdExctnDt", 0)?;
    let text = tag_text(xml, "ReqdExctnDt", 0)
        .filter(|t| !t.is_empty())
        .or_else(|| tag_text(xml, "Dt", at))?;
    let day = text.get(..10)?;
    crate::dates::parse_iso(day)?;
    Some(day.to_string())
}

/// How a HKCSB answer ends the list.
#[derive(Debug, PartialEq)]
enum Paging {
    /// no 3040: the list is complete
    Done,
    /// 3040 with a touchdown point: ask for the next page
    Next(String),
    /// 3040 without a usable touchdown point: more orders exist, but they cannot be asked for
    Cut,
}

/// `code3040`: the parameters of a 3040 in the answer, if there is one; `answered`: it holds any
/// return code. Without one it is no FinTS answer and proves no empty list.
fn paging(code3040: Option<&[String]>, answered: bool) -> Paging {
    match code3040 {
        None if !answered => Paging::Cut,
        None => Paging::Done,
        Some(p) => match p.first().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            Some(t) => Paging::Next(t.to_string()),
            None => Paging::Cut,
        },
    }
}

impl FinTsConnector {
    /// HKCSB: the scheduled transfers of an account (all pages), how many HICSB the client
    /// could not read, and whether the list ended (false: a 3040 without a touchdown point).
    pub(super) async fn scheduled_transfers(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
        label: &str,
    ) -> CoreResult<(Vec<RemoteScheduledTransfer>, usize, bool)> {
        let v = self.version("HKCSB");
        let descriptor = self
            .pain_version("HKCSB")
            .unwrap_or(sepa::PainVersion::V03)
            .descriptor();
        let mut out = Vec::new();
        let mut unreadable = 0;
        let mut touchdown: Option<String> = None;
        for _ in 0..20 {
            let mut seg = SegmentBuilder::new("HKCSB", 3, v)
                .raw(&Self::kti(acc))
                .de(&[descriptor]);
            if let Some(t) = &touchdown {
                // start date, end date and max. entries empty, then the touchdown
                seg = seg.raw("").raw("").raw("").de(&[t]);
            }
            let r = self.request(ctx, "HKCSB", seg.build()).await?;
            for s in r.all("HICSB") {
                match parse_hicsb(s, label) {
                    Some(o) => out.push(o),
                    None => unreadable += 1,
                }
            }
            match paging(r.code("3040").map(|c| c.3.as_slice()), !r.codes.is_empty()) {
                Paging::Done => return Ok((out, unreadable, true)),
                Paging::Next(t) => touchdown = Some(t),
                Paging::Cut => return Ok((out, unreadable, false)),
            }
        }
        Err(CoreError::Bank {
            code: "HKCSB".into(),
            message: tr(
                "Die Bank lieferte die Terminüberweisungen nicht vollständig (zu viele Seiten).",
            )
            .into(),
        })
    }
}

/// The change or deletion (HKCSA / HKCSL) as it is sent: header, KTI, descriptor, the pain.001
/// with the order's data (and its execution date), then the bank's order id. Pure, so a test
/// can follow the values from the job to the segment bytes.
pub(super) fn scheduled_order(
    job: &ScheduledTransferJob,
    acc: &SepaAccount,
    seg_id: &'static str,
    version: sepa::PainVersion,
) -> CoreResult<PreparedOrder> {
    let header = sepa::PainHeader::new(&job.source_owner);
    let xml = sepa::build_pain001(&sepa::Pain001 {
        message_id: &header.message_id,
        created: &header.created,
        execution_date: &job.execution_date,
        debtor_name: header.owner,
        debtor_iban: &acc.iban,
        debtor_bic: &acc.bic,
        creditor_name: &job.recipient_name,
        creditor_iban: &job.recipient_iban,
        creditor_bic: job.recipient_bic.as_deref(),
        amount_cents: job.amount_cents,
        purpose: &job.purpose,
        version,
        end_to_end_id: &job.end_to_end_id,
        instant: false,
    })?;
    Ok(PreparedOrder {
        seg_id,
        kti: FinTsConnector::kti(acc),
        descriptor: version.descriptor(),
        xml,
        instant: false,
        recipient_name: job.recipient_name.clone(),
        recipient_iban: job.recipient_iban.clone(),
        batch: None,
        debit_layout: None,
        standing: Some(StandingTail::order_id_only(&job.order_id)),
    })
}

impl FinTsConnector {
    /// Sends HKCSA (change) or HKCSL (delete) + HKTAN process 4, with the name check (VoP) in
    /// front when the bank asks for it (`submit_order`).
    pub(super) async fn start_scheduled_order(
        &mut self,
        ctx: &ConnectContext,
        job: &ScheduledTransferJob,
    ) -> CoreResult<Phase> {
        let seg_id: &'static str = match job.action {
            ScheduledTransferAction::Change => "HKCSA",
            ScheduledTransferAction::Delete => "HKCSL",
        };
        let not_allowed = || CoreError::Bank {
            code: seg_id.into(),
            message: trf(
                "Dieses Konto oder diese Bank erlaubt diese Änderung an der Terminüberweisung per FinTS ({0}) nicht. Bitte in der Banking-App ändern.",
                &[&seg_id],
            ),
        };
        if !self.bank_supports(seg_id) {
            return Err(not_allowed());
        }
        if job.order_id.trim().is_empty() {
            return Err(CoreError::InvalidInput {
                message: tr("Die Bank hat für diese Terminüberweisung keine Auftragsnummer gemeldet. Bitte die Konten neu abrufen.").into(),
            });
        }
        self.require_tan_method(tr("Für Überweisungen ist ein TAN-Verfahren nötig; es wurde keines gefunden. Bitte zuerst eine Synchronisation mit TAN-Verfahren durchführen."))?;
        let Some(acc) = self.source_account(ctx, &job.source_iban, seg_id).await? else {
            return Err(not_allowed());
        };
        let version = self.pain_version(seg_id).unwrap_or(sepa::PainVersion::V03);
        self.old_order_id = job.order_id.clone();
        self.order = Some(scheduled_order(job, &acc, seg_id, version)?);
        self.submit_order(ctx, seg_id).await
    }
}

/// The number a changed order carries now: HICSA names the new and the old one (in the order of
/// the format description: new first), the first that is not the old one.
fn changed_order_id(seg: &Segment, old: &str) -> Option<String> {
    let ids = [seg.get(1, 0), seg.get(2, 0)];
    let id = ids
        .iter()
        .find(|i| !i.is_empty() && **i != old)
        .or_else(|| ids.iter().find(|i| **i == old))?;
    Some((*id).to_string())
}

impl FinTsConnector {
    /// Takes the new order number out of the bank's HICSA (a change gives the order a new one).
    pub(super) fn note_new_order_id(&mut self, reply: &super::BankReply) {
        if let Some(seg) = reply.first("HICSA")
            && let Some(id) = changed_order_id(seg, &self.old_order_id)
        {
            self.new_order_id = Some(id);
        }
    }
}

/// The bank refused HKCSB for this dialog and nothing else went wrong (see
/// `standing::refused_for_this_dialog`).
pub(super) fn refused_for_this_dialog(e: &CoreError) -> bool {
    refused_job(e, "HKCSB")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::fints::syntax::parse_response;

    const PAIN: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Document xmlns="urn:iso:std:iso:20022:tech:xsd:pain.001.001.03"><CstmrCdtTrfInitn><GrpHdr><MsgId>X</MsgId></GrpHdr><PmtInf><ReqdExctnDt>2027-01-15</ReqdExctnDt><Dbtr><Nm>Ich</Nm></Dbtr><DbtrAcct><Id><IBAN>DE02120300000000202051</IBAN></Id></DbtrAcct><CdtTrfTxInf><PmtId><EndToEndId>GC123</EndToEndId></PmtId><Amt><InstdAmt Ccy="EUR">850.00</InstdAmt></Amt><Cdtr><Nm>Hausverwaltung &amp; Co</Nm></Cdtr><CdtrAcct><Id><IBAN>DE89370400440532013000</IBAN></Id></CdtrAcct><RmtInf><Ustrd>Miete Januar</Ustrd></RmtInf></CdtTrfTxInf></PmtInf></CstmrCdtTrfInitn></Document>"#;

    fn hicsb(pain: &str, tail: &str) -> Segment {
        let mut raw = format!(
            "HICSB:5:1:3+DE02120300000000202051:BYLADEM1001:::280:12030000+urn?:iso?:std?:iso?:20022?:tech?:xsd?:pain.001.001.03+@{}@",
            pain.len()
        )
        .into_bytes();
        raw.extend_from_slice(pain.as_bytes());
        raw.extend_from_slice(format!("+{tail}'").as_bytes());
        parse_response(&raw).unwrap().remove(0)
    }

    #[test]
    fn reads_a_scheduled_transfer() {
        let o = parse_hicsb(&hicsb(PAIN, "AB12CD+J+J"), "acc").unwrap();
        assert_eq!(o.order_id, "AB12CD");
        assert_eq!(o.end_to_end_id, "GC123");
        assert_eq!(o.execution_date, "2027-01-15");
        assert_eq!(
            (o.recipient_name.as_str(), o.recipient_iban.as_str()),
            ("Hausverwaltung & Co", "DE89370400440532013000")
        );
        assert_eq!(
            (o.amount_cents, o.purpose.as_str()),
            (85_000, "Miete Januar")
        );
        assert!(o.can_delete && o.can_change);
    }

    #[test]
    fn empty_flags_do_not_forbid_and_only_two_n_do() {
        let o = parse_hicsb(&hicsb(PAIN, "AB12CD++"), "acc").unwrap();
        assert!(o.can_delete && o.can_change);
        // one "N" is ambiguous (the order of the two flags differs): not forbidden
        for tail in ["AB12CD+N+J", "AB12CD+J+N"] {
            let o = parse_hicsb(&hicsb(PAIN, tail), "acc").unwrap();
            assert!(o.can_delete && o.can_change);
        }
        let o = parse_hicsb(&hicsb(PAIN, "AB12CD+N+N"), "acc").unwrap();
        assert!(!o.can_delete && !o.can_change);
    }

    #[test]
    fn a_transfer_with_a_structured_reference_cannot_be_changed() {
        // A change would send the order back without the reference (#4097).
        let xml = PAIN.replace(
            "<Ustrd>Miete Januar</Ustrd>",
            "<Strd><CdtrRefInf><Ref>RF18539007547034</Ref></CdtrRefInf></Strd>",
        );
        let o = parse_hicsb(&hicsb(&xml, "AB12CD+J+J"), "acc").unwrap();
        assert!(!o.can_change && o.can_delete);
    }

    #[test]
    fn execution_date_is_read_from_pain_001_09_too() {
        let xml = PAIN.replace(
            "<ReqdExctnDt>2027-01-15</ReqdExctnDt>",
            "<ReqdExctnDt><Dt>2027-02-01</Dt></ReqdExctnDt>",
        );
        let o = parse_hicsb(&hicsb(&xml, "AB12CD++"), "acc").unwrap();
        assert_eq!(o.execution_date, "2027-02-01");
    }

    #[test]
    fn notprovided_end_to_end_id_is_none_and_a_missing_date_is_unreadable() {
        let xml = PAIN.replace("GC123", "NOTPROVIDED");
        assert_eq!(
            parse_hicsb(&hicsb(&xml, "AB12CD++"), "acc")
                .unwrap()
                .end_to_end_id,
            ""
        );
        let no_date = PAIN.replace("<ReqdExctnDt>2027-01-15</ReqdExctnDt>", "");
        assert!(parse_hicsb(&hicsb(&no_date, "AB12CD++"), "acc").is_none());
    }

    #[test]
    fn a_collective_order_is_unreadable() {
        let tx_start = PAIN.find("<CdtTrfTxInf>").unwrap();
        let tx_end = PAIN.find("</CdtTrfTxInf>").unwrap() + "</CdtTrfTxInf>".len();
        let second = &PAIN[tx_start..tx_end];
        let xml = PAIN.replace(second, &format!("{second}{second}"));
        assert!(parse_hicsb(&hicsb(&xml, "AB12CD++"), "acc").is_none());
    }

    fn job(action: ScheduledTransferAction) -> ScheduledTransferJob {
        ScheduledTransferJob {
            action,
            row_id: 1,
            source_iban: "DE02120300000000202051".into(),
            source_owner: "Max Muster".into(),
            order_id: "AB12CD".into(),
            end_to_end_id: "GC123".into(),
            recipient_name: "Hausverwaltung".into(),
            recipient_iban: "DE89370400440532013000".into(),
            recipient_bic: None,
            amount_cents: 85_000,
            purpose: "Miete Januar".into(),
            execution_date: "2027-01-15".into(),
        }
    }

    fn account() -> SepaAccount {
        SepaAccount {
            iban: "DE02120300000000202051".into(),
            bic: "BYLADEM1001".into(),
            account_number: String::new(),
            sub_account: String::new(),
            blz: "12030000".into(),
            full_kti: false,
        }
    }

    #[test]
    fn hicsa_gives_the_new_order_number() {
        let seg = parse_response(b"HICSA:7:1:5+NEW123+OLD456'")
            .unwrap()
            .remove(0);
        assert_eq!(changed_order_id(&seg, "OLD456").as_deref(), Some("NEW123"));
        let seg = parse_response(b"HICSA:7:1:5+OLD456'").unwrap().remove(0);
        assert_eq!(changed_order_id(&seg, "OLD456").as_deref(), Some("OLD456"));
        let seg = parse_response(b"HICSA:7:1:5'").unwrap().remove(0);
        assert_eq!(changed_order_id(&seg, "OLD456"), None);
    }

    #[test]
    fn change_and_delete_carry_the_date_and_end_with_the_order_id() {
        for (action, seg_id) in [
            (ScheduledTransferAction::Change, "HKCSA"),
            (ScheduledTransferAction::Delete, "HKCSL"),
        ] {
            let o =
                scheduled_order(&job(action), &account(), seg_id, sepa::PainVersion::V03).unwrap();
            assert!(
                o.xml.contains("<ReqdExctnDt>2027-01-15</ReqdExctnDt>"),
                "{}",
                o.xml
            );
            assert!(o.xml.contains("GC123") && o.xml.contains("<InstdAmt Ccy=\"EUR\">850.00<"));
            let seg = o
                .standing
                .as_ref()
                .unwrap()
                .append(
                    SegmentBuilder::new(seg_id, 3, 1)
                        .raw(&o.kti)
                        .de(&[o.descriptor])
                        .binary(o.xml.as_bytes()),
                )
                .build();
            // header, KTI, descriptor, pain.001 (binary), then only the bank's order id
            assert!(seg.starts_with(format!("{seg_id}:3:1+").as_bytes()));
            assert!(
                seg.ends_with(b"+AB12CD'"),
                "{}",
                String::from_utf8_lossy(&seg)
            );
        }
    }

    #[test]
    fn what_hkcsb_reads_is_what_a_change_sends_back() {
        let o = scheduled_order(
            &job(ScheduledTransferAction::Change),
            &account(),
            "HKCSA",
            sepa::PainVersion::V03,
        )
        .unwrap();
        let read = parse_hicsb(&hicsb(&o.xml, "AB12CD++"), "acc").unwrap();
        assert_eq!(read.execution_date, "2027-01-15");
        assert_eq!(read.end_to_end_id, "GC123");
        assert_eq!(read.recipient_iban, "DE89370400440532013000");
        assert_eq!(
            (read.amount_cents, read.purpose.as_str()),
            (85_000, "Miete Januar")
        );
    }

    #[test]
    fn a_3040_without_a_touchdown_point_cuts_the_list() {
        assert_eq!(paging(None, true), Paging::Done);
        // an empty body has no return code either
        assert_eq!(paging(None, false), Paging::Cut);
        assert_eq!(
            paging(Some(&["T42".to_string()]), true),
            Paging::Next("T42".into())
        );
        assert_eq!(paging(Some(&[]), true), Paging::Cut);
        assert_eq!(paging(Some(&[" ".to_string()]), true), Paging::Cut);
    }

    #[test]
    fn a_hkcsb_refusal_alone_is_recognised() {
        let e = CoreError::Bank {
            code: "9050".into(),
            message: "9050 [Nachricht] Teilweise liegen Fehler vor. / 9040 [HKCSB #3] Fehlende Berechtigung".into(),
        };
        assert!(refused_for_this_dialog(&e));
        let other = CoreError::Bank {
            code: "9040".into(),
            message: "9040 [HKCDB #3] Fehlende Berechtigung".into(),
        };
        assert!(!refused_for_this_dialog(&other));
    }
}
