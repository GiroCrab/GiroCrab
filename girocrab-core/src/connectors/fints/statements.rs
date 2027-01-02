//! Statements: bookings via camt.052 (HKCAZ), MT940 (HKKAZ) and card
//! transactions (HKKKU/DKKKU), and PDF statements (HKEKA/HKEKP) with their
//! receipts (HKQTG).

use super::syntax::{self, SegmentBuilder};
use super::{
    FinTsConnector, SepaAccount, UpdAccount, camt, fints_date, kku, mt940, statement_shape,
};
use crate::connectors::{ConnectContext, RemoteTransaction, today};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};

/// Closing balance of a statements answer (`:62F:` / camt `CLBD`): the booked balance.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Closing {
    pub cents: i64,
    pub date: Option<String>,
    /// Day of the newest booking listed, if this balance contains them all (MT940 only).
    pub booked_until: Option<String>,
}

/// Start date of a statement request: `since`, but not further back than the
/// bank's storage period (`storage_days`, 0 = unknown). Dates are `YYYY-MM-DD`.
pub(super) fn stored_since(since: &str, today: &str, storage_days: i64) -> String {
    let parse = |d: &str| jiff::civil::Date::strptime("%Y-%m-%d", d).ok();
    match (parse(since), parse(today)) {
        (Some(s), Some(t)) if storage_days > 0 => {
            // the bank's number: an absurd value must not overflow the date arithmetic
            // (a panic on a hostile reply); no bound cuts the range then
            let oldest = jiff::Span::new()
                .try_days(storage_days)
                .and_then(|d| t.checked_sub(d))
                .ok();
            match oldest {
                Some(oldest) => crate::dates::iso(s.max(oldest)),
                None => since.to_string(),
            }
        }
        _ => since.to_string(),
    }
}

/// Label, period and date of a HIEKP statement. DKB (v2): PDF, period
/// `von:bis`, creation date, year, number, IBAN, BIC, …, file name, receipt
/// code. Label = `number/year (period)` when both are there, else the period.
pub(super) fn hiekp_details(s: &syntax::Segment) -> (String, String, String) {
    let (period, date) = match (fints_date(s.get(2, 0)), fints_date(s.get(2, 1))) {
        // DKB puts the issue date in both fields: show it once
        (Some(from), Some(to)) if from == to => (to.clone(), to),
        (Some(from), Some(to)) => (format!("{from}–{to}"), to),
        _ => statement_period(s),
    };
    let (year, number) = (s.get(4, 0), s.get(5, 0).trim_start_matches('0'));
    let label = if year.len() == 4
        && year.bytes().all(|b| b.is_ascii_digit())
        && !number.is_empty()
        && number.len() <= 4
        && number.bytes().all(|b| b.is_ascii_digit())
    {
        format!("{number}/{year} ({period})")
    } else {
        period.clone()
    };
    (label, period, date)
}

/// Period and date from the FinTS dates (`YYYYMMDD`) anywhere in a segment,
/// earliest to latest; today when it carries none (fallback for other banks).
pub(super) fn statement_period(s: &syntax::Segment) -> (String, String) {
    let mut dates: Vec<String> = s
        .elements
        .iter()
        .flatten()
        .filter_map(|v| fints_date(v.text()))
        .collect();
    dates.sort();
    dates.dedup();
    match (dates.first(), dates.last()) {
        (Some(a), Some(b)) if a != b => (format!("{a}–{b}"), b.clone()),
        (Some(a), _) => (a.clone(), a.clone()),
        _ => {
            let today = today();
            (today.clone(), today)
        }
    }
}

/// File name the bank sends with a statement: the text field ending in `.pdf`,
/// reduced to its last path component without control characters.
pub(super) fn statement_file_name(s: &syntax::Segment) -> Option<String> {
    s.elements.iter().flatten().find_map(|v| {
        let syntax::Value::Text(t) = v else {
            return None;
        };
        let name: String = t
            .rsplit(['/', '\\'])
            .next()?
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let name = name.trim();
        (name.len() > 4 && name.len() <= 200 && name.to_lowercase().ends_with(".pdf"))
            .then(|| name.to_string())
    })
}

/// Whether an HKEKA title names the statement's number and year (`12/2026`). Only that `/` can be
/// in one: a bank's file name is cut after its last `/` or `\` ([`statement_file_name`]), a
/// period has none.
pub(super) fn title_names_number(title: &str) -> bool {
    title.contains('/')
}

