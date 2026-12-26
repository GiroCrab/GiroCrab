//! comdirect PostBox next to a FinTS login (GitHub #838).
//!
//! comdirect offers its PostBox (statements, Finanzreport, trade confirmations,
//! tax documents) only through its REST API, while credit cards and transfers
//! need FinTS. [`FintsWithPostbox`] wraps the FinTS connector of a comdirect
//! login: it first logs in to the REST API (same login name and PIN, client id
//! and secret from the settings, one session approval), downloads the PostBox
//! PDFs and logs out again, then runs the FinTS dialog as usual. The downloads
//! run in short batches, each answered with a [`ChallengeKind::Progress`] step,
//! so the app shows how far it is instead of a stalled approval. The REST part
//! never creates accounts or bookings, and a failure there only skips the
//! documents: the FinTS sync goes on.
//!
//! The REST API does not say which account a document belongs to. After the
//! FinTS fetch, [`assign_account`] looks for the IBAN or account number of the
//! fetched accounts in the PDF text and sends securities documents to the
//! depot. What matches no single account goes to the login's only Girokonto
//! ([`default_account`]); with several Girokonten (or none) it stays without an
//! account instead of landing on an arbitrary one. The user can move a document
//! to another account.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::Value;

use super::comdirect::ComdirectConnector;
use super::{
    BankConnector, Challenge, ChallengeKind, ChallengeResponse, ConnectContext, FetchResult, Phase,
    RemoteAccount,
};
use crate::documents::RemoteDocument;
use crate::error::CoreResult;
use crate::i18n::{tr, trf};
use crate::models::AccountKind;
use crate::secret::SecretJson;

/// The REST side of the PostBox fetch: comdirect's API, a fake in tests.
#[async_trait]
pub(crate) trait PostboxSource: Send {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase>;
    async fn respond(&mut self, ctx: &ConnectContext, r: ChallengeResponse) -> CoreResult<Phase>;
    /// The documents since `since` to download; `None` = listing failed.
    async fn list(&mut self, since: &str) -> Option<Vec<Value>>;
    /// One listed document, without an account; `None` = download failed.
    async fn download(&mut self, ctx: &ConnectContext, entry: &Value) -> Option<RemoteDocument>;
    /// The listed document without its bytes, for one that could not be
    /// downloaded: a stored copy still gets its account.
    fn stub(&self, entry: &Value) -> Option<RemoteDocument>;
    /// Whether the listed document is already stored for this login: it needs
    /// no download, only its stub so a stored copy still gets its account.
    fn is_known(&self, _source_url: &str) -> bool {
        false
    }
    /// Stored PDF bytes of a known document without an account yet, so its
    /// account can be identified without downloading it again.
    fn stored_bytes(&self, _source_url: &str) -> Option<&[u8]> {
        None
    }
    /// Whether `list` returned entries but could not read all of them (e.g. one
    /// Post-Box failed). The fetch stays due until every part succeeded.
    fn listing_incomplete(&self) -> bool {
        false
    }
    async fn finish(&mut self, ctx: &ConnectContext);
    /// Name of the document source in the app's steps ("Postbox", "Online-Archiv").
    fn label(&self) -> String {
        tr("Postbox").into()
    }
    /// The account a downloaded document belongs to; `None` leaves it without
    /// one. comdirect: the account whose IBAN or number is in the PDF text,
    /// else the login's only Girokonto.
    fn assign<'a>(
        &self,
        doc: &RemoteDocument,
        accounts: &[&'a RemoteAccount],
    ) -> Option<&'a RemoteAccount> {
        document_account(doc, accounts)
    }
}

#[async_trait]
impl PostboxSource for ComdirectConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        BankConnector::begin(self, ctx).await
    }
    async fn respond(&mut self, ctx: &ConnectContext, r: ChallengeResponse) -> CoreResult<Phase> {
        BankConnector::respond(self, ctx, r).await
    }
    async fn list(&mut self, since: &str) -> Option<Vec<Value>> {
        self.postbox_entries(since).await
    }
    async fn download(&mut self, _ctx: &ConnectContext, entry: &Value) -> Option<RemoteDocument> {
        self.postbox_download(entry).await
    }
    fn stub(&self, entry: &Value) -> Option<RemoteDocument> {
        super::comdirect::postbox_stub(entry)
    }
    fn is_known(&self, source_url: &str) -> bool {
        self.knows_postbox(source_url)
    }
    fn stored_bytes(&self, source_url: &str) -> Option<&[u8]> {
        self.postbox_bytes(source_url)
    }
    async fn finish(&mut self, ctx: &ConnectContext) {
        BankConnector::finish(self, ctx).await
    }
}

/// One download batch ends after this many documents or this much time.
const BATCH_DOCS: usize = 20;
const BATCH_TIME: Duration = Duration::from_millis(1500);

/// Where the wrapped sync stands.
enum Stage {
    /// REST login for the PostBox (challenge open).
    Rest,
    /// Approved: downloading the listed documents in batches.
    Download { entries: Vec<Value>, next: usize },
    /// The FinTS dialog.
    Fints,
}

pub(crate) struct FintsWithPostbox {
    fints: Box<dyn BankConnector>,
    rest: Box<dyn PostboxSource>,
    /// Oldest document date to download (`YYYY-MM-DD`); empty = all.
    since: String,
    stage: Stage,
    docs: Vec<RemoteDocument>,
    /// The PostBox listing worked (even when it held nothing new) and every
    /// listed document came: only then the PostBox counts as fetched.
    fetched: bool,
    /// `source_url` of the listed documents not downloaded because they are stored.
    skipped: HashSet<String>,
    /// `source_url` of the listed documents that did not come.
    failed: Vec<String>,
    /// Why the PostBox part did not (fully) work, for the sync's warnings.
    failure: Option<String>,
}

