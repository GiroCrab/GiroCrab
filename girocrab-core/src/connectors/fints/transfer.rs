//! Payment orders: single and batch transfers (HKCCS/HKCSE/HKIPZ/HKCCM), the
//! name check (Verification of Payee) and how the bank's replies decide
//! between executed, rejected and unknown.

use serde::{Deserialize, Serialize};

use super::bpd::is_segment_code;
use super::dialog::demands_sca;
use super::syntax::{Segment, SegmentBuilder};
use super::{BankReply, FinTsConnector, PreparedOrder, SepaAccount, Vop, sepa};
use crate::connectors::{
    BatchTransferJob, ConnectContext, PayeeCheck, PayeeMatch, Phase, TransferJob, TransferResult,
};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};

/// What the bank allows for batch transfers (BPD HICCMS).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct BatchParams {
    /// Most payments in one order, 0 = not stated.
    pub(super) max_count: u32,
    /// The order must carry the control sum (Summenfeld).
    pub(super) sum_required: bool,
    /// The bank accepts "one booking per payment".
    pub(super) single_booking_allowed: bool,
}

/// HICCMS: header, max. orders, signatures, security class, then the
/// parameter DEG: max. payments, Summenfeld required, single booking
/// allowed, pain descriptors. Tolerates missing fields (stricter reading
/// is only possible against a real BPD).
pub(super) fn parse_batch_params(seg: &Segment) -> BatchParams {
    let flag = |s: &str| s == "J";
    BatchParams {
        max_count: seg.get(4, 0).parse().unwrap_or(0),
        sum_required: flag(seg.get(4, 1)),
        single_booking_allowed: flag(seg.get(4, 2)),
    }
}

/// Longest wait between two name-check polls, and in total.
const VOP_POLL_WAIT_MAX: std::time::Duration = std::time::Duration::from_secs(3);
const VOP_POLL_TOTAL_MAX: std::time::Duration = std::time::Duration::from_secs(25);

/// What a bank reply means for a transfer order.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum OrderReply {
    /// The bank confirmed that it took or executed the order.
    Accepted,
    /// The bank wants a TAN or an approval in the app first.
    AwaitingApproval,
    /// Clearly not executed; report the bank's error.
    Rejected,
    /// Instant order clearly not executed; the user may send it as a
    /// regular transfer (new order, new approval).
    InstantDeclined(String),
    /// The order may have been executed.
    Unknown(String),
}

/// PIN/TAN/approval/SCA errors: the order was certainly not executed.
pub(super) fn is_auth_error(code: &str) -> bool {
    code.starts_with("99") || matches!(code, "9075" | "9076" | "9078")
}

/// "Status indifferent": the bank does not know itself whether it processed the order.
const STATUS_INDIFFERENT: &str = "9000";

/// "Doppeleinreichung": the bank says that it already has this order. GiroCrab sends it once, so
/// the first one may be on its way (#4252).
const DUPLICATE: &str = "9390";

/// Message-level codes that say nothing about the order itself.
fn is_generic_error(code: &str) -> bool {
    matches!(code, "9010" | "9050" | "9800")
}

/// Order-specific rejections after the approval that unambiguously mean "not executed" (invalid
/// order, limit exceeded, account is blocked). Not 9210: it also means "reference unknown", which is
/// what a bank answers once it has carried an instant payment out (#1121). A direct-debit group stays
/// a refusal, which keeps the files of its run.
fn is_clear_rejection(code: &str, debit: bool) -> bool {
    matches!(code, "9380" | "9391") || (code == "9210" && debit)
}

/// Codes that leave an order open, or say that it came to nothing: 0031 withdrawn; 3042 recipient's
/// bank silent, money back; 3918 further TAN; 0030 and 3955-3957 approval wanted or open.
const LEFT_OPEN: [&str; 7] = ["0030", "0031", "3042", "3918", "3955", "3956", "3957"];

/// 0020 executed, 0021 changed and approved; 3045: the bank handed the instant payment over and wants
/// its status asked for (#1121).
fn is_executed(code: &str, instant: bool) -> bool {
    matches!(code, "0020" | "0021") || (instant && code == "3045")
}

fn is_order(segment: &str) -> bool {
    !["HNSHK", "HNSHA", "HKVPP", "HKVPA", "HKTAN"].contains(&segment)
}

/// The message `reply` answers carried an order, not only its name check or approval.
fn sends_order(reply: &BankReply) -> bool {
    reply.sent.values().any(|id| is_order(id))
}

/// "Executed", said of the order or of the approval that went along with it.
fn order_executed(reply: &BankReply, instant: bool) -> bool {
    reply.codes.iter().any(|c| {
        let sent = c.1.and_then(|n| reply.sent.get(&n));
        is_executed(&c.0, instant) && sent.is_some_and(|id| is_order(id) || id == "HKTAN")
    })
}

/// The bank may have the order, taken or waiting for its approval, so it must not get it again. Not if
/// it wants the name confirmed first (3945): that goes out with the order, unless it is executed.
/// 3091 says that the order needs no such confirmation.
fn may_have_order(reply: &BankReply, instant: bool) -> bool {
    let open = LEFT_OPEN.iter().any(|code| reply.has(code));
    let taken = sends_order(reply) && (reply.has("3091") || says_executed(reply, instant));
    order_executed(reply, instant) || (!reply.has("3945") && (open || taken))
}

/// A code about the whole message speaks for the order: not when a name check went along (it does
/// not say which part it means) or the message only asked for the result of one (no HKTAN).
fn message_is_the_order(reply: &BankReply) -> bool {
    let sent = |id: &str| reply.sent.values().any(|s| s == id);
    sent("HKTAN") && !sent("HKVPP")
}

/// "Executed", said of the whole message, whatever it carried.
fn says_executed(reply: &BankReply, instant: bool) -> bool {
    let mut codes = reply.codes.iter();
    codes.any(|c| c.1.is_none() && is_executed(&c.0, instant))
}

/// The bank confirms the order, by the DK list of return codes (2026-02-03): 0010 received, said of
/// the order or its approval (of the whole message it only means that the message arrived, #4252), or
/// executed ([`is_executed`]). Other 0xxx codes do not speak of the order (0025 name check, 0100
/// dialog, 0900 TAN) or not of its acceptance. A warning that the order is still open or came to
/// nothing outweighs the confirmation ([`LEFT_OPEN`], 3945 approval void).
fn confirms_order(reply: &BankReply, instant: bool) -> bool {
    let confirmed = reply.codes.iter().any(|c| {
        (c.0 == "0010" || is_executed(&c.0, instant))
            && match c.1.map(|n| reply.sent.get(&n).map(String::as_str)) {
                None => c.0 != "0010" && message_is_the_order(reply),
                // a segment GiroCrab did not send, the signature, the name check
                Some(None | Some("HNSHK" | "HNSHA" | "HKVPP")) => false,
                // HKVPA has the order executed, but next to the order only the order counts
                Some(Some("HKVPA")) => is_executed(&c.0, instant) && !sends_order(reply),
                Some(Some(_)) => true,
            }
    });
    confirmed && !reply.has("3945") && !LEFT_OPEN.iter().any(|code| reply.has(code))
}