/// Display title from a bank file name: without `.pdf`, `_` as spaces
/// (`Kontoauszug_10_2026_vom_05.10.2026.pdf` → `Kontoauszug 10 2026 vom 05.10.2026`).
pub(super) fn statement_title(file_name: &str) -> String {
    let stem = &file_name[..file_name.len().saturating_sub(4)];
    stem.replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Shape of a reply segment for the debug log: kind and length of each field,
/// never its content (`bin(48211) date8 num4 pdfname(31) text(12)`).
pub(super) fn segment_layout(s: &syntax::Segment) -> String {
    s.elements
        .iter()
        .skip(1)
        .map(|el| {
            el.iter()
                .map(|v| match v {
                    syntax::Value::Binary(b) => format!("bin({})", b.len()),
                    syntax::Value::Text(t) if t.is_empty() => "-".into(),
                    syntax::Value::Text(t) if fints_date(t).is_some() => "date8".into(),
                    syntax::Value::Text(t) if t.bytes().all(|b| b.is_ascii_digit()) => {
                        format!("num{}", t.len())
                    }
                    syntax::Value::Text(t) if t.to_lowercase().ends_with(".pdf") => {
                        format!("pdfname({})", t.chars().count())
                    }
                    syntax::Value::Text(t) => format!("text({})", t.chars().count()),
                })
                .collect::<Vec<_>>()
                .join(":")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Receipt code of a statement (HIEKP/HIEKA): the binary field that is not the
/// PDF (DKB: the last field, 36 bytes), as hex for the persisted state.
pub(super) fn receipt_code(s: &syntax::Segment) -> Option<String> {
    s.elements
        .iter()
        .flatten()
        .filter_map(|v| match v {
            syntax::Value::Binary(b) if !b.is_empty() && !b.starts_with(b"%PDF") => Some(b),
            _ => None,
        })
        .next_back()
        .map(|b| b.iter().map(|x| format!("{x:02x}")).collect())
}

pub(super) fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Statements fetched one by one in one explicit fetch; the next fetch goes on.
const MAX_BY_NUMBER: usize = 24;

/// Refused single statements after which the rest is left for the next fetch.
const MAX_REFUSED: usize = 3;

/// `source_url` prefix of HKEKA statements, followed by `<account>:<period>`.
pub(super) const HKEKA_PREFIX: &str = "fints:hkeka:";

/// Result of [`FinTsConnector::statements_by_number`].
#[derive(Default)]
pub(super) struct OlderStatements {
    pub documents: Vec<crate::documents::RemoteDocument>,
    pub hint: Option<String>,
    pub warning: Option<String>,
}

/// One statement of the bank's overview (HIKAU).
#[derive(Debug, PartialEq)]
pub(super) struct OverviewEntry {
    pub number: u32,
    pub year: u32,
    pub retrievable: bool,
}

impl OverviewEntry {
    fn key(&self) -> String {
        format!("{}/{}", self.year, self.number)
    }
}

/// HIKAU: number, receipt status, collectable (J/N), year, creation date, … The year may
/// be missing: then that of the creation date; without either it cannot be requested.
pub(super) fn overview_entry(s: &syntax::Segment) -> Option<OverviewEntry> {
    let year = match s.get(4, 0) {
        "" => s.get(5, 0).get(..4)?,
        y => y,
    };
    Some(OverviewEntry {
        number: s.get(1, 0).parse().ok()?,
        year: year.parse().ok().filter(|y| (1970..=9999).contains(y))?,
        retrievable: s.get(3, 0) == "J",
    })
}

/// `year/number` of a HIEKA statement (from v5 on).
fn statement_number(s: &syntax::Segment) -> Option<(u32, u32)> {
    if s.version() < 5 {
        return None;
    }
    Some((s.get(4, 0).parse().ok()?, s.get(5, 0).parse().ok()?))
}

fn overview_incomplete() -> String {
    tr("Die Übersicht der Kontoauszüge konnte nicht vollständig geladen werden.").into()
}

fn older_incomplete() -> String {
    tr("Ältere Kontoauszüge konnten nicht vollständig geladen werden.").into()
}

/// Code only: the text of a bank error may name the account.
fn log_statement_error(tx: &str, e: &CoreError) {
    let code = match e {
        CoreError::Bank { code, .. } => code.as_str(),
        _ => "no bank code",
    };
    crate::depot_debug::log(&format!("statements: {tx} failed ({code})"));
}

/// Warning of a statements request that stopped at its page limit with pages
/// left: kept as a warning, not an error, so a long first fetch still stores
/// what it read.
pub(super) fn truncated_warning(label: &str) -> String {
    trf(
        "{0}: Die Umsatzliste war länger als 50 Seiten und wurde nicht vollständig gelesen.",
        &[&label],
    )
}

/// Warning of a statements request the bank executed only in part (3997).
pub(super) fn partial_warning(label: &str) -> String {
    trf(
        "{0}: Die Bank hat nur einen Teil des angeforderten Zeitraums geliefert (Rückmeldung 3997).",
        &[&label],
    )
}

/// Warning of a statements answer with bookings the parser could not read (#3707).
pub(super) fn unreadable_warning(label: &str) -> String {
    trf(
        "{0}: Ein Teil der gelieferten Umsätze war nicht lesbar. Es können Buchungen fehlen.",
        &[&label],
    )
}

/// Period of a statements request (HKCAZ/HKKAZ): from `since` (YYYY-MM-DD), open end.
/// An explicit "bis" date of today cuts off entries a bank already dates on the
/// next business day, e.g. weekend card holds and credits dated Monday (#1570);
/// an empty "bis" means "up to the current state".
pub(super) fn request_period(since: &str) -> (String, String) {
    (since.replace('-', ""), String::new())
}

/// Logs the marks of one camt value of a HICAZ (opt-in debug log).
fn log_camt(part: &str, v: &syntax::Value) {
    if !crate::depot_debug::enabled() {
        return;
    }
    let shape = match v {
        syntax::Value::Binary(xml) => statement_shape::camt(&crate::text::decode_xml_bytes(xml)),
        syntax::Value::Text(t) if t.is_empty() => "empty".into(),
        syntax::Value::Text(_) => "text instead of a document, not read".into(),
    };
    crate::depot_debug::log(&format!("fints HICAZ {part}: {shape}"));
}

#[test]
fn request_period_leaves_end_open() {
    // Saturday fetch: entries dated on the following Monday must not be cut off.
    let (from, to) = request_period("2026-11-01");
    assert_eq!(from, "20261101");
    assert!(
        to.is_empty(),
        "an explicit end date drops entries dated on the next business day"
    );
}

impl FinTsConnector {
    pub(super) fn hkcaz(
        &self,
        acc: &SepaAccount,
        format: &str,
        from: &str,
        to: &str,
        touchdown: Option<&str>,
    ) -> Vec<u8> {
        let mut b = SegmentBuilder::new("HKCAZ", 3, self.version("HKCAZ"))
            .raw(&Self::kti(acc))
            .de(&[format])
            .raw("N")
            .raw(from)
            .raw(to)
            .raw("");
        if let Some(t) = touchdown {
            b = b.de(&[t]);
        }
        b.build()
    }

    pub(super) async fn statements_camt(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
        label: &str,
        start: &str,
    ) -> CoreResult<(Vec<RemoteTransaction>, Option<Closing>)> {
        let format = self.st.camt_formats.first().cloned().unwrap_or_default();
        // never ask for more than the bank keeps: an older start ends in a partial reply (3997)
        // This account's own start, not the login's earliest: a dormant savings account must
        // not pull a current account's request beyond the 90 days banks serve without a TAN.
        let since = stored_since(start, &today(), self.st.caz_storage_days);
        self.asked_since.clone_from(&since);
        let (from, to) = request_period(&since);
        let mut touchdown: Option<String> = None;
        let mut txs = Vec::new();
        let mut closing = None;
        // Not yet booked entries ("vorgemerkt"); a page may repeat them.
        let mut pending: Vec<RemoteTransaction> = Vec::new();
        let mut add_pending = |p: Vec<RemoteTransaction>| {
            for t in p {
                if !pending.iter().any(|q| q.external_id == t.external_id) {
                    pending.push(t);
                }
            }
        };
        for _page in 0..50 {
            let seg = self.hkcaz(acc, &format, &from, &to, touchdown.as_deref());
            let r = self.request(ctx, "HKCAZ", seg).await?;
            self.partial_statements |= r.has("3997");
            for s in r.all("HICAZ") {
                // element 3: booked camt documents (one or more binaries)
                for v in s.element(3) {
                    log_camt("booked", v);
                    if let syntax::Value::Binary(xml) = v {
                        // raw @len@ slice, decoded as the XML's own encoding (UTF-8) – never via the Latin-1 envelope
                        let (t, rep) = camt::parse(&crate::text::decode_xml_bytes(xml), label);
                        self.unreadable_statements |= rep.unreadable;
                        txs.extend(t);
                        add_pending(rep.pending);
                        if let Some(cents) = rep.closing_balance_cents {
                            closing = Some(Closing {
                                cents,
                                date: rep.closing_date,
                                booked_until: None,
                            });
                        }
                    }
                }
                // element 4: not yet booked entries (one camt document)
                for v in s.element(4) {
                    log_camt("not booked", v);
                    if let syntax::Value::Binary(xml) = v {
                        add_pending(camt::parse_notbooked(
                            &crate::text::decode_xml_bytes(xml),
                            label,
                        ));
                    }
                }
            }
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                break;
            }
        }
        self.truncated_statements |= touchdown.is_some();
        txs.extend(pending);
        Ok((txs, closing))
    }

    /// The card-bookings transaction a card account can be fetched with: HKKKU, or
    /// its predecessor DKKKU (comdirect, #807), each only when the bank offers it
    /// (BPD) and the account lists it (HIUPD).
    pub(super) fn card_tx(&self, upd: Option<&UpdAccount>) -> Option<&'static str> {
        let allowed = |tx: &str| upd.is_some_and(|u| u.allowed.contains(tx));
        ["HKKKU", "DKKKU"]
            .into_iter()
            .find(|tx| self.bank_supports(tx) && allowed(tx))
    }

    /// HKKKU v1 / DKKKU v2 request: account, card number, sub-account, date range,
    /// max. entries, touchdown. HKKKU names the account by KTI, DKKKU (older) by KTV;
    /// `account = false` leaves it out (HIKKUS: not required).
    pub(super) fn card_request(
        tx: &str,
        version: u32,
        acc: &SepaAccount,
        account: bool,
        from: &str,
        to: &str,
        touchdown: Option<&str>,
    ) -> Vec<u8> {
        let account = match (account, tx) {
            (false, _) => String::new(),
            (true, "DKKKU") => Self::ktv(acc),
            (true, _) => Self::kti(acc),
        };
        let mut b = SegmentBuilder::new(tx, 3, version)
            .raw(&account)
            .de(&[&acc.account_number])
            .de(&[&acc.sub_account])
            .raw(from)
            .raw(to)
            .raw("");
        if let Some(t) = touchdown {
            b = b.de(&[t]);
        }
        b.build()
    }

    /// First day (ISO) a card request asks for; empty when the bank takes no period.
    pub(super) fn card_since(&self, ctx: &ConnectContext) -> String {
        if self.st.kku_no_date_range {
            return String::new();
        }
        // Never ask for more than the bank keeps: an older start date is an error.
        stored_since(&ctx.since, &today(), self.st.kku_storage_days)
    }

    /// HKKKU / DKKKU (`tx`): bookings and balance of a credit card account, all pages, and
    /// whether the list is complete (every booking group read, no partial reply).
    pub(super) async fn statements_card(
        &mut self,
        ctx: &ConnectContext,
        tx: &str,
        acc: &SepaAccount,
        label: &str,
        currency: &str,
    ) -> CoreResult<(Vec<RemoteTransaction>, Option<kku::CardBalance>, bool)> {
        let v = self.version(tx);
        // HIKKU / DIKKU
        let reply_id = format!("{}I{}", &tx[..1], &tx[2..]);
        let from = self.card_since(ctx).replace('-', "");
        let to = if self.st.kku_no_date_range {
            String::new()
        } else {
            today().replace('-', "")
        };
        let mut touchdown: Option<String> = None;
        let mut txs = Vec::new();
        let mut balance = None;
        let mut read = kku::CardRead::default();
        // 3997: the bank executed only part of the request
        let mut partial = false;
        for page in 0..50 {
            let seg = Self::card_request(
                tx,
                v,
                acc,
                !self.st.kku_no_account,
                &from,
                &to,
                touchdown.as_deref(),
            );
            let r = self.request(ctx, tx, seg).await?;
            partial |= r.has("3997");
            let (t, bal) = kku::parse(r.all(&reply_id), label, currency, &mut read);
            if crate::depot_debug::enabled() {
                let groups: Vec<usize> = r
                    .all(&reply_id)
                    .map(|s| s.elements.len().saturating_sub(6))
                    .collect();
                crate::depot_debug::log(&format!(
                    "fints {tx} v{v} page {page}: {reply_id} segments={} groups={groups:?} parsed={} balance={}",
                    groups.len(),
                    t.len(),
                    bal.is_some()
                ));
                // Layout check without content: kind of every field of the first
                // segment head and of the first booking group.
                if let Some(s) = r.all(&reply_id).next() {
                    crate::depot_debug::log(&format!("fints {reply_id} shape: {}", kku::shape(s)));
                }
            }
            txs.extend(t);
            if balance.is_none() {
                balance = bal;
            }
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                break;
            }
        }
        // unread pages may list holds (#2113): the stored ones stay
        self.truncated_statements |= touchdown.is_some();
        Ok((txs, balance, !read.unreadable && !partial))
    }

    pub(super) async fn statements_mt940(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
        label: &str,
        currency: &str,
        start: &str,
    ) -> CoreResult<(Vec<RemoteTransaction>, Option<Closing>)> {
        let v = self.version("HKKAZ");
        let acct = if v >= 7 {
            Self::kti(acc)
        } else {
            Self::ktv(acc)
        };
        let since = stored_since(start, &today(), self.st.kaz_storage_days);
        self.asked_since.clone_from(&since);
        let (from, to) = request_period(&since);
        let mut touchdown: Option<String> = None;
        let mut data = Vec::<u8>::new();
        for _page in 0..50 {
            let mut b = SegmentBuilder::new("HKKAZ", 3, v)
                .raw(&acct)
                .raw("N")
                .raw(&from)
                .raw(&to)
                .raw("");
            if let Some(t) = &touchdown {
                b = b.de(&[t]);
            }
            let r = self.request(ctx, "HKKAZ", b.build()).await?;
            if r.has("3997") {
                self.partial_statements = true;
            }
            for s in r.all("HIKAZ") {
                if let Some(b) = s.binary(1) {
                    data.extend_from_slice(b);
                    data.extend_from_slice(b"\r\n");
                }
            }
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                break;
            }
        }
        self.truncated_statements |= touchdown.is_some();
        let text = crate::text::decode_bank_bytes(&data);
        let (txs, stmt) = statement_shape::parse_hikaz(
            &text,
            label,
            currency,
            ctx.only_account.as_deref(),
            || std::env::var("GIROCRAB_MT940_PROBE").ok(),
        );
        if crate::depot_debug::enabled() {
            crate::depot_debug::log(&format!(
                "fints HIKAZ: parsed={} unreadable={} {}",
                txs.len(),
                stmt.unreadable,
                statement_shape::mt940(&text)
            ));
        }
        self.unreadable_statements |= stmt.unreadable;
        // The first opening balance and all bookings add up to the last closing balance: it
        // contains them all. With the newest statement first that would only be a coincidence.
        let total = stmt.opening_balance_cents.and_then(|opening| {
            txs.iter()
                .try_fold(opening, |sum, t| sum.checked_add(t.amount_cents))
        });
        let newest = txs.iter().map(|t| t.booking_date.clone()).max();
        let closing = stmt.closing_balance_cents.map(|cents| Closing {
            cents,
            date: stmt.closing_date,
            booked_until: newest
                .filter(|_| total == Some(cents) && mt940::complete_and_oldest_first(&text)),
        });
        Ok((txs, closing))
    }

    /// The statement transaction the bank offers: HKEKA (statement in a chosen
    /// format) when it offers PDF, or HKEKP (statement as PDF, e.g. DKB, #449).
    pub(super) fn statement_tx(&self) -> Option<&'static str> {
        ["HKEKA", "HKEKP"]
            .into_iter()
            .find(|tx| self.bank_supports(tx) && (*tx != "HKEKA" || self.hkeka_offers_pdf()))
    }

    /// Whether HKEKA in the version we send offers PDF (format 3, HIEKAS): Sparkassen offer
    /// only MT940 and refuse format 3 (9010 "Unerlaubter Wert für das Auszugsformat", #2575).
    /// Without HIEKAS parameters it counts as offered.
    fn hkeka_offers_pdf(&self) -> bool {
        self.st
            .hkeka_formats
            .get(&self.version("HKEKA"))
            .is_none_or(|formats| formats.iter().any(|f| f == "3"))
    }

    /// Acknowledges the statements stored by earlier fetches (HKQTG). A receipt
    /// the bank rejects is dropped (it would fail again); one lost to a network
    /// error stays for the next fetch. Never fails the statements fetch.
    pub(super) async fn send_pending_receipts(&mut self, ctx: &ConnectContext) {
        if self.st.pending_receipts.is_empty() || !self.bank_supports("HKQTG") {
            return;
        }
        let v = self.version("HKQTG");
        let mut kept = Vec::new();
        let mut sent = 0;
        for code in std::mem::take(&mut self.st.pending_receipts) {
            let Some(bytes) = hex_decode(&code) else {
                continue;
            };
            let seg = SegmentBuilder::new("HKQTG", 3, v).binary(&bytes).build();
            match self.request(ctx, "HKQTG", seg).await {
                Ok(_) => sent += 1,
                Err(CoreError::Bank { code: c, .. }) => {
                    crate::depot_debug::log(&format!("statements: HKQTG rejected ({c}), dropped"));
                }
                Err(_) => kept.push(code),
            }
        }
        self.st.pending_receipts = kept;
        crate::depot_debug::log(&format!(
            "statements: HKQTG sent {sent} receipt(s), {} pending",
            self.st.pending_receipts.len()
        ));
    }

    /// HKEKA from v4 and every HKEKP address the account by IBAN (KTI), only HKEKA up
    /// to v3 nationally (KTV), as in hbci4java, python-fints and AqBanking (#2604).
    fn statement_account(&self, acc: &SepaAccount, pdf_only: bool) -> String {
        if pdf_only || self.version("HKEKA") >= 4 {
            Self::kti(acc)
        } else {
            Self::ktv(acc)
        }
    }

    /// PDF statements via HKEKA (format 3) or HKEKP, all pages. Acknowledges the
    /// statements of earlier fetches first (HKQTG).
    pub(super) async fn statements_pdf(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
        label: &str,
    ) -> CoreResult<Vec<crate::documents::RemoteDocument>> {
        self.send_pending_receipts(ctx).await;
        let tx = self.statement_tx().unwrap_or("HKEKA");
        let v = self.version(tx);
        let pdf_only = tx == "HKEKP";
        let acct = self.statement_account(acc, pdf_only);
        let reply_id = format!("HI{}", &tx[2..]);
        let mut docs = Vec::new();
        let mut touchdown: Option<String> = None;
        // a failing page drops the PDFs read so far: their receipt codes go with them
        let receipts_before = self.st.pending_receipts.len();
        for _page in 0..12 {
            // HKEKA: account, format 3 (PDF), number, year, max entries.
            // HKEKP: account, number, year, max entries (always PDF).
            let mut b = SegmentBuilder::new(tx, 3, v).raw(&acct);
            if !pdf_only {
                b = b.raw("3");
            }
            b = b.raw("").raw("").raw("");
            if let Some(t) = &touchdown {
                b = b.de(&[t]);
            }
            let r = match self.request(ctx, tx, b.build()).await {
                Ok(r) => r,
                Err(e) => {
                    self.st.pending_receipts.truncate(receipts_before);
                    return Err(e);
                }
            };
            for s in r.all(&reply_id) {
                crate::depot_debug::log(&format!(
                    "statements: {reply_id} v{} layout: {}",
                    s.version(),
                    segment_layout(s)
                ));
                if let Some(code) = receipt_code(s)
                    && !self.st.pending_receipts.contains(&code)
                {
                    self.st.pending_receipts.push(code);
                }
                Self::statement_documents(s, pdf_only, label, None, &mut docs);
            }
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                break;
            }
        }
        crate::depot_debug::log(&format!(
            "statements: {tx} v{v} delivered {} PDF(s)",
            docs.len()
        ));
        Ok(docs)
    }

    /// The PDFs of one HIEKA/HIEKP segment. `asked`: year and number the statement was asked
    /// for by, for a HIEKA that does not name them (before v5).
    fn statement_documents(
        s: &syntax::Segment,
        pdf_only: bool,
        label: &str,
        asked: Option<(u32, u32)>,
        docs: &mut Vec<crate::documents::RemoteDocument>,
    ) {
        // the bank's own file name (e.g. DKB), else one of ours
        let bank_file_name = statement_file_name(s);
        // HKEKA: the statement's number and year, part of every title: PDFs of one period and
        // length are the same statement only with the same number (#2378)
        let numbered = (!pdf_only).then(|| statement_number(s).or(asked)).flatten();
        let number = numbered.map(|(year, number)| format!("{number}/{year}"));
        let (stmt_label, period, date) = if pdf_only {
            hiekp_details(s)
        } else {
            let to = s.get(2, 1);
            let mut period = format!("{}–{}", s.get(2, 0), to);
            if period == "–" {
                // no period: the statement's own number keeps two of them apart
                period = numbered.map_or(period, |(year, number)| format!("{year}/{number}"));
            }
            // the number tells apart what the bank made for the same period (#2378)
            let named = match numbered {
                Some((year, number)) if !to.is_empty() => format!("{number}/{year} ({period})"),
                _ => period.clone(),
            };
            (named, period, fints_date(to).unwrap_or_else(today))
        };
        for el in &s.elements {
            for val in el {
                if let syntax::Value::Binary(pdf) = val
                    && pdf.starts_with(b"%PDF")
                {
                    // HKEKP periods are not reliable enough for an
                    // id; the bank re-sends unacknowledged statements,
                    // so the content keeps them from being stored twice.
                    let source_url = if pdf_only {
                        format!("fints:hkekp:{label}:{:016x}", crate::fnv::fnv1a64(pdf))
                    } else {
                        format!("{HKEKA_PREFIX}{label}:{period}")
                    };
                    docs.push(crate::documents::RemoteDocument {
                        account_ref: label.to_string(),
                        booking_external_id: None,
                        // like MoneyMoney: the bank's file name, readable
                        title: match (bank_file_name.as_deref(), &number) {
                            (Some(f), Some(n)) => format!("{} ({n})", statement_title(f)),
                            (Some(f), None) => statement_title(f),
                            _ => trf("Kontoauszug {0}", &[&stmt_label]),
                        },
                        doc_type: "kontoauszug".into(),
                        mime_type: "application/pdf".into(),
                        file_name: bank_file_name
                            .clone()
                            .unwrap_or_else(|| format!("Kontoauszug_{}_{}.pdf", label, date)),
                        source_url,
                        bytes: pdf.clone(),
                        date: date.clone(),
                        delivered: String::new(),
                    });
                }
            }
        }
    }

    /// Whether the next order may follow the failed `tx`: only when the bank refused just that
    /// one, not after a lost connection, an ended dialog, or a TAN that was skipped or wrong.
    /// Banks word a wrong TAN differently, so any failure after a TAN counts as one: several
    /// wrong TANs in a row can lock the method.
    fn may_ask_on(&self, tx: &str, e: &CoreError) -> bool {
        super::mailbox::refused_only(e) && !self.sca_asked.contains(tx)
    }

    /// Statements the bank's overview (HKKAU) lists as collectable and that were not fetched
    /// yet, one HKEKA per number, newest first. Sends no receipts: what the bank still waits
    /// for also comes with the plain request. Never fails: what was read is kept.
    pub(super) async fn statements_by_number(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
        label: &str,
    ) -> OlderStatements {
        let mut out = OlderStatements::default();
        // the plain request still waits for a TAN or an approval: nothing more goes to the bank
        if self.sca_asked.contains("HKEKA") && !self.sca_approved.contains("HKEKA") {
            out.warning = Some(older_incomplete());
            return out;
        }
        let mut entries = Vec::new();
        let mut touchdown: Option<String> = None;
        for _page in 0..12 {
            let mut b = SegmentBuilder::new("HKKAU", 3, self.version("HKKAU"))
                .raw(&Self::kti(acc))
                .raw("");
            if let Some(t) = &touchdown {
                b = b.de(&[t]);
            }
            let r = match self.request(ctx, "HKKAU", b.build()).await {
                Ok(r) => r,
                Err(e) => {
                    log_statement_error("HKKAU", &e);
                    out.warning = Some(overview_incomplete());
                    if !self.may_ask_on("HKKAU", &e) {
                        return out;
                    }
                    break;
                }
            };
            if super::dialog::demands_sca(&r) {
                out.warning = Some(overview_incomplete());
                return out;
            }
            entries.extend(r.all("HIKAU").filter_map(overview_entry));
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                break;
            }
        }
        // pages left after the page limit: the overview is not complete
        if touchdown.is_some() {
            out.warning = Some(overview_incomplete());
        }
        let listed = entries.len();
        entries.retain(|e| e.retrievable);
        let retrievable = entries.len();
        entries.sort_by_key(|e| std::cmp::Reverse((e.year, e.number)));
        entries.dedup_by_key(|e| (e.year, e.number));
        if let Some(known) = self.st.statement_sources.get(label) {
            entries.retain(|e| !known.contains_key(&e.key()));
        }
        // refused before: after the ones not tried yet, the longest not asked for first; with the
        // whole overview read, only those still listed stay noted
        let complete = out.warning.is_none();
        let refused_before = self.st.statements_refused.remove(label).unwrap_or_default();
        let refused_before: Vec<String> = refused_before
            .into_iter()
            .filter(|k| !complete || entries.iter().any(|e| e.key() == *k))
            .collect();
        entries.sort_by_key(|e| {
            let key = e.key();
            refused_before.iter().position(|k| *k == key).map(|p| p + 1)
        });
        let mut refused_now = refused_before;
        crate::depot_debug::log(&format!(
            "statements: HIKAU listed={listed} retrievable={retrievable} unfetched={}",
            entries.len()
        ));
        if retrievable == 0 && out.warning.is_none() {
            out.hint =
                Some(tr("Die Bank meldet für dieses Konto keine abholbaren Kontoauszüge.").into());
        }
        let mut refused = 0;
        for e in entries.iter().take(MAX_BY_NUMBER) {
            let before = out.documents.len();
            let got = self
                .statement_by_number(ctx, acc, label, e, &mut out.documents)
                .await;
            let err = match got {
                Ok(true) => {
                    let docs = out.documents[before..].iter().map(|d| super::StatementDoc {
                        source: d.source_url.clone(),
                        sha256: crate::documents::sync::content_sha256(&d.bytes),
                        len: d.bytes.len() as u64,
                        title: d.title.clone(),
                    });
                    self.st
                        .statement_sources
                        .entry(label.to_string())
                        .or_default()
                        .insert(e.key(), docs.collect());
                    refused_now.retain(|k| *k != e.key());
                    continue;
                }
                // no PDF, or pages left after the page limit: asked for again next time
                Ok(false) => None,
                Err(err) => {
                    log_statement_error("HKEKA", &err);
                    Some(err)
                }
            };
            out.warning = Some(older_incomplete());
            refused += 1;
            let goes_on = err.is_none_or(|err| self.may_ask_on("HKEKA", &err));
            // this statement was refused, not the dialog or the TAN: tried after the others
            if goes_on {
                refused_now.retain(|k| *k != e.key());
                refused_now.push(e.key());
            }
            // one statement may not be available; more than that is no reason to go on
            if refused >= MAX_REFUSED || !goes_on {
                break;
            }
        }
        if !refused_now.is_empty() {
            self.st
                .statements_refused
                .insert(label.to_string(), refused_now);
        }
        crate::depot_debug::log(&format!(
            "statements: HKEKA by number delivered {} PDF(s)",
            out.documents.len()
        ));
        out
    }

    /// One statement of the overview by its number, all pages (3040), into `docs`. `Ok(true)`
    /// once the bank sent its last page with a PDF among them. A reply that still demands a TAN
    /// or an approval is an error: no further statement may be asked for then.
    async fn statement_by_number(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
        label: &str,
        e: &OverviewEntry,
        docs: &mut Vec<crate::documents::RemoteDocument>,
    ) -> CoreResult<bool> {
        let before = docs.len();
        let mut touchdown: Option<String> = None;
        for _page in 0..12 {
            // account, format 3 (PDF), number, year, max entries, touchdown
            let mut b = SegmentBuilder::new("HKEKA", 3, self.version("HKEKA"))
                .raw(&self.statement_account(acc, false))
                .raw("3")
                .raw(&e.number.to_string())
                .raw(&e.year.to_string());
            if let Some(t) = &touchdown {
                b = b.raw("").de(&[t]);
            }
            let r = self.request(ctx, "HKEKA", b.build()).await?;
            if super::dialog::demands_sca(&r) {
                // never shown: only the code goes to the log, the user sees the warning
                return Err(CoreError::Bank {
                    code: "0030".into(),
                    message: String::new(),
                });
            }
            for s in r.all("HIEKA") {
                crate::depot_debug::log(&format!(
                    "statements: HIEKA v{} layout: {}",
                    s.version(),
                    segment_layout(s)
                ));
                Self::statement_documents(s, false, label, Some((e.year, e.number)), docs);
            }
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                return Ok(docs.len() > before);
            }
        }
        Ok(false)
    }

    /// Non-sensitive trace whether the bank offers PDF statements (HIEKAS), e.g.
    /// to check banks like ING (GitHub #57). No account data is logged.
    pub(super) fn log_statement_support(&self, upd_allows: Option<bool>) {
        crate::depot_debug::log(&format!(
            "statements: blz={} HKEKA={:?} HKEKP={:?} using={:?} upd_allows={:?} tan_required={:?}",
            self.blz,
            self.st.versions.get("HKEKA"),
            self.st.versions.get("HKEKP"),
            self.statement_tx(),
            upd_allows,
            self.statement_tx()
                .and_then(|tx| self.st.tan_required.get(tx)),
        ));
    }
}