impl FintsWithPostbox {
    /// comdirect with the keys of its stored PostBox documents, so a failed
    /// download that keeps the window open does not repeat stored downloads.
    pub(crate) fn with_comdirect_known(
        fints: Box<dyn BankConnector>,
        since: String,
        known: HashSet<String>,
        stored_bytes: HashMap<String, Vec<u8>>,
    ) -> Self {
        Self::with_source(
            fints,
            Box::new(ComdirectConnector::new().with_postbox_known(known, stored_bytes)),
            since,
        )
    }

    pub(crate) fn with_source(
        fints: Box<dyn BankConnector>,
        rest: Box<dyn PostboxSource>,
        since: String,
    ) -> Self {
        Self {
            fints,
            rest,
            since,
            stage: Stage::Rest,
            docs: Vec::new(),
            fetched: false,
            skipped: HashSet::new(),
            failed: Vec::new(),
            failure: None,
        }
    }

    /// Hands an open REST challenge to the app; once the REST login is
    /// approved, lists the PostBox and starts the downloads. A failed login
    /// or listing goes straight on to FinTS.
    async fn after_rest(
        &mut self,
        ctx: &ConnectContext,
        rest: CoreResult<Phase>,
    ) -> CoreResult<Phase> {
        match rest {
            Ok(Phase::Challenge(mut c)) => {
                c.title = trf("{0}: {1}", &[&self.rest.label(), &c.title]);
                return Ok(Phase::Challenge(c));
            }
            Ok(Phase::Pending(mut c)) => {
                c.title = trf("{0}: {1}", &[&self.rest.label(), &c.title]);
                return Ok(Phase::Pending(c));
            }
            Ok(Phase::Ready) => match self.rest.list(&self.since).await {
                Some(entries) => {
                    crate::depot_debug::log(&format!(
                        "postbox: {} documents since '{}'",
                        entries.len(),
                        self.since
                    ));
                    let incomplete = self.rest.listing_incomplete();
                    self.fetched = !incomplete;
                    if incomplete {
                        self.failure = Some(
                            tr("Die Liste der Dokumente konnte nicht vollständig gelesen werden.")
                                .into(),
                        );
                    }
                    if !entries.is_empty() {
                        let total = entries.len();
                        self.stage = Stage::Download { entries, next: 0 };
                        return Ok(progress(&self.rest.label(), 0, total));
                    }
                }
                None => {
                    crate::depot_debug::log("postbox: listing failed");
                    self.failure =
                        Some(tr("Die Liste der Dokumente konnte nicht gelesen werden.").into());
                }
            },
            Ok(Phase::ConfirmPayee(_)) => {
                crate::depot_debug::log("postbox: unexpected payee check")
            }
            Err(e) => {
                crate::depot_debug::log(&format!(
                    "postbox: login failed ({})",
                    e.to_string().chars().take(60).collect::<String>()
                ));
                self.failure = Some(e.to_string().chars().take(300).collect());
            }
        }
        self.start_fints(ctx).await
    }

    /// Downloads the next batch; reports progress or, when done, starts FinTS.
    async fn download_batch(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        let Stage::Download { entries, next } = &mut self.stage else {
            return self.start_fints(ctx).await;
        };
        let started = Instant::now();
        let mut n = 0;
        while *next < entries.len() && n < BATCH_DOCS && started.elapsed() < BATCH_TIME {
            // every download marks the document read at the bank: none after a cancel
            if ctx.cancelled.is_set() {
                crate::depot_debug::log("postbox: cancelled, no further download");
                return Ok(progress(&self.rest.label(), *next, entries.len()));
            }
            // A stored document is skipped: its download would mark it read again. Its stub
            // stays so the stored copy still gets its account in `fetch`.
            let stub = self.rest.stub(&entries[*next]);
            if stub
                .as_ref()
                .is_some_and(|d| self.rest.is_known(&d.source_url))
            {
                if let Some(mut d) = stub {
                    self.skipped.insert(d.source_url.clone());
                    if let Some(bytes) = self.rest.stored_bytes(&d.source_url) {
                        d.bytes = bytes.to_vec();
                    }
                    self.docs.push(d);
                }
            } else {
                match self.rest.download(ctx, &entries[*next]).await {
                    Some(d) => self.docs.push(d),
                    None => self.docs.extend(stub),
                }
            }
            *next += 1;
            n += 1;
        }
        if *next < entries.len() {
            return Ok(progress(&self.rest.label(), *next, entries.len()));
        }
        let loaded = self
            .docs
            .iter()
            .filter(|d| !d.bytes.is_empty() || self.skipped.contains(&d.source_url))
            .count();
        crate::depot_debug::log(&format!(
            "postbox: {loaded} of {} documents downloaded",
            entries.len()
        ));
        if loaded < entries.len() {
            // the window must not move past what is missing: storing the result counts the
            // tries per document and gives up after `POSTBOX_TRIES`
            self.fetched = false;
            self.failed = self
                .docs
                .iter()
                .filter(|d| {
                    d.bytes.is_empty()
                        && !d.source_url.is_empty()
                        && !self.skipped.contains(&d.source_url)
                })
                .map(|d| d.source_url.clone())
                .collect();
            self.failure = Some(trf(
                "{0} von {1} Dokumenten nicht geladen. Nach {2} Fehlversuchen lässt GiroCrab ein Dokument aus, dann bitte im Online-Banking laden.",
                &[
                    &(entries.len() - loaded),
                    &entries.len(),
                    &super::persist::POSTBOX_TRIES,
                ],
            ));
        }
        self.start_fints(ctx).await
    }