/// An answer without an error: accepted only if the bank says so, else its state is unknown (#4057).
fn accepted_or_unknown(reply: &BankReply, instant: bool) -> OrderReply {
    if confirms_order(reply, instant) {
        OrderReply::Accepted
    } else {
        OrderReply::Unknown(unconfirmed_text(reply))
    }
}

/// Why an answer without an error leaves the order unclear, with what the bank said.
fn unconfirmed_text(reply: &BankReply) -> String {
    let why = tr("Die Bank hat den Auftrag nicht eindeutig bestätigt.");
    let said: Vec<_> = reply
        .codes
        .iter()
        .map(|c| format!("{} {}", c.0, c.2))
        .collect();
    if said.is_empty() {
        return why.into();
    }
    format!("{why} Bank: {}", said.join(" / "))
}

/// Bank errors in user-facing form ("9380 Der Betrag überschreitet …").
fn reason_text(reply: &BankReply) -> String {
    reason_text_with(reply, explain_transfer_code)
}

fn reason_text_with(reply: &BankReply, explain: impl Fn(&BankCode) -> String) -> String {
    let errs = reply.errors();
    let specific: Vec<_> = errs.iter().filter(|e| !is_generic_error(&e.0)).collect();
    let shown: Vec<_> = if specific.is_empty() {
        errs.iter().collect()
    } else {
        specific
    };
    shown
        .iter()
        .map(|e| explain(e))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Reply to the order itself (HKCCS/HKCSE/HKIPZ + HKTAN process 4), i.e.
/// before the user approved anything. Errors here mean the bank refused the
/// order before executing it, unless the reply also confirms the order
/// segment (contradictory: unknown).
#[cfg(test)]
pub(super) fn classify_submit_reply(
    reply: &BankReply,
    instant: bool,
    order_seg: u32,
) -> OrderReply {
    classify_submit_reply_for(reply, instant, false, order_seg)
}

/// `classify_submit_reply` with the kind of order: `debit` for a group of a
/// direct-debit collection run.
pub(super) fn classify_submit_reply_for(
    reply: &BankReply,
    instant: bool,
    debit: bool,
    order_seg: u32,
) -> OrderReply {
    let errs = reply.errors();
    if errs.is_empty() {
        return if demands_sca(reply) {
            OrderReply::AwaitingApproval
        } else {
            accepted_or_unknown(reply, instant)
        };
    }
    let order_confirmed = reply
        .codes
        .iter()
        .any(|c| c.0.starts_with('0') && c.1 == Some(order_seg));
    if order_confirmed
        || order_executed(reply, instant)
        || (message_is_the_order(reply) && says_executed(reply, instant))
        || reply.has(STATUS_INDIFFERENT)
    {
        return OrderReply::Unknown(reason_text(reply));
    }
    // A direct-debit group stays a refusal, with a warning, for the reason given below.
    if !debit && reply.has(DUPLICATE) {
        return OrderReply::Unknown(reason_text(reply));
    }
    if errs.iter().any(|e| is_auth_error(&e.0)) {
        return OrderReply::Rejected;
    }
    // An approval already under way (3955/3956) next to a message-level error:
    // the bank may have taken the order, so its state is unknown. Not for a
    // direct-debit group: a refusal stops the collection run, which keeps its
    // files so the user can reconcile this group and resume the unsent ones;
    // "unknown" would make the clients discard the whole run.
    if !debit && (reply.has("3955") || reply.has("3956")) {
        return OrderReply::Unknown(reason_text(reply));
    }
    if !instant {
        return OrderReply::Rejected;
    }
    // Dialog aborted: without SCA an instant order may already be executed.
    if reply.has("9800") {
        return OrderReply::Unknown(reason_text(reply));
    }
    // Only message-level codes (9010, 9050): the bank refused the message, not
    // the instant order as such (Postbank: "TAN-Gerät nicht bekannt"). A regular
    // transfer would fail the same way, so it is not offered.
    if errs.iter().all(|e| is_generic_error(&e.0)) {
        return OrderReply::Rejected;
    }
    OrderReply::InstantDeclined(reason_text(reply))
}

/// Reply after the user approved the order (TAN / decoupled poll). Only
/// auth errors and clear order rejections count as "not executed"; generic
/// codes, 9800 (dialog aborted) and anything else mean the instant payment
/// may already have been executed.
#[cfg(test)]
pub(super) fn classify_approval_reply(reply: &BankReply, instant: bool) -> OrderReply {
    classify_approval_reply_for(reply, instant, false)
}

/// `classify_approval_reply` with the kind of order: `debit` for a group of a
/// direct-debit collection run.
pub(super) fn classify_approval_reply_for(
    reply: &BankReply,
    instant: bool,
    debit: bool,
) -> OrderReply {
    let errs = reply.errors();
    if errs.is_empty() {
        return accepted_or_unknown(reply, instant);
    }
    // Executed and refused at once: contradictory, as in the reply to the order itself. An approval
    // goes out as HKTAN, or with HKVPA, which has the order executed: either one speaks for it. The
    // signature does not; a segment GiroCrab did not send may mean anything, so it stays unclear.
    let signature = |n: u32| {
        let sent = reply.sent.get(&n).map(String::as_str);
        matches!(sent, Some("HNSHK" | "HNSHA"))
    };
    let executed = reply
        .codes
        .iter()
        .any(|c| is_executed(&c.0, instant) && !c.1.is_some_and(signature));
    // the usual text of 9210 says "refused"
    let reason = reason_text_with(reply, |e| match e.0.as_str() {
        "9210" => explain_code(e, tr(AFTER_APPROVAL)),
        _ => explain_transfer_code(e),
    });
    if executed || reply.has(STATUS_INDIFFERENT) || reply.has(DUPLICATE) {
        return OrderReply::Unknown(reason);
    }
    if errs.iter().any(|e| is_auth_error(&e.0)) {
        return OrderReply::Rejected;
    }
    let specific: Vec<_> = errs.iter().filter(|e| !is_generic_error(&e.0)).collect();
    let clear = !reply.has("9800")
        && !specific.is_empty()
        && specific.iter().all(|e| is_clear_rejection(&e.0, debit));
    match (clear, instant) {
        (true, true) => OrderReply::InstantDeclined(reason),
        (true, false) => OrderReply::Rejected,
        (false, _) => OrderReply::Unknown(reason),
    }
}

/// HIVPPS: (payment status report format, orders that need a name check).
/// Parameter group: max. entries : structured : V/S : batch : count : format : HKxxx …
pub(super) fn vop_parameters(seg: &Segment) -> (String, Vec<String>) {
    let mut format = String::new();
    let mut orders = Vec::new();
    for el in &seg.elements {
        for v in el {
            let t = v.text();
            if format.is_empty() && t.contains("pain.002") {
                format = t.to_string();
            } else if t.starts_with("HK") && is_segment_code(t) {
                // The name check covers HK orders only, never DK ones.
                orders.push(t.to_string());
            }
        }
    }
    (format, orders)
}

/// Max. length of an account holder name (SEPA) and of bank free texts.
pub(super) const VOP_NAME_MAX: usize = 70;
const VOP_TEXT_MAX: usize = 500;

/// `s` without HTML tags (`<b>`, `</b>`, `<br/>`): banks put them into the notices of the name
/// check. A tag is a `<` followed by a letter or `/` up to the next `>`; a tag stands for a space.
fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let is_tag = tail.starts_with('/') || tail.starts_with(|c: char| c.is_ascii_alphabetic());
        match tail.find('>').filter(|_| is_tag) {
            Some(end) => {
                out.push(' ');
                rest = &tail[end + 1..];
            }
            None => {
                out.push('<');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Bank free text for display / the form: HTML tags and control characters dropped,
/// whitespace collapsed, cut to `max` characters.
pub(super) fn clean_bank_text(s: &str, max: usize) -> String {
    strip_html_tags(s)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// The worst result among all codes found: a match must never mask a
/// mismatch. Worst first: RVNM, RVMC, RVNA, PDNG, RCVC.
pub(super) fn worst_vop_code(candidates: &[&str]) -> String {
    ["RVNM", "RVMC", "RVNA", "PDNG", "RCVC"]
        .iter()
        .find(|c| candidates.iter().any(|t| t.contains(*c)))
        .map(|c| c.to_string())
        .unwrap_or_default()
}

/// FinTS VOP 1.02, E.8.1: the flow is steered by return codes, not by the
/// result in HIVPP. A name deviation (also "not applicable") always comes with
/// 3945 and 3090; 3091 tells the client that no HKVPA is needed. 3091 without
/// 3945 and 3090 therefore reports no deviation, even if HIVPP has no result.
pub(super) fn reports_no_deviation(reply: &BankReply) -> bool {
    reply.has("3091") && !reply.has("3945") && !reply.has("3090")
}

/// VOP result codes, worst first.
const VOP_CODES: [&str; 5] = ["RVNM", "RVMC", "RVNA", "PDNG", "RCVC"];

/// VOP result code from HIVPP: the single-transaction result (EVPE) and the
/// results stated in the payment status report; the worst one wins. Whatever
/// cannot be read with certainty counts at least as "could not be checked",
/// never as a match. A match is only taken from an exact EVPE value or from a
/// status element of a well-formed report.
pub(super) fn vop_result_code(h: &Segment) -> String {
    let evpe = h.get(6, 4).trim().to_ascii_uppercase();
    let mut candidates: Vec<String> = Vec::new();
    if VOP_CODES.contains(&evpe.as_str()) {
        candidates.push(evpe);
    } else if !evpe.is_empty() {
        candidates.push("RVNA".into());
    }
    let report = h
        .binary(5)
        .map(crate::text::decode_bank_bytes)
        .unwrap_or_default();
    if !report.trim().is_empty() {
        match report_statuses(&report) {
            Some(read) => {
                if !read.certain {
                    candidates.push("RVNA".into());
                }
                candidates.extend(read.codes);
            }
            // No status at all: a negative code anywhere still counts, a
            // match never; without one the report counts as "not checked".
            None => {
                let negative: Vec<String> = VOP_CODES[..4]
                    .iter()
                    .filter(|c| report.contains(*c))
                    .map(|c| c.to_string())
                    .collect();
                if negative.is_empty() && candidates.is_empty() {
                    candidates.push("RVNA".into());
                }
                candidates.extend(negative);
            }
        }
    }
    let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
    worst_vop_code(&refs)
}

/// True while the bank still reports the name check as pending: PDNG in EVPE
/// or in the report, and no negative result stated. Decides whether polling
/// goes on, independently of whether the report could prove a match: an
/// incomplete report must not end the wait for the bank's final result.
pub(super) fn vop_pending(h: &Segment) -> bool {
    let mut codes: Vec<String> = Vec::new();
    let evpe = h.get(6, 4).trim().to_ascii_uppercase();
    if !evpe.is_empty() {
        codes.push(evpe);
    }
    let report = h
        .binary(5)
        .map(crate::text::decode_bank_bytes)
        .unwrap_or_default();
    if !report.trim().is_empty()
        && let Some(read) = report_statuses(&report)
    {
        codes.extend(read.codes);
    }
    codes.iter().any(|c| c == "PDNG")
        && !codes
            .iter()
            .any(|c| matches!(c.as_str(), "RVNM" | "RVMC" | "RVNA"))
}

/// What a status report states about its transactions.
pub(super) struct ReportStatuses {
    /// Known result codes from `TxSts`, `GrpSts`/`PmtInfSts` and from the
    /// per-status statistics with a count above zero.
    pub(super) codes: Vec<String>,
    /// False if the report could not be parsed, a status element was empty,
    /// unknown or not plain text, or fewer transactions carry a status than
    /// the report announces: then the report must not count as a match.
    pub(super) certain: bool,
}

fn report_child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

/// Status vocabulary of pain.002 that is not a name-check result (group and
/// payment information status).
const PAIN002_STATUSES: [&str; 13] = [
    "ACCP", "ACSC", "ACSP", "ACTC", "ACWC", "ACWP", "ACFC", "PATC", "PART", "RCVD", "RJCT", "CANC",
    "PDNG",
];

/// The results a pain.002 status report states, read with an XML parser:
/// every `TxSts`, the group and payment information status, and the
/// per-status statistics (`NbOfTxsPerSts`) where their count is above zero.
/// The statistics list every status, also with count zero, and `AddtlInf`
/// explains the codes in words; those are not results (Postbank, December
/// 2026: a match was read as "no match" because of them). Comments do not
/// count, CDATA and character references are resolved by the parser.
/// `None`: the report has neither a status nor statistics.
pub(super) fn report_statuses(report: &str) -> Option<ReportStatuses> {
    let body = report.trim_start_matches('\u{feff}').trim_start();
    let body = if body.starts_with("<?xml") {
        body.find("?>").map_or("", |p| &body[p + 2..])
    } else {
        body
    };
    // A wrapper element lets several top-level elements parse; a document
    // that was complete stays complete inside it.
    let wrapped = format!("<r>{body}</r>");
    let Ok(doc) = roxmltree::Document::parse(&wrapped) else {
        // Truncated or not well-formed: never a match; a negative code still counts.
        let codes = VOP_CODES[..4]
            .iter()
            .filter(|c| report.contains(*c))
            .map(|c| c.to_string())
            .collect();
        return Some(ReportStatuses {
            codes,
            certain: false,
        });
    };
    let text_of = |n: roxmltree::Node| -> Option<String> {
        if n.children().any(|c| c.is_element()) {
            return None;
        }
        let t: String = n
            .children()
            .filter(|c| c.is_text())
            .filter_map(|c| c.text())
            .collect();
        Some(t.trim().to_ascii_uppercase())
    };
    let mut codes: Vec<String> = Vec::new();
    let mut certain = true;
    let mut any = false;
    let mut tx = 0usize;
    // A result stated for the transaction itself (TxSts) or for its group or
    // payment block with a name-check code; statistics alone are aggregate
    // evidence and never waive the payer's review.
    let mut definite = false;
    let add = |codes: &mut Vec<String>, c: &str| {
        if !codes.iter().any(|x| x == c) {
            codes.push(c.to_string());
        }
    };
    for n in doc.descendants().filter(|n| n.is_element()) {
        match n.tag_name().name() {
            "TxSts" => {
                any = true;
                tx += 1;
                match text_of(n) {
                    Some(v) if VOP_CODES.contains(&v.as_str()) => {
                        definite = true;
                        add(&mut codes, &v)
                    }
                    _ => certain = false,
                }
            }
            "GrpSts" | "PmtInfSts" => {
                any = true;
                match text_of(n) {
                    Some(v) if VOP_CODES.contains(&v.as_str()) => {
                        definite = true;
                        add(&mut codes, &v)
                    }
                    Some(v) if PAIN002_STATUSES.contains(&v.as_str()) => {}
                    _ => certain = false,
                }
            }
            "NbOfTxsPerSts" => {
                any = true;
                let count = report_child(n, "DtldNbOfTxs")
                    .and_then(text_of)
                    .and_then(|v| v.parse::<u64>().ok());
                let status = report_child(n, "DtldSts")
                    .and_then(text_of)
                    .unwrap_or_default();
                // Zero counts are listed for every status and say nothing; a
                // counted status that is unknown, empty or unreadable leaves
                // a result open.
                match count {
                    Some(0) => {}
                    Some(_) if VOP_CODES.contains(&status.as_str()) => add(&mut codes, &status),
                    _ => certain = false,
                }
            }
            "OrgnlNbOfTxs" if text_of(n).and_then(|v| v.parse::<usize>().ok()).is_none() => {
                certain = false;
            }
            _ => {}
        }
    }
    if !any {
        return None;
    }
    // Fewer transaction statuses than transactions announced: a result is
    // missing. Each payment block is compared with its own count, the group
    // count with all statuses, so a surplus in one block cannot hide a gap in
    // another.
    if tx > 0 {
        let is_tx = |d: &roxmltree::Node| d.is_element() && d.tag_name().name() == "TxSts";
        for n in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "OrgnlNbOfTxs")
        {
            let Some(announced) = text_of(n).and_then(|v| v.parse::<usize>().ok()) else {
                continue;
            };
            let present = match n.parent_element() {
                Some(p) if p.tag_name().name() == "OrgnlPmtInfAndSts" => {
                    p.descendants().filter(is_tx).count()
                }
                _ => tx,
            };
            if present < announced {
                certain = false;
            }
        }
    }
    // Statistics alone, a neutral group status or no result code at all: not certain.
    if !definite {
        certain = false;
    }
    Some(ReportStatuses { codes, certain })
}

impl BankReply {
    /// Like `check`, but with German explanations for typical HKCCS rejections.
    pub(super) fn check_transfer(&self) -> CoreResult<()> {
        let errs = self.errors();
        let Some(first) = errs.first() else {
            return Ok(());
        };
        // Name the rejected segment ("[HKCCS #4]"): it tells a refused order
        // from a refused name-check approval.
        let msg = errs
            .iter()
            .map(|e| {
                let text = explain_transfer_code(e);
                match e.1.and_then(|n| self.sent.get(&n).map(|seg| (n, seg))) {
                    Some((n, seg)) => format!("{text} [{seg} #{n}]"),
                    None => text,
                }
            })
            .collect::<Vec<_>>()
            .join(" / ");
        Err(CoreError::Bank {
            code: first.0.clone(),
            message: msg,
        })
    }
}

/// A bank return code: code, segment it is about, text, parameters.
type BankCode = (String, Option<u32>, String, Vec<String>);

const AFTER_APPROVAL: &str = "Die Bank meldet einen Fehler zum Auftrag. Nach der Freigabe kann er trotzdem schon ausgeführt sein.";

/// Localised text for a bank return code (HIRMG/HIRMS) during a transfer.
fn explain_transfer_code(c: &BankCode) -> String {
    let hint = match c.0.as_str() {
        STATUS_INDIFFERENT => tr("Ob die Bank den Auftrag verarbeitet hat, ist unklar."),
        "9050" => tr("Die Nachricht enthält Fehler."),
        "9010" => tr("Die Bank hat die Nachricht nicht verarbeitet."),
        "9120" | "9130" | "9140" | "9160" => {
            tr("Ein Pflichtfeld der Überweisung fehlt oder ist ungültig.")
        }
        "9210" => tr("Der Auftrag wurde abgelehnt (Daten ungültig oder nicht erlaubt)."),
        "9340" => tr("Der Auftrag ist ungültig; bitte IBAN, Betrag und Name prüfen."),
        "9380" => tr("Der Betrag überschreitet das Limit des Kontos."),
        DUPLICATE => tr(
            "Die Bank meldet eine Doppeleinreichung; der Auftrag liegt ihr vielleicht schon vor.",
        ),
        "9391" => tr("Das Konto ist für Überweisungen gesperrt."),
        "9931" | "9942" => tr("PIN oder Zugangsdaten wurden abgelehnt."),
        "9941" => tr("Die TAN ist ungültig oder abgelaufen."),
        "9955" | "9956" => tr("Die Freigabe wurde abgelehnt oder ist abgelaufen."),
        "9075" => {
            tr("Starke Kundenauthentifizierung ist erforderlich, wurde aber nicht abgeschlossen.")
        }
        _ => "",
    };
    explain_code(c, hint)
}

fn explain_code(c: &BankCode, hint: &str) -> String {
    let params = if c.3.is_empty() {
        String::new()
    } else {
        format!(" ({})", c.3.join(", "))
    };
    if hint.is_empty() {
        trf(
            "{0} Die Bank hat die Überweisung abgelehnt: {1}{2}",
            &[&c.0, &c.2, &params],
        )
    } else {
        trf("{0} {1} Bank: {2}{3}", &[&c.0, &hint, &c.2, &params])
    }
}

/// The single transfer (HKCCS, HKCSE or HKIPZ) as it is sent: the pain.001 from
/// the job and the source account. Pure, so `invariant_tests` can follow the
/// values from the job to the segment bytes.
pub(super) fn transfer_order(
    job: &TransferJob,
    acc: &SepaAccount,
    seg_id: &'static str,
    version: sepa::PainVersion,
) -> CoreResult<PreparedOrder> {
    let header = sepa::PainHeader::new(&job.source_owner);
    let exec = job
        .execution_date
        .as_deref()
        .unwrap_or(sepa::IMMEDIATE_EXECUTION_DATE);
    let xml = sepa::build_pain001(&sepa::Pain001 {
        message_id: &header.message_id,
        created: &header.created,
        execution_date: exec,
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
        instant: job.instant,
    })?;
    Ok(PreparedOrder {
        seg_id,
        kti: FinTsConnector::kti(acc),
        descriptor: version.descriptor(),
        xml,
        instant: job.instant,
        recipient_name: job.recipient_name.clone(),
        recipient_iban: job.recipient_iban.clone(),
        batch: None,
        debit_layout: None,
        standing: None,
    })
}

/// The batch transfer (HKCCM) as it is sent, see [`transfer_order`].
pub(super) fn batch_order(
    job: &BatchTransferJob,
    acc: &SepaAccount,
    version: sepa::PainVersion,
) -> CoreResult<PreparedOrder> {
    let header = sepa::PainHeader::new(&job.source_owner);
    let exec = job
        .execution_date
        .as_deref()
        .unwrap_or(sepa::IMMEDIATE_EXECUTION_DATE);
    let xml = sepa::build_pain001_batch(&sepa::Pain001Batch {
        message_id: &header.message_id,
        created: &header.created,
        execution_date: exec,
        debtor_name: header.owner,
        debtor_iban: &acc.iban,
        debtor_bic: &acc.bic,
        payments: &job.payments,
        version,
        batch_booking: job.batch_booking,
    })?;
    let total = sepa::batch_total_cents(&job.payments).ok_or_else(|| CoreError::InvalidInput {
        message: tr("Die Summe der Sammelüberweisung ist zu groß.").into(),
    })?;
    Ok(PreparedOrder {
        seg_id: "HKCCM",
        kti: FinTsConnector::kti(acc),
        descriptor: version.descriptor(),
        xml,
        instant: false,
        recipient_name: String::new(),
        recipient_iban: String::new(),
        batch: Some((total, !job.batch_booking)),
        debit_layout: None,
        standing: None,
    })
}

impl FinTsConnector {
    /// Sends HKCCS (regular), HKCUM (to an own account when the UPD allows only
    /// that, #1513), HKCSE (scheduled) or HKIPZ (instant) + HKTAN
    /// process 4. An instant order the bank does not offer ends as
    /// `TransferResult::InstantDeclined` without sending anything. There is
    /// never an automatic second order.
    pub(super) async fn start_transfer(
        &mut self,
        ctx: &ConnectContext,
        job: &TransferJob,
    ) -> CoreResult<Phase> {
        let instant = job.instant;
        let seg_id: &'static str = if instant {
            "HKIPZ"
        } else if job.execution_date.is_some() {
            "HKCSE"
        } else if self.bank_supports("HKCUM")
            && self.is_upd_internal_transfer(&job.source_iban, &job.recipient_iban)
        {
            "HKCUM"
        } else {
            "HKCCS"
        };
        let not_allowed = || {
            CoreError::Bank {
            code: seg_id.into(),
            message: match seg_id {
                "HKIPZ" => tr("Dieses Konto oder diese Bank erlaubt keine Echtzeitüberweisungen per FinTS (HKIPZ). Bitte in der Banking-App überweisen."),
                "HKCSE" => tr("Dieses Konto oder diese Bank erlaubt keine Terminüberweisungen per FinTS (HKCSE). Bitte in der Banking-App überweisen."),
                _ => tr("Dieses Konto oder diese Bank erlaubt keine SEPA-Überweisungen per FinTS (HKCCS). Bitte in der Banking-App überweisen."),
            }
            .into(),
        }
        };
        if !self.bank_supports(seg_id) {
            if instant {
                return Ok(self.decline_instant(tr(
                    "Die Bank bietet per FinTS keine Echtzeitüberweisung (HKIPZ) an.",
                )));
            }
            return Err(not_allowed());
        }
        self.require_tan_method(tr("Für Überweisungen ist ein TAN-Verfahren nötig; es wurde keines gefunden. Bitte zuerst eine Synchronisation mit TAN-Verfahren durchführen."))?;
        let Some(acc) = self.source_account(ctx, &job.source_iban, seg_id).await? else {
            if instant {
                return Ok(self.decline_instant(tr(
                    "Für dieses Konto ist die Echtzeitüberweisung per FinTS nicht freigeschaltet.",
                )));
            }
            return Err(not_allowed());
        };
        let version = match self.pain_version(seg_id) {
            Some(v) => v,
            None => {
                return Ok(self.decline_instant(tr(
                    "Die Bank erwartet für Echtzeitüberweisungen ein Datenformat, das GiroCrab nicht unterstützt.",
                )))
            }
        };
        self.order = Some(transfer_order(job, &acc, seg_id, version)?);
        self.submit_order(ctx, seg_id).await
    }

    /// Sends the order set in `self.order`. When the bank lists `seg_id` among the orders its
    /// name check (VoP) covers, HKVPP goes in front of it. For any other order it is sent plain;
    /// a bank that refuses it for want of the name check anyway ([`Self::wants_name_check`], the
    /// bank did not execute it) is asked again with the name check in front. Used by transfers,
    /// scheduled transfers and standing orders alike.
    pub(super) async fn submit_order(
        &mut self,
        ctx: &ConnectContext,
        seg_id: &str,
    ) -> CoreResult<Phase> {
        let covered =
            !self.st.vop_format.is_empty() && self.st.vop_orders.iter().any(|o| o == seg_id);
        if !covered {
            let reply = self.send_order(ctx, Vop::None).await?;
            if !self.wants_name_check(&reply) {
                return self.finish_submit(&reply);
            }
            // certainly not executed (9076): nothing to undo, the order is sent again
            self.order_submitted = false;
        }
        self.submit_with_name_check(ctx).await
    }

    /// The bank refused the order message with 9076 on the order itself and says that the name
    /// check is missing ("Namensabgleich erforderlich", seen at the Berliner Sparkasse for
    /// HKCSA and HKCDE, which it does not list in HIVPPS). Only when the bank offers the check, and
    /// never when the same reply leaves open whether it took the order: it would go out twice.
    fn wants_name_check(&self, reply: &BankReply) -> bool {
        let instant = self.order.as_ref().is_some_and(|o| o.instant);
        !self.st.vop_format.is_empty()
            && !demands_sca(reply)
            && classify_submit_reply_for(reply, instant, false, self.order_seg_no)
                == OrderReply::Rejected
            && reply.codes.iter().any(|(code, seg, text, params)| {
                // a colon in the bank's text splits it into the text and "parameters"
                let text = format!("{text} {}", params.join(" ")).to_lowercase();
                code == "9076"
                    && *seg == Some(self.order_seg_no)
                    && [
                        "namensabgleich",
                        "empfängerprüfung",
                        "verification of payee",
                    ]
                    .iter()
                    .any(|k| text.contains(k))
            })
    }

    /// HKVPP + order, then the user's confirmation or the approval. The order goes out again, with
    /// HKVPA, only if no answer so far leaves it possible that the bank has it ([`may_have_order`]).
    async fn submit_with_name_check(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        let instant = self.order.as_ref().is_some_and(|o| o.instant);
        let (reply, polled) = self.check_payee(ctx).await?;
        let held = self.vop_held.take();
        // without an error the order is judged in `finish_submit`, once the name check is through
        if !reply.errors().is_empty() {
            if polled && held.is_some() {
                // only the question about the name was refused, not the order
                return Ok(self.unclear(reason_text(&reply)));
            }
            if let Some(early) = self.reject_or_stop(&reply)? {
                return Ok(early);
            }
        }
        // executed already: confirming the name would send the order a second time
        if !polled && order_executed(&reply, instant) && !demands_sca(&reply) {
            return self.finish_submit(&reply);
        }
        let Some(check) = self.evaluate_payee(&reply) else {
            // Match (or no result reported): on to the approval.
            if polled {
                if let Some(phase) = self.resume_approval() {
                    return Ok(phase);
                }
                if let Some(reason) = held {
                    return Ok(self.unclear(reason));
                }
                if self.vop_id.is_some() {
                    // The last reply answered a bare HKVPP poll and carries no
                    // challenge: authorise with HKVPA + order + HKTAN now.
                    self.vop_with_tan = false;
                    let reply = self.send_order(ctx, Vop::Execute).await?;
                    return self.finish_submit(&reply);
                }
            }
            return self.finish_submit(&reply);
        };
        // The user sees the name first, but only if confirming it cannot send an order again that the
        // bank may have. "Received" alone (0010) is no acceptance while the name was still checked.
        let accepted = !polled && confirms_order(&reply, instant);
        if self.vop_resume.is_none() && (accepted || held.is_some()) {
            let reason = held.unwrap_or_else(|| unconfirmed_text(&reply));
            return Ok(self.unclear(reason));
        }
        // Anything but a clean match: nothing more is sent until the user
        // confirms (`confirm_payee`); cancelling ends the dialog instead.
        self.vop_pending = Some(check.result);
        Ok(Phase::ConfirmPayee(check))
    }

    fn unclear(&mut self, reason: String) -> Phase {
        self.result = TransferResult::Unknown { reason };
        Phase::Ready
    }

    /// Sends HKCCM + HKTAN process 4. No name check for batches: the bank
    /// answers with what it requires.
    pub(super) async fn start_batch(
        &mut self,
        ctx: &ConnectContext,
        job: &BatchTransferJob,
    ) -> CoreResult<Phase> {
        let seg_id: &'static str = "HKCCM";
        let not_allowed = || {
            CoreError::Bank {
            code: seg_id.into(),
            message: tr("Dieses Konto oder diese Bank erlaubt keine Sammelüberweisungen per FinTS (HKCCM). Bitte in der Banking-App überweisen.").into(),
        }
        };
        let Some(params) = self
            .st
            .batch_params
            .clone()
            .filter(|_| self.bank_supports(seg_id))
        else {
            return Err(not_allowed());
        };
        if params.max_count > 0 && job.payments.len() > params.max_count as usize {
            return Err(CoreError::InvalidInput {
                message: trf(
                    "Die Bank erlaubt höchstens {0} Zahlungen pro Sammelüberweisung.",
                    &[&params.max_count],
                ),
            });
        }
        if !job.batch_booking && !params.single_booking_allowed {
            return Err(CoreError::InvalidInput {
                message: tr("Die Bank bucht Sammelüberweisungen nur als Sammelbuchung.").into(),
            });
        }
        self.require_tan_method(tr("Für Überweisungen ist ein TAN-Verfahren nötig; es wurde keines gefunden. Bitte zuerst eine Synchronisation mit TAN-Verfahren durchführen."))?;
        let Some(acc) = self.source_account(ctx, &job.source_iban, seg_id).await? else {
            return Err(not_allowed());
        };
        let version = self.pain_version(seg_id).unwrap_or(sepa::PainVersion::V03);
        self.order = Some(batch_order(job, &acc, version)?);
        let reply = self.send_order(ctx, Vop::None).await?;
        self.finish_submit(&reply)
    }

    /// Starts a new order: nothing of the previous one, its name check included, carries over.
    pub(super) fn begin_order(&mut self) {
        self.transferring = true;
        self.result = TransferResult::default();
        self.order_submitted = false;
        self.new_order_id = None;
        self.order = None;
        self.vop_id = None;
        self.vop_with_tan = false;
        self.vop_pending = None;
        self.vop_resume = None;
        self.vop_held = None;
        self.vop_open = false;
        self.vop_unneeded = false;
    }

    /// Orders need a two-step TAN method; `sec()` is 999 (one-step) while none is known.
    pub(super) fn require_tan_method(&self, refusal: &'static str) -> CoreResult<()> {
        if self.sec() == "999" {
            return Err(CoreError::Bank {
                code: "HKTAN".into(),
                message: refusal.into(),
            });
        }
        Ok(())
    }

    /// Instant not possible before anything was sent: nothing to approve.
    fn decline_instant(&mut self, reason: &str) -> Phase {
        self.result = TransferResult::InstantDeclined {
            reason: reason.to_string(),
        };
        Phase::Ready
    }

    /// Segments of one order message: [HKVPP|HKVPA] + order + HKTAN
    /// process 4, or HKVPP alone for a polling request.
    pub(super) fn order_payload(&mut self, vop: Vop) -> CoreResult<Vec<Vec<u8>>> {
        let order = self.order.clone().ok_or(CoreError::SessionClosed)?;
        let mut n = 3;
        let mut payload = Vec::new();
        match vop {
            Vop::None => {}
            Vop::Check => {
                payload.push(
                    SegmentBuilder::new("HKVPP", n, self.version("HKVPP"))
                        .de(&[&self.st.vop_format])
                        .build(),
                );
                n += 1;
            }
            Vop::Poll {
                polling_id,
                touchdown,
            } => {
                // Polling: HKVPP only (format, polling ID, max. entries,
                // continuation point), no order and no HKTAN.
                let mut b = SegmentBuilder::new("HKVPP", n, self.version("HKVPP"))
                    .de(&[&self.st.vop_format])
                    .binary(&polling_id);
                if let Some(t) = touchdown {
                    b = b.raw("").de(&[&t]);
                }
                return Ok(vec![b.build()]);
            }
            Vop::Execute => {
                payload.push(self.hkvpa(n)?);
                n += 1;
            }
        }
        self.order_seg_no = n;
        let mut seg =
            SegmentBuilder::new(order.seg_id, n, self.version(order.seg_id)).raw(&order.kti);
        if let Some((total, single)) = order.batch {
            // HKCCM: Summenfeld, Einzelbuchung gewünscht (only what the BPD asks for).
            let (sum_required, single_allowed) = order.debit_layout.unwrap_or_else(|| {
                let p = self.st.batch_params.clone().unwrap_or_default();
                (p.sum_required, p.single_booking_allowed)
            });
            seg = if sum_required {
                seg.de(&[&sepa::format_amount(total).replace('.', ","), "EUR"])
            } else {
                seg.raw("")
            };
            seg = if single_allowed {
                seg.de(&[if single { "J" } else { "N" }])
            } else {
                seg.raw("")
            };
        }
        seg = seg.de(&[order.descriptor]).binary(order.xml.as_bytes());
        if let Some(tail) = &order.standing {
            seg = tail.append(seg);
        }
        payload.push(seg.build());
        payload.push(self.hktan_process4(n + 1, order.seg_id));
        Ok(payload)
    }

    /// Sends one order message. Marks the order as submitted first: once the
    /// bytes may have left, the result can be "unknown".
    pub(super) async fn send_order(
        &mut self,
        ctx: &ConnectContext,
        vop: Vop,
    ) -> CoreResult<BankReply> {
        if !matches!(vop, Vop::Poll { .. }) {
            // an approval of the login or the account list must not count for the order
            self.task_reference = None;
        }
        let payload = self.order_payload(vop)?;
        let sec = self.sec();
        self.order_submitted = true;
        self.send(ctx, payload, &sec, None).await
    }

    pub(super) fn hkvpa(&self, n: u32) -> CoreResult<Vec<u8>> {
        // No VOP-ID: nothing can be approved (and nothing was sent).
        let id = self
            .vop_id
            .as_deref()
            .ok_or_else(|| CoreError::InvalidInput {
                message: "name check: no VOP-ID from the bank".into(),
            })?;
        Ok(SegmentBuilder::new("HKVPA", n, 1).binary(id).build())
    }

    /// HKVPP + order; asks again (HKVPP only, with the polling ID) while the
    /// result is pending. Waits at most `VOP_POLL_WAIT_MAX` per round and
    /// `VOP_POLL_TOTAL_MAX` overall, so the session lock is never held long.
    /// Returns the last reply and whether polling happened. What an earlier reply said of the order
    /// stays in `vop_held` and `vop_resume`.
    async fn check_payee(&mut self, ctx: &ConnectContext) -> CoreResult<(BankReply, bool)> {
        let instant = self.order.as_ref().is_some_and(|o| o.instant);
        let mut reply = self.send_order(ctx, Vop::Check).await?;
        self.note_order_held(&reply, false)?;
        let mut polled = false;
        let mut waited = std::time::Duration::ZERO;
        for _ in 0..10 {
            let Some(h) = reply.first("HIVPP") else { break };
            let code = vop_result_code(h);
            let polling = h.binary(3).map(|b| b.to_vec());
            if !reply.errors().is_empty()
                // nothing left to check, and the next reply would hide it
                || (!polled && order_executed(&reply, instant))
                || !(code.is_empty() || code == "PDNG" || vop_pending(h))
                || polling.is_none()
            {
                break;
            }
            let wait = std::time::Duration::from_secs(
                h.get(8, 0)
                    .parse::<u64>()
                    .unwrap_or(2)
                    .clamp(1, VOP_POLL_WAIT_MAX.as_secs()),
            );
            if waited + wait > VOP_POLL_TOTAL_MAX {
                break;
            }
            waited += wait;
            tokio::time::sleep(wait).await;
            let touchdown = reply.code("3040").and_then(|c| c.3.first().cloned());
            polled = true;
            reply = self
                .send_order(
                    ctx,
                    Vop::Poll {
                        polling_id: polling.unwrap_or_default(),
                        touchdown,
                    },
                )
                .await?;
            self.note_order_held(&reply, true)?;
        }
        Ok((reply, polled))
    }

    /// Remembers that the bank may have the order, with its challenge if there is one. An answer with
    /// an error ends the name check and is judged there. 3945 with the result voids an approval that
    /// was open before: the order goes out again with HKVPA (FinTS VOP 1.02, E.8.1 no. 5).
    /// "Received" alone (0010) is not binding, and the bank only keeps the order until the name is
    /// confirmed (E.8.1.1.2), so it does not count here.
    fn note_order_held(&mut self, reply: &BankReply, polled: bool) -> CoreResult<()> {
        if !reply.errors().is_empty() {
            return Ok(());
        }
        let instant = self.order.as_ref().is_some_and(|o| o.instant);
        if polled && reply.has("3945") && self.vop_open {
            (self.vop_held, self.vop_resume) = (None, None);
            self.vop_unneeded = false;
        }
        if self.vop_held.is_none() && may_have_order(reply, instant) {
            self.vop_held = Some(unconfirmed_text(reply));
            self.vop_open = demands_sca(reply)
                && !order_executed(reply, instant)
                && !says_executed(reply, instant);
        }
        self.keep_challenge_on_3091(reply, polled)?;
        if self.task_reference.is_none() {
            // the bank did not say for which order: nothing to approve
            self.vop_resume = None;
        }
        Ok(())
    }

    /// Reads HIVPP. `None` = go on to the approval (match, no HIVPP, or 3091
    /// without a result and without 3945/3090, see `reports_no_deviation`);
    /// `Some` = the user has to confirm.
    pub(super) fn evaluate_payee(&mut self, reply: &BankReply) -> Option<PayeeCheck> {
        let h = reply.first("HIVPP")?;
        self.vop_id = h.binary(1).map(|b| b.to_vec()).filter(|b| !b.is_empty());
        let code = vop_result_code(h);
        let order = self.order.as_ref()?;
        let opt = |s: &str, max: usize| Some(clean_bank_text(s, max)).filter(|s| !s.is_empty());
        let result = match code.as_str() {
            "RCVC" => PayeeMatch::Match,
            "RVMC" => PayeeMatch::CloseMatch,
            "RVNM" => PayeeMatch::NoMatch,
            _ => PayeeMatch::NotPossible,
        };
        // 3090 asks to check the result: then the user sees it, also for a match.
        if result == PayeeMatch::Match && !reply.has("3945") && !reply.has("3090") {
            // 3091: the bank needs no HKVPA; the challenge is simply answered.
            self.vop_with_tan = self.vop_id.is_some() && !reply.has("3091");
            return None;
        }
        if code.is_empty() && reports_no_deviation(reply) {
            // The bank sent no result (allowed, FinTS VOP 1.02 C.10.7.1.1) but
            // said by return code that none is needed: no name-check dialog.
            // The order is already with the bank, its challenge is answered.
            self.vop_with_tan = false;
            return None;
        }
        Some(PayeeCheck {
            result,
            entered_name: order.recipient_name.clone(),
            iban: order.recipient_iban.clone(),
            bank_name: opt(h.get(6, 2), VOP_NAME_MAX),
            reason: opt(h.get(6, 5), VOP_TEXT_MAX).or_else(|| {
                (code.is_empty() || code == "PDNG")
                    .then(|| tr("Die Empfängerbank hat kein Ergebnis geliefert.").to_string())
            }),
            notice: opt(h.get(7, 0), VOP_TEXT_MAX),
        })
    }

    /// The bank holds the order already and its challenge (e.g. the app approval, 3955) is in this
    /// reply, unless it wants the name confirmed first (3945). Keeps the challenge for the user's
    /// confirmation: HKVPA + the order sent again would be a second order in the same dialog, which
    /// banks reject (9010 on the order, #1120). With 3091 ("VOP-Ausführungsauftrag nicht benötigt") the
    /// bank needs no HKVPA; without it HKVPA goes along with the approval, as after a match. Not after
    /// polling, where the last reply answers a bare HKVPP and carries no challenge.
    pub(super) fn keep_challenge_on_3091(
        &mut self,
        reply: &BankReply,
        polled: bool,
    ) -> CoreResult<()> {
        self.vop_unneeded |= reply.has("3091");
        if polled || reply.has("3945") || !demands_sca(reply) {
            return Ok(());
        }
        self.vop_resume = match self.challenge_from(reply)? {
            Some(Phase::Challenge(c)) => Some((c, false)),
            Some(Phase::Pending(c)) => Some((c, true)),
            _ => None,
        };
        Ok(())
    }

    /// Goes on with the approval of an order the bank already holds: nothing is sent.
    fn resume_approval(&mut self) -> Option<Phase> {
        let (challenge, pending) = self.vop_resume.take()?;
        self.vop_with_tan = !self.vop_unneeded && self.vop_id.is_some();
        Some(if pending {
            Phase::Pending(challenge)
        } else {
            Phase::Challenge(challenge)
        })
    }

    /// A clear rejection: the bank did not execute the order, so the session
    /// reports the bank's error instead of "status unclear".
    fn rejected(&mut self, reply: &BankReply) -> CoreResult<()> {
        self.order_submitted = false;
        reply.check_transfer()
    }

    /// Classifies the reply to the order message. `Some(phase)` ends the
    /// transfer (declined / unknown); `None` = accepted or to be approved, go on. Rejections
    /// are returned as errors.
    pub(super) fn reject_or_stop(&mut self, reply: &BankReply) -> CoreResult<Option<Phase>> {
        let instant = self.order.as_ref().is_some_and(|o| o.instant);
        let debit = self
            .order
            .as_ref()
            .is_some_and(|o| o.debit_layout.is_some());
        match classify_submit_reply_for(reply, instant, debit, self.order_seg_no) {
            OrderReply::Accepted | OrderReply::AwaitingApproval => Ok(None),
            OrderReply::Rejected => {
                self.refused_debit_may_be_open = debit
                    && matches!(
                        classify_submit_reply_for(reply, instant, false, self.order_seg_no),
                        OrderReply::Unknown(_)
                    );
                self.rejected(reply)?;
                unreachable!("Rejected implies errors")
            }
            OrderReply::InstantDeclined(reason) => {
                self.result = TransferResult::InstantDeclined { reason };
                Ok(Some(Phase::Ready))
            }
            OrderReply::Unknown(reason) => {
                self.result = TransferResult::Unknown { reason };
                Ok(Some(Phase::Ready))
            }
        }
    }

    /// Reply to an order message that needs no further name check: classify
    /// it, then wait for the approval or finish.
    pub(super) fn finish_submit(&mut self, reply: &BankReply) -> CoreResult<Phase> {
        if let Some(early) = self.reject_or_stop(reply)? {
            return Ok(early);
        }
        let challenge = self.challenge_from(reply)?;
        if let Some(p) = challenge.filter(|_| self.task_reference.is_some()) {
            return Ok(p);
        }
        if demands_sca(reply) {
            // a TAN is wanted, but the bank did not say for which order: nothing to approve
            let reason = unconfirmed_text(reply);
            self.result = TransferResult::Unknown { reason };
            return Ok(Phase::Ready);
        }
        self.note_new_order_id(reply);
        let instant = self.order.as_ref().is_some_and(|o| o.instant);
        self.result = TransferResult::Executed { instant };
        Ok(Phase::Ready)
    }

    /// The user confirmed despite the name-check result: HKVPA + order + HKTAN.
    /// Only ever reached from the user's explicit confirmation.
    pub(super) async fn confirm_payee(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        // A stray/duplicate confirmation must not look like an unknown outcome.
        if self.vop_pending.take().is_none() {
            return Err(CoreError::InvalidInput {
                message: "no name check awaiting confirmation".into(),
            });
        }
        // The bank already issued the challenge for the order it holds: carry on with that, send nothing.
        if let Some(phase) = self.resume_approval() {
            return Ok(phase);
        }
        let reply = self.send_order(ctx, Vop::Execute).await?;
        self.finish_submit(&reply)
    }

    /// Reply to an approved TAN / decoupled poll. For a login this checks
    /// the reply; for a transfer it decides executed / rejected / unknown.
    pub(super) async fn after_approval(
        &mut self,
        _ctx: &ConnectContext,
        reply: BankReply,
    ) -> CoreResult<Phase> {
        if !self.order_submitted {
            // a bank that asks for the approval at the dialog init sends the parameter data it
            // updated (3050) with this answer, not with the init (#3131)
            self.learn_bpd(&reply);
            self.check_reply(&reply)?;
            return Ok(Phase::Ready);
        }
        let instant = self.order.as_ref().is_some_and(|o| o.instant);
        let debit = self
            .order
            .as_ref()
            .is_some_and(|o| o.debit_layout.is_some());
        match classify_approval_reply_for(&reply, instant, debit) {
            OrderReply::Accepted => {
                self.note_new_order_id(&reply);
                self.result = TransferResult::Executed { instant };
            }
            OrderReply::Rejected => {
                // as in `reject_or_stop`: the mandates remember that the bank may have the order
                self.refused_debit_may_be_open = debit
                    && matches!(
                        classify_approval_reply_for(&reply, instant, false),
                        OrderReply::Unknown(_)
                    );
                self.rejected(&reply)?;
                unreachable!("Rejected implies errors")
            }
            OrderReply::InstantDeclined(reason) => {
                self.result = TransferResult::InstantDeclined { reason };
            }
            OrderReply::Unknown(reason) => {
                self.result = TransferResult::Unknown { reason };
            }
            // wanted again instead of confirmed: never "executed"
            OrderReply::AwaitingApproval => {
                let reason = unconfirmed_text(&reply);
                self.result = TransferResult::Unknown { reason };
            }
        }
        Ok(Phase::Ready)
    }
}