    async fn start_fints(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        if ctx.cancelled.is_set() {
            return Err(crate::error::CoreError::SessionClosed);
        }
        self.rest.finish(ctx).await;
        // the logout is a request of its own: a cancel may have come meanwhile
        if ctx.cancelled.is_set() {
            return Err(crate::error::CoreError::SessionClosed);
        }
        self.stage = Stage::Fints;
        self.fints.begin(ctx).await
    }
}

/// The step the app shows while the PostBox downloads run.
fn progress(label: &str, done: usize, total: usize) -> Phase {
    Phase::Pending(Challenge {
        kind: ChallengeKind::Progress,
        title: trf("{0} wird geladen", &[&label]),
        message: trf(
            "Freigabe erhalten. {0} von {1} Dokumenten geladen, danach folgt der Abruf der Konten.",
            &[&done, &total],
        ),
        method_name: String::new(),
        redirect_url: None,
        image: None,
        expires_in_seconds: None,
        poll_interval_seconds: 1,
    })
}

#[async_trait]
impl BankConnector for FintsWithPostbox {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        self.stage = Stage::Rest;
        self.failure = None;
        self.failed.clear();
        let rest = self.rest.begin(ctx).await;
        self.after_rest(ctx, rest).await
    }

    async fn respond(
        &mut self,
        ctx: &ConnectContext,
        response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        let polling = matches!(response, ChallengeResponse::Poll);
        let result = match self.stage {
            Stage::Rest => {
                let rest = self.rest.respond(ctx, response).await;
                self.after_rest(ctx, rest).await
            }
            Stage::Download { .. } => self.download_batch(ctx).await,
            Stage::Fints => return self.fints.respond(ctx, response).await,
        };
        // The only error that escapes either PostBox stage is from starting FinTS.
        // A later poll would call respond on a login that never started.
        if polling {
            result.map_err(super::after_approval_error)
        } else {
            result
        }
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let mut out = self.fints.fetch(ctx).await?;
        let accounts: Vec<&RemoteAccount> = out
            .accounts
            .iter()
            .filter(|a| !ctx.skipped_accounts.contains(&a.external_ref))
            .collect();
        let mut matched = 0usize;
        let mut docs = std::mem::take(&mut self.docs);
        for d in &mut docs {
            if let Some(a) = self.rest.assign(d, &accounts) {
                d.account_ref = a.external_ref.clone();
                matched += 1;
            }
            // stored bytes only served to find the account: a copy the user deleted
            // during the sync must not come back
            if self.skipped.contains(&d.source_url) {
                d.bytes.clear();
            }
        }
        crate::depot_debug::log(&format!(
            "postbox: {matched} of {} documents got an account",
            docs.len()
        ));
        out.documents.extend(docs);
        out.postbox_fetched = self.fetched;
        out.postbox_partial = self.rest.listing_incomplete();
        out.postbox_failed = std::mem::take(&mut self.failed);
        if let Some(why) = self.failure.take() {
            out.warnings
                .push(trf("{0}: {1}", &[&self.rest.label(), &why]));
        }
        Ok(out)
    }

    async fn finish(&mut self, ctx: &ConnectContext) {
        self.rest.finish(ctx).await;
        if matches!(self.stage, Stage::Fints) {
            self.fints.finish(ctx).await;
        }
    }

    fn state_after_failed_fetch(&self) -> Option<SecretJson> {
        self.fints.state_after_failed_fetch()
    }
}

/// comdirect's per-document assignment, shared by REST and the FinTS PostBox source.
fn document_account<'a>(
    doc: &RemoteDocument,
    accounts: &[&'a RemoteAccount],
) -> Option<&'a RemoteAccount> {
    let text = crate::documents::extract_pdf_text(&doc.bytes);
    let found = assign_account(&doc.title, &text, accounts);
    crate::depot_debug::log(&format!(
        "comdirect postbox: {} text={} chars -> {}",
        doc.doc_type,
        text.len(),
        found.map_or("default account", |a| kind_name(a.kind))
    ));
    found.or_else(|| default_account(accounts))
}

/// Assigns comdirect REST documents once all accounts and depots of the login are known.
pub(crate) fn assign_documents(docs: &mut [RemoteDocument], accounts: &[&RemoteAccount]) {
    let mut matched = 0usize;
    for d in docs.iter_mut() {
        if let Some(a) = document_account(d, accounts) {
            d.account_ref = a.external_ref.clone();
            matched += 1;
        }
    }
    crate::depot_debug::log(&format!(
        "comdirect postbox: {matched} of {} documents got an account",
        docs.len()
    ));
}

/// Where a document goes that matches no single account: the login's only Girokonto (it carries the
/// PostBox at comdirect), else its only account. Several candidates are no evidence for one of them:
/// `None`, the document stays without an account.
pub(crate) fn default_account<'a>(accounts: &[&'a RemoteAccount]) -> Option<&'a RemoteAccount> {
    let mut girokonten = accounts
        .iter()
        .copied()
        .filter(|a| a.kind == AccountKind::Checking);
    match (girokonten.next(), girokonten.next()) {
        (Some(only), None) => Some(only),
        (None, _) if accounts.len() == 1 => accounts.first().copied(),
        _ => None,
    }
}

fn kind_name(kind: AccountKind) -> &'static str {
    match kind {
        AccountKind::Checking => "checking",
        AccountKind::Savings => "savings",
        AccountKind::TimeDeposit => "time deposit",
        AccountKind::BuildingSavings => "building savings",
        AccountKind::CreditCard => "credit card",
        AccountKind::Brokerage => "depot",
        AccountKind::Loan => "loan",
        AccountKind::Cash => "cash",
        AccountKind::PaymentService => "payment service",
        AccountKind::Order => "order",
    }
}

/// Title words of securities documents: they go to the depot when its number
/// is in the text, even if the clearing account's IBAN is there too.
const SECURITIES_WORDS: &[&str] = &[
    "wertpapier",
    "depot",
    "dividend",
    "ertrag",
    "aussch",
    "kauf",
    "verkauf",
    "vorabpauschale",
    "kapitalma",
    "steuermitteilung",
    "basisinformationsblatt",
    "hauptversammlung",
    "kosteninformation",
    "kostenausweis",
    "verlust",
    "optionsschein",
    "fälligkeit",
    "faelligkeit",
    "zertifikat",
    "anleihe",
    "einlösung",
    "einloesung",
];

/// The account a PostBox document belongs to: the one whose IBAN or account
/// number appears in its text. Several matching accounts (a Finanzreport
/// lists all of them) or none leave it without an account. A securities
/// document goes to the depot: the one among the matches, or the login's only
/// depot when none matches (comdirect's trade confirmations mostly have text
/// GiroCrab cannot read).
pub(crate) fn assign_account<'a>(
    title: &str,
    text: &str,
    accounts: &[&'a RemoteAccount],
) -> Option<&'a RemoteAccount> {
    let named = named_accounts(text, accounts);
    let hits: Vec<&'a RemoteAccount> = named.iter().map(|(a, _)| *a).collect();
    let lower = title.to_lowercase();
    if SECURITIES_WORDS.iter().any(|w| lower.contains(w)) {
        let depots: Vec<&'a RemoteAccount> = hits
            .iter()
            .copied()
            .filter(|a| a.kind == AccountKind::Brokerage)
            .collect();
        let all_depots: Vec<&'a RemoteAccount> = accounts
            .iter()
            .copied()
            .filter(|a| a.kind == AccountKind::Brokerage)
            .collect();
        match (depots.as_slice(), all_depots.as_slice()) {
            ([depot], _) | ([], [depot]) => return Some(depot),
            // several depots named: a securities document is none of the cash accounts'
            ([_, _, ..], _) => return None,
            _ => {}
        }
    }
    let others: Vec<&'a RemoteAccount> = hits
        .into_iter()
        .filter(|a| a.kind != AccountKind::Brokerage)
        .collect();
    let iban_hits: Vec<_> = others
        .iter()
        .filter(|a| {
            named
                .iter()
                .any(|(n, by_iban)| *by_iban && std::ptr::eq(*n, **a))
        })
        .collect();
    match (iban_hits.as_slice(), others.as_slice()) {
        ([one], _) => Some(one),
        (_, [one]) => Some(one),
        _ => None,
    }
}

/// The accounts `text` names by IBAN or account number; `true` = named by IBAN.
pub(crate) fn named_accounts<'a>(
    text: &str,
    accounts: &[&'a RemoteAccount],
) -> Vec<(&'a RemoteAccount, bool)> {
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase();
    let numbers: Vec<&str> = text
        .split(|c: char| !c.is_ascii_digit())
        .map(|n| n.trim_start_matches('0'))
        .filter(|n| !n.is_empty())
        .collect();
    let by_iban = |a: &RemoteAccount| {
        let iban: String = a.iban.chars().filter(|c| !c.is_whitespace()).collect();
        iban.len() >= 15 && compact.contains(&iban.to_uppercase())
    };
    let by_number = |a: &RemoteAccount| {
        let digits: String = a
            .account_number
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        let digits = digits.trim_start_matches('0');
        digits.len() >= 6 && numbers.contains(&digits)
    };
    accounts
        .iter()
        .copied()
        .filter_map(|a| {
            let iban = by_iban(a);
            (iban || by_number(a)).then_some((a, iban))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // invented test data, no real accounts
    const GIRO_IBAN: &str = "DE02200411550123456700";
    const JOINT_IBAN: &str = "DE75200411550765432100";

    fn acc(r: &str, iban: &str, number: &str, kind: AccountKind) -> RemoteAccount {
        RemoteAccount {
            external_ref: r.into(),
            name: String::new(),
            owner: String::new(),
            iban: iban.into(),
            account_number: number.into(),
            currency: "EUR".into(),
            kind,
            balance_cents: 0,
            balance_date: String::new(),
        }
    }

    fn accounts() -> Vec<RemoteAccount> {
        vec![
            acc(GIRO_IBAN, GIRO_IBAN, "123456700", AccountKind::Checking),
            acc(JOINT_IBAN, JOINT_IBAN, "765432100", AccountKind::Checking),
            // the depot shares its number with the Girokonto (#805)
            acc("123456700", "", "123456700", AccountKind::Brokerage),
            acc(
                "4871999999990001",
                "",
                "4871999999990001",
                AccountKind::CreditCard,
            ),
        ]
    }

    fn assign(title: &str, text: &str) -> Option<String> {
        let all = accounts();
        let refs: Vec<&RemoteAccount> = all.iter().collect();
        assign_account(title, text, &refs).map(|a| a.external_ref.clone())
    }

    #[test]
    fn statement_goes_to_the_account_with_its_iban() {
        let text = "Kontoauszug Nr. 11/2026 IBAN DE75 2004 1155 0765 4321 00 Kontostand";
        assert_eq!(assign("Kontoauszug", text).as_deref(), Some(JOINT_IBAN));
    }

    #[test]
    fn iban_beats_an_account_number_of_another_account() {
        // Girokonto statement that also names the depot number (= giro number)
        let text = "IBAN DE02 2004 1155 0123 4567 00 Depot 1234567 00";
        assert_eq!(assign("Kontoauszug", text).as_deref(), Some(GIRO_IBAN));
    }

    #[test]
    fn securities_document_goes_to_the_depot() {
        let text = "Depotnummer 123456700 Verrechnungskonto IBAN DE02 2004 1155 0123 4567 00";
        assert_eq!(
            assign("Wertpapierabrechnung Kauf", text).as_deref(),
            Some("123456700")
        );
    }

    #[test]
    fn unreadable_securities_document_goes_to_the_only_depot() {
        assert_eq!(
            assign("Wertpapierabrechnung Verkauf", "").as_deref(),
            Some("123456700")
        );
        // two depots and no number in the text: unclear
        let mut all = accounts();
        all.push(acc("999888700", "", "999888700", AccountKind::Brokerage));
        let refs: Vec<&RemoteAccount> = all.iter().collect();
        assert!(assign_account("Dividendengutschrift", "", &refs).is_none());
        // a key information document of a security belongs to the depot too
        assert_eq!(
            assign("Basisinformationsblatt aktualisiert WKN A1JX52", "").as_deref(),
            Some("123456700")
        );
        // tax notices and cost information of trades belong to the depot as well
        assert_eq!(assign("Steuermitteilung", "").as_deref(), Some("123456700"));
        assert_eq!(
            assign("Ex-post-Kosteninformation 2025", "").as_deref(),
            Some("123456700")
        );
        assert_eq!(
            assign("Verlustreport 2025", "").as_deref(),
            Some("123456700")
        );
        // a Jahressteuerbescheinigung is not about the depot alone
        assert_eq!(assign("Jahressteuerbescheinigung 2025", ""), None);
    }

    #[test]
    fn account_number_alone_assigns_when_unique() {
        let text = "Kontonummer 0765432100 Mitteilung";
        assert_eq!(assign("Mitteilung", text).as_deref(), Some(JOINT_IBAN));
    }

    #[test]
    fn report_over_several_accounts_stays_unassigned() {
        let text = "Finanzreport DE02200411550123456700 DE75200411550765432100";
        assert_eq!(assign("Finanzreport", text), None);
    }

    #[test]
    fn unknown_or_unreadable_documents_stay_unassigned() {
        assert_eq!(assign("Information", "Neue Bedingungen ab 1.1.2027"), None);
        assert_eq!(assign("Information", ""), None);
    }

    #[test]
    fn short_numbers_and_parts_of_numbers_do_not_match() {
        // 123456700 only inside a longer number, plus small numbers
        let text = "Vorgang 91234567001 Seite 1 von 2";
        assert_eq!(assign("Information", text), None);
    }

    // --- the wrapped sync: REST approval first, then FinTS ---

    use crate::connectors::{Challenge, ChallengeKind};
    use crate::secret::SecretString;
    use std::sync::{Arc, Mutex};

    fn push(title: &str) -> Challenge {
        Challenge {
            kind: ChallengeKind::DecoupledPush,
            title: title.into(),
            message: String::new(),
            method_name: String::new(),
            redirect_url: None,
            image: None,
            expires_in_seconds: None,
            poll_interval_seconds: 1,
        }
    }

    fn ctx(skipped: &[&str]) -> ConnectContext {
        ConnectContext {
            connection_id: 1,
            secret: SecretString::new("pin".into()),
            skipped_accounts: skipped.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    /// FinTS side: reports the invented accounts unless the login fails.
    struct Fints {
        log: Arc<Mutex<Vec<&'static str>>>,
        offline: bool,
    }

    #[async_trait]
    impl BankConnector for Fints {
        async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
            self.log.lock().unwrap().push("fints begin");
            if self.offline {
                return Err(crate::error::CoreError::Network {
                    message: "offline".into(),
                });
            }
            Ok(Phase::Ready)
        }
        async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
            Ok(Phase::Ready)
        }
        async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
            self.log.lock().unwrap().push("fints fetch");
            Ok(FetchResult {
                accounts: accounts(),
                ..Default::default()
            })
        }
        async fn finish(&mut self, _: &ConnectContext) {
            self.log.lock().unwrap().push("fints finish");
        }
    }

    /// REST side: a push approval that is pending once, then the given result.
    struct Rest {
        log: Arc<Mutex<Vec<&'static str>>>,
        polls: u32,
        login_fails: bool,
        docs: Option<Vec<RemoteDocument>>,
        /// Cancel during this download index (to test the final-download race).
        cancel_at: Option<usize>,
        /// Cancel during the logout.
        cancel_on_finish: bool,
        /// Keys already stored for this login: no repeated download.
        known: HashSet<String>,
        /// Stored PDF bytes of unassigned documents, for account assignment.
        stored_bytes: HashMap<String, Vec<u8>>,
        /// Listing returned entries but was incomplete (one sub-source failed).
        incomplete: bool,
    }

    #[async_trait]
    impl PostboxSource for Rest {
        async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
            self.log.lock().unwrap().push("rest begin");
            if self.login_fails {
                return Err(crate::error::CoreError::Authentication {
                    message: "invalid client".into(),
                });
            }
            Ok(Phase::Challenge(push("Freigeben")))
        }
        async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
            self.polls += 1;
            Ok(if self.polls < 2 {
                Phase::Pending(push("Freigeben"))
            } else {
                Phase::Ready
            })
        }
        async fn list(&mut self, since: &str) -> Option<Vec<Value>> {
            assert_eq!(since, "2026-11-01");
            self.log.lock().unwrap().push("rest list");
            let n = self.docs.as_ref()?.len();
            Some((0..n).map(|i| serde_json::json!({ "i": i })).collect())
        }
        async fn download(
            &mut self,
            ctx: &ConnectContext,
            entry: &Value,
        ) -> Option<RemoteDocument> {
            let i = entry["i"].as_u64()? as usize;
            if self.cancel_at == Some(i) {
                ctx.cancelled.set();
            }
            self.docs
                .as_ref()?
                .get(i)
                .cloned()
                .filter(|d| !d.title.starts_with("Fehler"))
        }
        fn stub(&self, entry: &Value) -> Option<RemoteDocument> {
            let i = entry["i"].as_u64()? as usize;
            let mut d = self.docs.as_ref()?.get(i).cloned()?;
            d.bytes.clear();
            Some(d)
        }
        fn is_known(&self, source_url: &str) -> bool {
            self.known.contains(source_url)
        }
        fn stored_bytes(&self, source_url: &str) -> Option<&[u8]> {
            self.stored_bytes.get(source_url).map(Vec::as_slice)
        }
        fn listing_incomplete(&self) -> bool {
            self.incomplete
        }
        async fn finish(&mut self, ctx: &ConnectContext) {
            self.log.lock().unwrap().push("rest finish");
            if self.cancel_on_finish {
                ctx.cancelled.set();
            }
        }
    }

    fn doc(title: &str, text: &str) -> RemoteDocument {
        RemoteDocument {
            account_ref: String::new(),
            booking_external_id: None,
            title: title.into(),
            doc_type: "postbox".into(),
            mime_type: "application/pdf".into(),
            file_name: format!("{title}.pdf"),
            bytes: crate::documents::simple_pdf(&[text.to_string()]),
            source_url: format!("comdirect:postbox:{title}"),
            date: "2026-11-10".into(),
            delivered: String::new(),
        }
    }

    fn wrapped(
        login_fails: bool,
        docs: Option<Vec<RemoteDocument>>,
    ) -> (FintsWithPostbox, Arc<Mutex<Vec<&'static str>>>) {
        wrapped_with(login_fails, docs, |_| {})
    }

    fn wrapped_with(
        login_fails: bool,
        docs: Option<Vec<RemoteDocument>>,
        configure: impl FnOnce(&mut Rest),
    ) -> (FintsWithPostbox, Arc<Mutex<Vec<&'static str>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut rest = Rest {
            log: log.clone(),
            polls: 0,
            login_fails,
            docs,
            cancel_at: None,
            cancel_on_finish: false,
            known: HashSet::new(),
            stored_bytes: HashMap::new(),
            incomplete: false,
        };
        configure(&mut rest);
        let w = FintsWithPostbox::with_source(
            Box::new(Fints {
                log: log.clone(),
                offline: false,
            }),
            Box::new(rest),
            "2026-11-01".into(),
        );
        (w, log)
    }

    #[tokio::test]
    async fn failed_fints_start_after_postbox_poll_is_not_a_retryable_poll_error() {
        let c = ctx(&[]);
        for docs in [vec![], vec![doc("Test", "Demo")]] {
            let download = !docs.is_empty();
            let (mut w, log) = wrapped(false, Some(docs));
            w.fints = Box::new(Fints { log, offline: true });
            w.begin(&c).await.unwrap();
            w.respond(&c, ChallengeResponse::Poll).await.unwrap();
            if download {
                w.respond(&c, ChallengeResponse::Poll).await.unwrap();
            }
            assert!(matches!(
                w.respond(&c, ChallengeResponse::Poll).await,
                Err(crate::error::CoreError::SessionClosed)
            ));
        }
    }

    #[tokio::test]
    async fn postbox_approval_comes_first_then_fints_runs() {
        let docs = vec![
            doc("Kontoauszug", "IBAN DE75 2004 1155 0765 4321 00"),
            doc(
                "Finanzreport",
                "DE02200411550123456700 DE75200411550765432100",
            ),
        ];
        let (mut w, log) = wrapped(false, Some(docs));
        let c = ctx(&[]);
        let Phase::Challenge(ch) = w.begin(&c).await.unwrap() else {
            panic!("expected the PostBox approval")
        };
        assert_eq!(ch.title, "Postbox: Freigeben");
        assert!(matches!(
            w.respond(&c, ChallengeResponse::Poll).await.unwrap(),
            Phase::Pending(_)
        ));
        assert!(log.lock().unwrap().iter().all(|s| s.starts_with("rest")));
        // approved: the listing, then the downloads as a progress step
        let Phase::Pending(p) = w.respond(&c, ChallengeResponse::Poll).await.unwrap() else {
            panic!("expected the download progress")
        };
        assert_eq!(p.kind, ChallengeKind::Progress);
        assert!(p.message.contains("0 von 2"), "{}", p.message);
        // downloaded: REST logout, then the FinTS dialog
        assert!(matches!(
            w.respond(&c, ChallengeResponse::Poll).await.unwrap(),
            Phase::Ready
        ));
        let out = w.fetch(&c).await.unwrap();
        w.finish(&c).await;
        assert_eq!(
            *log.lock().unwrap(),
            [
                "rest begin",
                "rest list",
                "rest finish",
                "fints begin",
                "fints fetch",
                "rest finish",
                "fints finish"
            ]
        );
        assert!(out.postbox_fetched);
        let refs: Vec<&str> = out
            .documents
            .iter()
            .map(|d| d.account_ref.as_str())
            .collect();
        // the Finanzreport matches both accounts and the login has two Girokonten: no account
        // is no evidence for one of them, the document stays without
        assert_eq!(refs, [JOINT_IBAN, ""]);
        assert_eq!(
            out.accounts.len(),
            4,
            "the FinTS result itself is unchanged"
        );
    }

    #[tokio::test]
    async fn failed_postbox_login_does_not_stop_the_fints_sync() {
        let (mut w, log) = wrapped(true, None);
        let c = ctx(&[]);
        assert!(matches!(w.begin(&c).await.unwrap(), Phase::Ready));
        let out = w.fetch(&c).await.unwrap();
        assert!(!out.postbox_fetched, "the PostBox stays due");
        assert!(out.documents.is_empty());
        // the reason reaches the sync's warnings, not only the debug log
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(
            out.warnings[0].contains("invalid client"),
            "{}",
            out.warnings[0]
        );
        assert_eq!(out.accounts.len(), 4);
        assert_eq!(
            *log.lock().unwrap(),
            ["rest begin", "rest finish", "fints begin", "fints fetch"]
        );
    }

    #[tokio::test]
    async fn many_documents_are_downloaded_in_batches_with_progress() {
        let docs: Vec<_> = (0..45)
            .map(|i| doc(&format!("Information {i}"), "Neue Bedingungen"))
            .collect();
        let (mut w, _) = wrapped(false, Some(docs));
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        let mut seen = Vec::new();
        loop {
            match w.respond(&c, ChallengeResponse::Poll).await.unwrap() {
                Phase::Pending(p) => seen.push(p.message),
                Phase::Ready => break,
                _ => panic!("unexpected step"),
            }
        }
        assert_eq!(seen.len(), 3, "{seen:?}");
        for (m, n) in seen.iter().zip(["0 von 45", "20 von 45", "40 von 45"]) {
            assert!(m.contains(n), "{m}");
        }
        let out = w.fetch(&c).await.unwrap();
        assert_eq!(out.documents.len(), 45);
        // nothing in the texts names an account and the login has two Girokonten: none is chosen
        assert!(out.documents.iter().all(|d| d.account_ref.is_empty()));
    }

    #[tokio::test]
    async fn failed_download_still_gives_the_stored_copy_its_account() {
        let docs = vec![
            doc("Fehler Steuermitteilung", "nicht geladen"),
            doc("Finanzreport", "x"),
        ];
        let (mut w, _) = wrapped(false, Some(docs));
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        let out = w.fetch(&c).await.unwrap();
        assert!(out.documents[0].bytes.is_empty());
        assert_eq!(
            out.documents[0].account_ref, "123456700",
            "title says depot"
        );
        assert_eq!(
            out.documents[1].account_ref, "",
            "no hint and two Girokonten: no account"
        );
        // the missing document keeps the PostBox due, and the sync says so
        assert!(!out.postbox_fetched, "the window must not move past it");
        assert_eq!(
            out.postbox_failed,
            ["comdirect:postbox:Fehler Steuermitteilung"]
        );
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(out.warnings[0].contains("1 von 2"), "{}", out.warnings[0]);
    }

    #[tokio::test]
    async fn no_download_after_a_cancel() {
        let (mut w, log) = wrapped(false, Some(vec![doc("Finanzreport", "x")]));
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        c.cancelled.set();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        assert!(w.docs.is_empty(), "nothing was downloaded");
        assert!(!log.lock().unwrap().contains(&"fints begin"));
    }

    #[tokio::test]
    async fn cancel_during_the_last_download_does_not_start_fints() {
        let (mut w, log) = wrapped_with(false, Some(vec![doc("Kontoauszug", "x")]), |r| {
            r.cancel_at = Some(0)
        });
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        assert!(matches!(
            w.respond(&c, ChallengeResponse::Poll).await,
            Err(crate::error::CoreError::SessionClosed)
        ));
        assert!(
            !log.lock().unwrap().contains(&"fints begin"),
            "no FinTS login after a cancel"
        );
        // finish performs the single REST logout; start_fints did not call it twice
        w.finish(&c).await;
        assert_eq!(
            log.lock()
                .unwrap()
                .iter()
                .filter(|s| **s == "rest finish")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn cancel_during_the_logout_does_not_start_fints() {
        let (mut w, log) = wrapped_with(false, Some(Vec::new()), |r| r.cancel_on_finish = true);
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        assert!(matches!(
            w.respond(&c, ChallengeResponse::Poll).await,
            Err(crate::error::CoreError::SessionClosed)
        ));
        w.finish(&c).await;
        let log = log.lock().unwrap();
        assert!(!log.contains(&"fints begin") && !log.contains(&"fints finish"));
    }

    #[tokio::test]
    async fn stored_documents_are_not_downloaded_again_while_one_download_fails() {
        let stored = doc("Kontoauszug", "IBAN DE75 2004 1155 0765 4321 00");
        let new = doc("Finanzreport", "x");
        let failed = doc("Fehler Steuermitteilung", "nicht geladen");
        let (mut w, _) = wrapped_with(
            false,
            Some(vec![stored.clone(), new.clone(), failed.clone()]),
            |r| {
                r.known.insert(stored.source_url.clone());
                r.stored_bytes
                    .insert(stored.source_url.clone(), stored.bytes.clone());
            },
        );
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        let out = w.fetch(&c).await.unwrap();
        // the stored copy is skipped (no bank download) but gets its account from its bytes
        assert_eq!(out.documents[0].source_url, stored.source_url);
        assert!(
            out.documents[0].bytes.is_empty(),
            "a copy deleted meanwhile must not come back"
        );
        assert_eq!(out.documents[0].account_ref, JOINT_IBAN);
        assert_eq!(out.documents[1].source_url, new.source_url);
        assert!(!out.documents[1].bytes.is_empty());
        assert!(
            !out.postbox_fetched,
            "the failed document keeps the PostBox due"
        );
        assert_eq!(out.postbox_failed, [failed.source_url]);
        assert!(out.warnings[0].contains("1 von 3"), "{:?}", out.warnings);
    }

    #[tokio::test]
    async fn stored_documents_of_an_earlier_batch_do_not_count_as_failed() {
        let docs: Vec<_> = (0..BATCH_DOCS + 5)
            .map(|i| doc(&format!("Finanzreport {i}"), "x"))
            .collect();
        let known: HashSet<String> = docs.iter().map(|d| d.source_url.clone()).collect();
        let (mut w, _) = wrapped_with(false, Some(docs), |r| r.known = known);
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        for _ in 0..4 {
            w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        }
        let out = w.fetch(&c).await.unwrap();
        assert!(out.postbox_fetched, "{:?}", out.warnings);
        assert!(out.postbox_failed.is_empty() && out.warnings.is_empty());
    }

    #[tokio::test]
    async fn incomplete_listing_keeps_the_postbox_due_while_still_downloading() {
        let (mut w, _) = wrapped_with(false, Some(vec![doc("Finanzreport", "x")]), |r| {
            r.incomplete = true
        });
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        let out = w.fetch(&c).await.unwrap();
        assert_eq!(out.documents.len(), 1, "successful entries are kept");
        assert!(!out.postbox_fetched, "the omitted part must be retried");
        assert!(out.postbox_partial);
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    }

    #[tokio::test]
    async fn empty_postbox_goes_straight_to_fints() {
        let (mut w, log) = wrapped(false, Some(Vec::new()));
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        assert!(matches!(
            w.respond(&c, ChallengeResponse::Poll).await.unwrap(),
            Phase::Ready
        ));
        assert!(w.fetch(&c).await.unwrap().postbox_fetched);
        assert_eq!(
            log.lock().unwrap()[..4],
            ["rest begin", "rest list", "rest finish", "fints begin"]
        );
    }

    #[tokio::test]
    async fn failed_postbox_listing_keeps_the_postbox_due() {
        let (mut w, _) = wrapped(false, None);
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        assert!(!w.fetch(&c).await.unwrap().postbox_fetched);
    }

    #[tokio::test]
    async fn cancelled_postbox_approval_never_opens_the_fints_dialog() {
        let (mut w, log) = wrapped(false, Some(Vec::new()));
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        w.finish(&c).await;
        assert_eq!(*log.lock().unwrap(), ["rest begin", "rest finish"]);
    }

    #[tokio::test]
    async fn a_document_of_a_skipped_account_goes_to_the_only_remaining_girokonto() {
        // the joint account is skipped, the Girokonto and the depot remain: one Girokonto is evidence enough
        let docs = vec![doc("Kontoauszug", "IBAN DE75 2004 1155 0765 4321 00")];
        let (mut w, _) = wrapped(false, Some(docs));
        let c = ctx(&[JOINT_IBAN]);
        w.begin(&c).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        w.respond(&c, ChallengeResponse::Poll).await.unwrap();
        assert_eq!(
            w.fetch(&c).await.unwrap().documents[0].account_ref,
            GIRO_IBAN
        );
    }

    #[test]
    fn the_rest_login_and_the_fints_wrapper_assign_documents_the_same_way() {
        // what the REST connector hands over: documents without an account, assigned once every
        // account and depot is known
        let all = accounts();
        let refs: Vec<&RemoteAccount> = all.iter().collect();
        let mut docs = vec![
            doc("Wertpapierabrechnung Kauf", "Depotnummer 123456700"),
            doc("Kontoauszug", "IBAN DE75 2004 1155 0765 4321 00"),
            doc("Information", "Neue Bedingungen"),
        ];
        assert!(docs.iter().all(|d| d.account_ref.is_empty()));
        assign_documents(&mut docs, &refs);
        let rest = ComdirectConnector::new();
        for d in &docs {
            assert_eq!(
                PostboxSource::assign(&rest, d, &refs)
                    .map(|a| a.external_ref.as_str())
                    .unwrap_or(""),
                d.account_ref
            );
        }
        assert_eq!(
            docs[0].account_ref, "123456700",
            "the depot, not the first account"
        );
        assert_eq!(docs[1].account_ref, JOINT_IBAN);
        assert_eq!(
            docs[2].account_ref, "",
            "two Girokonten and no hint: no account"
        );
        // one Girokonto: it carries what names no account
        let one: Vec<&RemoteAccount> = all
            .iter()
            .filter(|a| a.external_ref != JOINT_IBAN)
            .collect();
        let mut again = vec![doc("Information", "Neue Bedingungen")];
        assign_documents(&mut again, &one);
        assert_eq!(again[0].account_ref, GIRO_IBAN);
    }

    #[test]
    fn the_default_account_is_the_only_girokonto_never_the_first_of_several() {
        let all = accounts(); // two Girokonten, a depot and a card
        let refs: Vec<&RemoteAccount> = all.iter().collect();
        assert!(default_account(&refs).is_none());
        // one Girokonto among other accounts: it carries the PostBox
        let one: Vec<&RemoteAccount> = all
            .iter()
            .filter(|a| a.external_ref != JOINT_IBAN)
            .collect();
        assert_eq!(default_account(&one).unwrap().external_ref, GIRO_IBAN);
        // no Girokonto: only a single account is a default
        let cards: Vec<&RemoteAccount> = all
            .iter()
            .filter(|a| a.kind == AccountKind::CreditCard)
            .collect();
        assert_eq!(
            default_account(&cards).unwrap().kind,
            AccountKind::CreditCard
        );
        let depot_and_card: Vec<&RemoteAccount> = all
            .iter()
            .filter(|a| matches!(a.kind, AccountKind::Brokerage | AccountKind::CreditCard))
            .collect();
        assert!(default_account(&depot_and_card).is_none());
        assert!(default_account(&[]).is_none());
    }

    #[test]
    fn skipped_accounts_are_not_candidates() {
        let all = accounts();
        let refs: Vec<&RemoteAccount> = all
            .iter()
            .filter(|a| a.external_ref != JOINT_IBAN)
            .collect();
        let text = "IBAN DE75 2004 1155 0765 4321 00";
        assert!(assign_account("Kontoauszug", text, &refs).is_none());
    }
}
