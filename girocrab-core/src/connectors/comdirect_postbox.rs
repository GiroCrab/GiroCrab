//! comdirect PostBox next to a FinTS login (GitHub #838).
//!
//! comdirect offers its PostBox (statements, Finanzreport, trade confirmations,
//! tax documents) only through its REST API, while credit cards and transfers
//! need FinTS. [`FintsWithPostbox`] wraps the FinTS connector of a comdirect
//! login: FinTS runs first, from the login to the end of its dialog. Only then,
//! still inside `fetch`, it logs in to the REST API (same login name and PIN,
//! client id and secret from the settings, one session approval asked for
//! through [`FetchPrompt`], ADR 0002) and downloads the PostBox PDFs. So a PIN
//! that FinTS refuses never reaches the web login, where it could count as a
//! second failed try (#3718).
//!
//! The downloads run in short batches, each announced with a
//! [`ChallengeKind::Progress`] step, so the app shows how far it is instead of a
//! stalled approval. The REST part never creates accounts or bookings. What
//! FinTS fetched is not stored yet while it runs: an error, an expired approval
//! or a skipped one only leaves documents out, it never fails the fetch.
//!
//! The REST API does not say which account a document belongs to. After the
//! FinTS fetch, [`assign_account`] looks for the IBAN or account number of the
//! fetched accounts in the PDF text and sends securities documents to the
//! depot named there. What matches no single account stays without an account
//! instead of landing on a likely one (#4112). The user can move a document to
//! another account.

use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::Value;

use super::comdirect::ComdirectConnector;
use super::{
    BankConnector, Challenge, ChallengeKind, ChallengeResponse, ConnectContext, FetchPrompt,
    FetchResult, Phase, PromptAnswer, RemoteAccount,
};
use crate::documents::RemoteDocument;
use crate::error::{CoreError, CoreResult};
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
    /// Set when an authentication rejection happened after `begin` (during `list` or `download`).
    /// Propagated to `FetchResult::postbox_auth_failed` so stored web cookies are purged immediately.
    fn auth_error_message(&self) -> Option<String> {
        None
    }
    /// Called before `load_postbox` when the inner connector had partial product failures so the
    /// postbox keeps its cutoff open instead of advancing past temporarily absent accounts.
    fn set_products_partial(&mut self) {}
    async fn finish(&mut self, ctx: &ConnectContext);
    /// The connection's active accounts, told before `list`; `complete` =
    /// the fetch read all of them.
    fn set_accounts(&mut self, _accounts: &[&RemoteAccount], _complete: bool) {}
    /// Name of the document source in the app's steps ("Postbox", "Online-Archiv").
    fn label(&self) -> String {
        tr("Postbox").into()
    }
    /// The account a downloaded document belongs to; `None` leaves it without
    /// one. comdirect: the one account whose IBAN or number is in the PDF text.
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

/// How long the web login waits for its approval in the bank's app. The app sets no limit during
/// a fetch, and the bookings are only stored once this part is over. A TAN to type has no limit:
/// like any TAN of a fetch it waits for the user, who enters it or leaves it out.
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(300);

pub(crate) struct FintsWithPostbox {
    fints: Box<dyn BankConnector>,
    rest: Box<dyn PostboxSource>,
    /// Oldest document date to download (`YYYY-MM-DD`); empty = all.
    since: String,
    /// The FinTS dialog is over: it is closed before the web login.
    fints_ended: bool,
    /// The login's stored accounts, for a fetch of documents alone when the bookings fail
    /// (C24, whose bookings come from another service than its statements). Empty: the
    /// failure ends the sync.
    fallback_accounts: Vec<RemoteAccount>,
    /// The bookings failed: the approval must not say they are fetched.
    bookings_failed: bool,
    /// The PostBox web session was rejected, also in a fetch that then failed.
    session_rejected: bool,
}

/// What the PostBox part brought.
#[derive(Default)]
struct Loaded {
    docs: Vec<RemoteDocument>,
    /// The PostBox listing worked (even when it held nothing new) and every
    /// listed document came: only then the PostBox counts as fetched.
    fetched: bool,
    /// Something was left out, by the listing or by the user: the PostBox stays due.
    partial: bool,
    /// `source_url` of the listed documents not downloaded because they are stored.
    stored: HashSet<String>,
    /// `source_url` of the listed documents that did not come.
    failed: Vec<String>,
    /// Why the PostBox part did not (fully) work, for the sync's warnings.
    warnings: Vec<String>,
    /// The PostBox login failed with `CoreError::Authentication` (e.g. expired web session).
    auth_failed: bool,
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
            fints_ended: false,
            fallback_accounts: Vec::new(),
            bookings_failed: false,
            session_rejected: false,
        }
    }

    /// Fetches the documents also when the bank refuses the bookings, assigned among
    /// these stored accounts.
    pub(crate) fn with_fallback_accounts(mut self, accounts: Vec<RemoteAccount>) -> Self {
        self.fallback_accounts = accounts;
        self
    }

    /// Logs in to the web side and downloads the documents. Never an error: the bookings are
    /// fetched but not stored yet, so whatever goes wrong here may only cost documents.
    async fn load_postbox(&mut self, ctx: &ConnectContext) -> Loaded {
        let mut got = Loaded::default();
        // an automatic sync has nobody to approve the login
        let Some(prompt) = &ctx.prompt else {
            return got;
        };
        match self.sign_in(ctx, prompt).await {
            Ok(true) => {}
            Ok(false) => {
                crate::depot_debug::log("postbox: approval left out");
                got.warnings
                    .push(tr("Freigabe ausgelassen, die Dokumente wurden nicht geladen.").into());
                return got;
            }
            Err(e) => {
                got.auth_failed = matches!(e, CoreError::Authentication { .. });
                crate::depot_debug::log(&format!(
                    "postbox: login failed ({})",
                    e.to_string().chars().take(60).collect::<String>()
                ));
                got.warnings.push(e.to_string().chars().take(300).collect());
                return got;
            }
        }
        if ctx.cancelled.is_set() {
            return got;
        }
        let Some(entries) = self.rest.list(&self.since).await else {
            if let Some(msg) = self.rest.auth_error_message() {
                got.auth_failed = true;
                got.warnings.push(msg);
                return got;
            }
            crate::depot_debug::log("postbox: listing failed");
            got.warnings
                .push(tr("Die Liste der Dokumente konnte nicht gelesen werden.").into());
            return got;
        };
        if let Some(msg) = self.rest.auth_error_message() {
            got.auth_failed = true;
            got.partial = true;
            got.warnings.push(msg);
            return got;
        }
        crate::depot_debug::log(&format!(
            "postbox: {} documents since '{}'",
            entries.len(),
            self.since
        ));
        got.partial = self.rest.listing_incomplete();
        if got.partial {
            got.warnings.push(
                tr("Die Liste der Dokumente konnte nicht vollständig gelesen werden.").into(),
            );
        }
        got.fetched = self.download(ctx, prompt, &entries, &mut got).await && !got.partial;
        got
    }

    /// The web login up to its approval; `false` = the user left it out.
    async fn sign_in(&mut self, ctx: &ConnectContext, prompt: &FetchPrompt) -> CoreResult<bool> {
        // a cancelled FinTS fetch can end without an error
        if ctx.cancelled.is_set() {
            return Err(CoreError::SessionClosed);
        }
        let mut started = tokio::time::Instant::now();
        let mut phase = self.rest.begin(ctx).await?;
        loop {
            let (mut c, pending) = match phase {
                Phase::Ready => return Ok(true),
                Phase::Challenge(c) => {
                    // a new question, e.g. after switching between app and TAN, has its own time
                    started = tokio::time::Instant::now();
                    (c, false)
                }
                // checked after the poll: an approval given in time still counts
                Phase::Pending(_) if started.elapsed() >= APPROVAL_TIMEOUT => {
                    return Err(CoreError::Authentication {
                        message: tr("Die Freigabe ist abgelaufen.").into(),
                    });
                }
                Phase::Pending(c) => (c, true),
                Phase::ConfirmPayee(_) => {
                    return Err(CoreError::protocol("postbox: unexpected payee check"));
                }
            };
            let typed = matches!(c.kind, ChallengeKind::Code | ChallengeKind::ImageCode);
            c.title = trf("{0}: {1}", &[&self.rest.label(), &c.title]);
            let note = if self.bookings_failed {
                tr(
                    "Die Umsätze konnten nicht abgerufen werden. Mit dieser Freigabe werden nur die Dokumente geladen.",
                )
            } else {
                tr(
                    "Umsätze und Salden sind schon abgerufen. Wenn Sie diese Freigabe auslassen, fehlen nur die Dokumente. Abbrechen verwirft den ganzen Abruf.",
                )
            };
            c.message = format!("{}\n\n{}", c.message, note);
            let response = loop {
                let question = if pending {
                    Phase::Pending(c.clone())
                } else {
                    Phase::Challenge(c.clone())
                };
                match prompt.ask(question).await? {
                    PromptAnswer::Skip => return Ok(false),
                    // a late poll is no TAN: the question stays
                    PromptAnswer::Poll if typed => {}
                    PromptAnswer::Poll => break ChallengeResponse::Poll,
                    PromptAnswer::Code(code) => break ChallengeResponse::Code(code),
                }
            };
            if ctx.cancelled.is_set() {
                return Err(CoreError::SessionClosed);
            }
            phase = self.rest.respond(ctx, response).await?;
        }
    }

    /// Downloads the listed documents in batches. Before each one the app shows how far it is;
    /// its next poll starts the batch. `true` once every document is there.
    async fn download(
        &mut self,
        ctx: &ConnectContext,
        prompt: &FetchPrompt,
        entries: &[Value],
        got: &mut Loaded,
    ) -> bool {
        let mut next = 0;
        let mut skipped = false;
        while next < entries.len() {
            match prompt
                .ask(progress(&self.rest.label(), next, entries.len()))
                .await
            {
                Ok(PromptAnswer::Skip) => {
                    got.partial = true;
                    skipped = true;
                    break;
                }
                Ok(_) => {}
                Err(_) => return false, // cancelled: nothing of this sync is stored
            }
            let started = Instant::now();
            let first = next;
            while next < entries.len()
                && next - first < BATCH_DOCS
                && started.elapsed() < BATCH_TIME
            {
                // every download marks the document read at the bank: none after a cancel
                if ctx.cancelled.is_set() {
                    crate::depot_debug::log("postbox: cancelled, no further download");
                    return false;
                }
                let docs_before = got.docs.len();
                self.load_document(ctx, &entries[next], got).await;
                if let Some(msg) = self.rest.auth_error_message() {
                    // Drop the stub of the auth-rejected document so it is not counted as a
                    // per-document retry failure; the expired session is purged on store.
                    got.docs.truncate(docs_before);
                    // the documents that failed before the rejection still count their try
                    got.failed = failed_sources(got);
                    got.auth_failed = true;
                    got.partial = true;
                    got.warnings.push(msg);
                    return false;
                }
                next += 1;
            }
        }
        // tried, but neither downloaded nor stored
        let missing = next
            - got
                .docs
                .iter()
                .filter(|d| !d.bytes.is_empty() || got.stored.contains(&d.source_url))
                .count();
        crate::depot_debug::log(&format!(
            "postbox: {} of {} documents downloaded",
            next - missing,
            entries.len()
        ));
        if skipped {
            got.warnings.push(trf(
                "{0} von {1} Dokumenten geladen, der Rest wurde ausgelassen.",
                &[&(next - missing), &entries.len()],
            ));
        }
        if missing > 0 {
            // the window must not move past what is missing: storing the result counts the
            // tries per document and gives up after `POSTBOX_TRIES`
            got.failed = failed_sources(got);
            got.warnings.push(trf(
                "{0} von {1} Dokumenten nicht geladen. Nach {2} Fehlversuchen lässt GiroCrab ein Dokument aus, dann bitte im Online-Banking laden.",
                &[&missing, &entries.len(), &super::persist::POSTBOX_TRIES],
            ));
        }
        missing == 0
    }

    /// One listed document. A stored one is not downloaded: that would mark it read again. Its
    /// stub stays so the stored copy still gets its account.
    async fn load_document(&mut self, ctx: &ConnectContext, entry: &Value, got: &mut Loaded) {
        let stub = self.rest.stub(entry);
        if let Some(mut d) = stub.clone().filter(|d| self.rest.is_known(&d.source_url)) {
            got.stored.insert(d.source_url.clone());
            if let Some(bytes) = self.rest.stored_bytes(&d.source_url) {
                d.bytes = bytes.to_vec();
            }
            got.docs.push(d);
            return;
        }
        got.docs
            .extend(self.rest.download(ctx, entry).await.or(stub));
    }
}

/// The step the app shows while the PostBox downloads run.
fn progress(label: &str, done: usize, total: usize) -> Phase {
    Phase::Pending(Challenge {
        kind: ChallengeKind::Progress,
        title: trf("{0} wird geladen", &[&label]),
        message: trf(
            "Freigabe erhalten. {0} von {1} Dokumenten geladen.",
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
        self.fints.begin(ctx).await
    }

    async fn respond(
        &mut self,
        ctx: &ConnectContext,
        response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        self.fints.respond(ctx, response).await
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let (mut out, failed) = match self.fints.fetch(ctx).await {
            Ok(out) => (out, None),
            // only a refusal of the bank (daily limit ...): a lost consent still asks for a
            // new one
            Err(e @ CoreError::Bank { .. })
                if self
                    .fallback_accounts
                    .iter()
                    .any(|a| !ctx.skipped_accounts.contains(&a.external_ref)) =>
            {
                let out = FetchResult {
                    accounts: self.fallback_accounts.clone(),
                    accounts_complete: true,
                    documents_only: true,
                    ..Default::default()
                };
                (out, Some(e))
            }
            Err(e) => return Err(e),
        };
        self.bookings_failed = failed.is_some();
        // the web approval can take minutes: no FinTS dialog stays open for it
        self.fints.finish(ctx).await;
        self.fints_ended = true;
        let accounts: Vec<&RemoteAccount> = out
            .accounts
            .iter()
            .filter(|a| !ctx.skipped_accounts.contains(&a.external_ref))
            .collect();
        self.rest.set_accounts(&accounts, out.accounts_complete);
        if out.partial_products {
            self.rest.set_products_partial();
        }
        // Pass the updated state returned by the inner connector (e.g. `person_id` learned on a
        // first Scalable CLI sync) into the postbox login.
        let postbox_ctx = if let Some(ref state) = out.state {
            let mut updated = ctx.clone();
            updated.state = state.clone();
            updated
        } else {
            ctx.clone()
        };
        let mut got = self.load_postbox(&postbox_ctx).await;
        let mut matched = 0usize;
        for d in &mut got.docs {
            if let Some(a) = self.rest.assign(d, &accounts) {
                d.account_ref = a.external_ref.clone();
                matched += 1;
            }
            // stored bytes only served to find the account: a copy the user deleted
            // during the sync must not come back
            if got.stored.contains(&d.source_url) {
                d.bytes.clear();
            }
        }
        crate::depot_debug::log(&format!(
            "postbox: {matched} of {} documents got an account",
            got.docs.len()
        ));
        out.documents.extend(got.docs);
        out.postbox_fetched = got.fetched;
        out.postbox_partial = got.partial;
        out.postbox_failed = got.failed;
        out.postbox_auth_failed = got.auth_failed;
        self.session_rejected = got.auth_failed;
        let label = self.rest.label();
        out.warnings.extend(
            got.warnings
                .iter()
                .map(|why| trf("{0}: {1}", &[&label, why])),
        );
        if let Some(e) = failed {
            // nothing listed either: the sync fails as it would without documents
            if !(out.postbox_fetched || out.postbox_partial || !out.postbox_failed.is_empty()) {
                return Err(e);
            }
            // they only served to assign the documents: nothing of them is stored
            out.accounts.clear();
            out.accounts_complete = false;
            out.warnings.insert(0, e.to_string());
        }
        Ok(out)
    }

    async fn finish(&mut self, ctx: &ConnectContext) {
        self.rest.finish(ctx).await;
        if !self.fints_ended {
            self.fints.finish(ctx).await;
        }
    }

    fn state_after_failed_fetch(&self) -> Option<SecretJson> {
        self.fints.state_after_failed_fetch()
    }

    fn postbox_session_rejected(&self) -> bool {
        self.session_rejected
    }
}

/// `source_url` of the tried documents that neither came nor are stored.
fn failed_sources(got: &Loaded) -> Vec<String> {
    got.docs
        .iter()
        .filter(|d| {
            d.bytes.is_empty() && !d.source_url.is_empty() && !got.stored.contains(&d.source_url)
        })
        .map(|d| d.source_url.clone())
        .collect()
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
        found.map_or("no account", |a| kind_name(a.kind))
    ));
    found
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
/// document goes to the depot among the matches. One that names no depot of
/// a login with depots stays without an account: not the only depot, not the
/// clearing account (#4112).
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
        match depots.as_slice() {
            [depot] => return Some(depot),
            // several depots named: a securities document is none of the cash accounts'
            [_, _, ..] => return None,
            [] if accounts.iter().any(|a| a.kind == AccountKind::Brokerage) => return None,
            [] => {}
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

/// Numbers split by one space behind their label, as in „Depotnr.: 1234567 00“, without leading
/// zeros. Without the label, two groups of digits are no number: the blocks of a printed IBAN or
/// the parts of a reference number must not name an account.
pub(crate) fn split_numbers(text: &str) -> Vec<String> {
    static LABELLED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:depot|konto)(?:nummer|[- ]?nr\.?)?\s*:?\s*(\d+) (\d+)\b")
            .expect("valid regex")
    });
    LABELLED
        .captures_iter(text)
        .map(|c| {
            format!("{}{}", &c[1], &c[2])
                .trim_start_matches('0')
                .to_string()
        })
        .collect()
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
    let mut numbers: Vec<String> = text
        .split(|c: char| !c.is_ascii_digit())
        .map(|n| n.trim_start_matches('0'))
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect();
    numbers.extend(split_numbers(text));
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
        digits.len() >= 6 && numbers.iter().any(|n| n == digits)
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
    fn securities_document_goes_to_the_depot_only_with_its_number() {
        // no depot number in the text: no account, not the login's only depot (#4112)
        assert_eq!(assign("Wertpapierabrechnung Verkauf", ""), None);
        assert_eq!(assign("Dividendengutschrift", "Neue Bedingungen"), None);
        // with its number, these titles name securities documents: the depot, not the Girokonto
        // that shares the number (#805)
        let text = "Depot 123456700";
        for title in [
            "Wertpapierabrechnung Verkauf",
            "Basisinformationsblatt aktualisiert WKN A1JX52",
            "Steuermitteilung",
            "Ex-post-Kosteninformation 2025",
            "Verlustreport 2025",
        ] {
            assert_eq!(assign(title, text).as_deref(), Some("123456700"), "{title}");
        }
        // a Jahressteuerbescheinigung is not about the depot alone
        assert_eq!(assign("Jahressteuerbescheinigung 2025", ""), None);
    }

    #[test]
    fn a_depot_number_split_by_a_space_is_one_number() {
        // „Depotnr.: 1234567 00“ names the depot 123456700 (#4112)
        let text = "Depotnr.: 1234567 00 Verwahrart Girosammel";
        assert_eq!(
            assign("Wertpapierabrechnung Kauf", text).as_deref(),
            Some("123456700")
        );
        // two groups that together are no account of the login: none
        assert_eq!(
            assign("Wertpapierabrechnung Kauf", "Depotnr.: 1234567 99"),
            None
        );
        // more than one space between them: two numbers, not one
        assert_eq!(
            assign("Wertpapierabrechnung Kauf", "Depotnr.: 1234567  00"),
            None
        );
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

    // --- the wrapped sync: FinTS first, then the REST approval ---

    use crate::connectors::{FetchPrompt, PromptAnswer, SyncSession, SyncStep};
    use crate::error::CoreError;
    use crate::models::ConnectorKind;
    use crate::secret::SecretString;
    use std::sync::{Arc, Mutex};

    /// How long the approval may take.
    const FIVE_MINUTES: Duration = Duration::from_secs(300);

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
        refused: bool,
    }

    #[async_trait]
    impl BankConnector for Fints {
        async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
            self.log.lock().unwrap().push("fints begin");
            if self.refused {
                return Err(CoreError::Authentication {
                    message: "9942 PIN ungültig".into(),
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
        /// The approval never comes.
        never_approved: bool,
        /// Cancel during this download index.
        cancel_at: Option<usize>,
        /// Keys already stored for this login: no repeated download.
        known: HashSet<String>,
        /// Stored PDF bytes of unassigned documents, for account assignment.
        stored_bytes: HashMap<String, Vec<u8>>,
        /// Listing returned entries but was incomplete (one sub-source failed).
        incomplete: bool,
        /// The web session is rejected at this download index.
        reject_at: Option<usize>,
        rejected: bool,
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
        async fn respond(&mut self, _: &ConnectContext, r: ChallengeResponse) -> CoreResult<Phase> {
            // the dialog's link to the other method, as at Consorsbank
            if let ChallengeResponse::Code(word) = &r {
                self.polls = 0;
                let mut c = push("Freigeben");
                if word.expose() == "TAN" {
                    c.kind = ChallengeKind::Code;
                }
                return Ok(Phase::Challenge(c));
            }
            self.polls += 1;
            Ok(if self.polls < 2 || self.never_approved {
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
            if self.reject_at == Some(i) {
                self.rejected = true;
                return None;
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
        fn auth_error_message(&self) -> Option<String> {
            self.rejected.then(|| "Sitzung abgelaufen".to_string())
        }
        async fn finish(&mut self, _: &ConnectContext) {
            self.log.lock().unwrap().push("rest finish");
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
            never_approved: false,
            cancel_at: None,
            known: HashSet::new(),
            stored_bytes: HashMap::new(),
            incomplete: false,
            reject_at: None,
            rejected: false,
        };
        configure(&mut rest);
        let w = FintsWithPostbox::with_source(
            Box::new(Fints {
                log: log.clone(),
                refused: false,
            }),
            Box::new(rest),
            "2026-11-01".into(),
        );
        (w, log)
    }

    /// Logs in and fetches; `answer` is the user, asked with every question of the fetch.
    async fn sync(
        w: &mut FintsWithPostbox,
        c: &mut ConnectContext,
        mut answer: impl FnMut(&Challenge) -> PromptAnswer,
    ) -> (FetchResult, Vec<Challenge>) {
        let (prompt, mut questions) = FetchPrompt::cancelled_by(c.cancelled.clone());
        c.prompt = Some(prompt);
        assert!(matches!(w.begin(c).await.unwrap(), Phase::Ready));
        let mut asked = Vec::new();
        let out = {
            let mut fetch = w.fetch(c);
            loop {
                tokio::select! {
                    biased;
                    out = &mut fetch => break out.unwrap(),
                    Some((q, reply)) = questions.recv() => {
                        let (Phase::Challenge(q) | Phase::Pending(q)) = q else {
                            panic!("no question for the user")
                        };
                        let _ = reply.send(answer(&q));
                        asked.push(q);
                    }
                }
            }
        };
        w.finish(c).await;
        (out, asked)
    }

    /// [`sync`] with a user who approves the login and waits for the downloads.
    async fn approved(w: &mut FintsWithPostbox, skipped: &[&str]) -> (FetchResult, Vec<Challenge>) {
        sync(w, &mut ctx(skipped), |_| PromptAnswer::Poll).await
    }

    /// The bookings side refuses the fetch.
    struct Refusing(fn() -> CoreError);

    #[async_trait]
    impl BankConnector for Refusing {
        async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
            Ok(Phase::Ready)
        }
        async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
            Ok(Phase::Ready)
        }
        async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
            Err((self.0)())
        }
        async fn finish(&mut self, _: &ConnectContext) {}
    }

    fn rate_limit() -> CoreError {
        CoreError::Bank {
            code: "ASPSP_RATE_LIMIT_EXCEEDED".into(),
            message: "limit reached".into(),
        }
    }

    /// A C24 login with one stored account that the user renamed, a pending full fetch
    /// and a last sync long ago, whose bookings fail with `error`.
    fn refused_c24(error: fn() -> CoreError) -> (SyncSession, Arc<crate::vault::Vault>, i64) {
        use crate::models::ConnectorKind;
        let dir = crate::test_support::thread_temp_path("gc-c24-refused");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.db").to_string_lossy().into();
        let vault = crate::vault::Vault::open(path, vec![7u8; 32]).unwrap();
        let connection_id = {
            let db = vault.db().unwrap();
            db.execute(
                "INSERT INTO bank_connections(connector, display_name, login_name)
                 VALUES ('enablebanking:DE:C24', 'C24', 'x')",
                [],
            )
            .unwrap();
            db.last_insert_rowid()
        };
        let mut stored = acc("uid-1", GIRO_IBAN, "123456700", AccountKind::Checking);
        stored.name = "Girokonto".into();
        stored.owner = "Erika Muster".into();
        stored.balance_cents = 12_345;
        stored.balance_date = "2026-11-01".into();
        let first = FetchResult {
            accounts: vec![stored],
            accounts_complete: true,
            ..Default::default()
        };
        crate::connectors::persist::store_fetch(
            &vault,
            ConnectorKind::EnableBanking,
            connection_id,
            first,
        )
        .unwrap();
        vault
            .db()
            .unwrap()
            .execute_batch(
                "UPDATE accounts SET name = 'Mein Konto';
                 UPDATE bank_connections SET last_sync_unix = 1, state_json = 'kept';",
            )
            .unwrap();
        vault
            .set_setting(format!("sync.history.{connection_id}"), "max".into())
            .unwrap();
        let (mut w, _) = wrapped(false, Some(vec![doc("Kontoauszug", GIRO_IBAN)]));
        w.fints = Box::new(Refusing(error));
        let w = w.with_fallback_accounts(vault.c24_fallback_accounts(connection_id).unwrap());
        let ctx = ConnectContext {
            connection_id,
            ..ctx(&[])
        };
        let session = SyncSession::new(
            vault.clone(),
            ConnectorKind::EnableBanking,
            Box::new(w),
            ctx,
            Some("max".into()),
        );
        (session, vault, connection_id)
    }

    /// Everything a sync may change besides the documents.
    fn sync_state(vault: &crate::vault::Vault, connection_id: i64) -> Vec<String> {
        let account: String = vault
            .db()
            .unwrap()
            .query_row(
                "SELECT json_array(a.name, a.owner, a.balance_cents, a.balance_date,
                                   a.access_revoked, a.last_fetch_unix, c.last_sync_unix,
                                   c.state_json)
                   FROM accounts a JOIN bank_connections c ON c.id = a.connection_id",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let history = vault
            .get_setting(format!("sync.history.{connection_id}"))
            .unwrap();
        vec![account, format!("{history:?}")]
    }

    #[tokio::test]
    async fn refused_bookings_still_bring_the_statements() {
        let (s, vault, connection_id) = refused_c24(rate_limit);
        let before = sync_state(&vault, connection_id);
        let mut step = s.start().await.unwrap();
        if let SyncStep::NeedsChallenge { challenge } = &step {
            assert!(challenge.message.contains("nur die Dokumente"));
        } else {
            panic!("no approval asked: {step:?}");
        }
        let summary = loop {
            match step {
                SyncStep::Finished { summary } => break summary,
                _ => step = s.poll().await.unwrap(),
            }
        };
        assert_eq!(summary.documents_imported, 1);
        assert_eq!(summary.postbox_documents, Some(1));
        assert_eq!(summary.warnings.len(), 1, "{:?}", summary.warnings);
        assert!(summary.warnings[0].contains("ASPSP_RATE_LIMIT_EXCEEDED"));
        assert!(summary.revoked_accounts.is_empty() && summary.new_accounts.is_empty());
        assert_eq!(sync_state(&vault, connection_id), before);
        let assigned: i64 = vault
            .db()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM booking_documents d JOIN accounts a ON a.id = d.account_id
                  WHERE a.external_ref = 'uid-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(assigned, 1);
    }

    /// A Scalable login with a saved web session, whose bookings are refused while the web
    /// login rejects that session. The session fetched with is the one `used` names.
    async fn rejected_session_after_refused_bookings(
        replace_meanwhile: bool,
    ) -> (Vault2, i64, CoreError) {
        let dir = crate::test_support::thread_temp_path("gc-scalable-rejected");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.db").to_string_lossy().into();
        let vault = crate::vault::Vault::open(path, vec![7u8; 32]).unwrap();
        let connection_id = {
            let db = vault.db().unwrap();
            db.execute(
                "INSERT INTO bank_connections(connector, display_name, login_name)
                 VALUES (?1, 'Scalable', 'x')",
                [crate::connectors::scalable_postbox::SCALABLE_KEY],
            )
            .unwrap();
            db.last_insert_rowid()
        };
        vault
            .set_scalable_web_session(connection_id, "session=old".into())
            .unwrap();
        let used =
            crate::connectors::scalable_session_fingerprint(&vault.db().unwrap(), connection_id)
                .unwrap();
        let (mut w, _) = wrapped_with(true, None, |_| {});
        w.fints = Box::new(Refusing(rate_limit));
        let w = w.with_fallback_accounts(accounts());
        let ctx = ConnectContext {
            connection_id,
            ..ctx(&[])
        };
        let mut session = SyncSession::new(
            vault.clone(),
            ConnectorKind::ScalableCapital,
            Box::new(w),
            ctx,
            None,
        );
        session.scalable_session = used;
        if replace_meanwhile {
            vault
                .set_scalable_web_session(connection_id, "session=new".into())
                .unwrap();
        }
        let mut step = session.start().await;
        for _ in 0..10 {
            match step {
                Ok(SyncStep::Finished { .. }) => panic!("the bookings were refused"),
                Ok(SyncStep::NeedsChallenge { .. }) => step = session.skip().await,
                Ok(_) => step = session.poll().await,
                Err(e) => return (vault, connection_id, e),
            }
        }
        panic!("the sync did not end");
    }

    type Vault2 = Arc<crate::vault::Vault>;

    #[tokio::test]
    async fn a_session_rejected_while_the_bookings_fail_is_deleted() {
        let (vault, connection_id, error) = rejected_session_after_refused_bookings(false).await;
        // the bookings error is the one reported
        assert!(matches!(error, CoreError::Bank { .. }), "{error:?}");
        assert!(!vault.has_scalable_web_session(connection_id).unwrap());
    }

    #[tokio::test]
    async fn a_newer_session_survives_the_rejection_of_the_old_one() {
        let (vault, connection_id, error) = rejected_session_after_refused_bookings(true).await;
        assert!(matches!(error, CoreError::Bank { .. }), "{error:?}");
        assert!(vault.has_scalable_web_session(connection_id).unwrap());
    }

    #[tokio::test]
    async fn refused_bookings_stay_an_error_without_statements() {
        // the approval is left out: the bank's refusal is reported
        let (s, vault, connection_id) = refused_c24(rate_limit);
        let before = sync_state(&vault, connection_id);
        s.start().await.unwrap();
        let error = s.skip().await.unwrap_err();
        assert!(matches!(error, CoreError::Bank { .. }), "{error:?}");
        assert_eq!(sync_state(&vault, connection_id), before);

        // a lost consent asks for a new one, not for the statements
        let (s, _vault, _) = refused_c24(|| CoreError::Authentication {
            message: "consent expired".into(),
        });
        let error = s.start().await.unwrap_err();
        assert!(
            matches!(error, CoreError::Authentication { .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_pin_refused_by_fints_never_reaches_the_web_login() {
        let (mut w, log) = wrapped(false, Some(Vec::new()));
        w.fints = Box::new(Fints {
            log: log.clone(),
            refused: true,
        });
        let c = ctx(&[]);
        assert!(matches!(
            w.begin(&c).await,
            Err(CoreError::Authentication { .. })
        ));
        w.finish(&c).await;
        assert!(!log.lock().unwrap().contains(&"rest begin"));
    }

    #[tokio::test]
    async fn fints_is_over_before_the_postbox_asks_for_its_approval() {
        let docs = vec![
            doc("Kontoauszug", "IBAN DE75 2004 1155 0765 4321 00"),
            doc(
                "Finanzreport",
                "DE02200411550123456700 DE75200411550765432100",
            ),
        ];
        let (mut w, log) = wrapped(false, Some(docs));
        let (out, asked) = approved(&mut w, &[]).await;
        assert_eq!(
            *log.lock().unwrap(),
            [
                "fints begin",
                "fints fetch",
                "fints finish",
                "rest begin",
                "rest list",
                "rest finish"
            ]
        );
        // the approval, still open, then the downloads as a progress step
        let kinds: Vec<_> = asked.iter().map(|q| q.kind).collect();
        assert_eq!(
            kinds,
            [
                ChallengeKind::DecoupledPush,
                ChallengeKind::DecoupledPush,
                ChallengeKind::Progress
            ]
        );
        for q in &asked[..2] {
            assert_eq!(q.title, "Postbox: Freigeben");
            assert!(q.message.contains("Abbrechen verwirft den ganzen Abruf"));
        }
        assert!(asked[2].message.contains("0 von 2"), "{}", asked[2].message);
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
    async fn failed_postbox_login_keeps_the_fints_result() {
        let (mut w, _) = wrapped(true, None);
        let (out, asked) = approved(&mut w, &[]).await;
        assert!(asked.is_empty());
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
    }

    #[tokio::test(start_paused = true)]
    async fn an_approval_that_never_comes_only_costs_the_documents() {
        let (mut w, log) = wrapped_with(false, Some(Vec::new()), |r| r.never_approved = true);
        let mut c = ctx(&[]);
        let (prompt, mut questions) = FetchPrompt::cancelled_by(c.cancelled.clone());
        c.prompt = Some(prompt);
        // the app polls every two seconds and sets no limit during a fetch
        let app = tokio::spawn(async move {
            while let Some((_, reply)) = questions.recv().await {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let _ = reply.send(PromptAnswer::Poll);
            }
        });
        let started = tokio::time::Instant::now();
        w.begin(&c).await.unwrap();
        let out = w.fetch(&c).await.unwrap();
        app.abort();
        assert_eq!(started.elapsed(), FIVE_MINUTES);
        assert_eq!(out.accounts.len(), 4);
        assert!(!out.postbox_fetched && !out.postbox_partial);
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(
            out.warnings[0].contains("Die Freigabe ist abgelaufen"),
            "{}",
            out.warnings[0]
        );
        assert!(!log.lock().unwrap().contains(&"rest list"));
    }

    /// A sync session of the wrapped login with a vault to store into.
    fn session(w: FintsWithPostbox) -> (SyncSession, Arc<crate::vault::Vault>) {
        let dir = crate::test_support::thread_temp_path("gc-fints-first");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.db").to_string_lossy().into();
        let vault = crate::vault::Vault::open(path, vec![7u8; 32]).unwrap();
        let kind = crate::models::ConnectorKind::FinTsGeneric;
        let connection_id = vault
            .add_bank_connection(kind, String::new(), "login".into())
            .unwrap();
        let ctx = ConnectContext {
            connection_id,
            ..ctx(&[])
        };
        let session = SyncSession::new(vault.clone(), kind, Box::new(w), ctx, None);
        (session, vault)
    }

    #[tokio::test(start_paused = true)]
    async fn web_errors_and_an_expired_approval_never_discard_what_fints_fetched() {
        // the web login fails at once
        let (s, vault) = session(wrapped(true, None).0);
        let step = s.start().await.unwrap();
        assert!(matches!(step, SyncStep::Finished { .. }), "{step:?}");
        assert_eq!(vault.list_accounts().unwrap().len(), 4);

        // the approval stays open for too long
        let (s, vault) = session(wrapped_with(false, None, |r| r.never_approved = true).0);
        let step = s.start().await.unwrap();
        assert!(matches!(step, SyncStep::NeedsChallenge { .. }), "{step:?}");
        assert!(s.is_fetching(), "the approval can be left out");
        let step = s.poll().await.unwrap();
        assert!(matches!(step, SyncStep::StillWaiting { .. }), "{step:?}");
        tokio::time::advance(FIVE_MINUTES).await;
        let SyncStep::Finished { summary } = s.poll().await.unwrap() else {
            panic!("the sync must not wait for ever")
        };
        assert_eq!(summary.warnings.len(), 1, "{:?}", summary.warnings);
        assert_eq!(vault.list_accounts().unwrap().len(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn switching_back_to_the_app_approval_starts_its_time_anew() {
        let (s, _vault) = session(wrapped(false, Some(Vec::new())).0);
        s.start().await.unwrap();
        s.submit_code("TAN".into()).await.unwrap();
        // a TAN to type has no limit
        tokio::time::advance(FIVE_MINUTES * 2).await;
        s.submit_code("APP".into()).await.unwrap();
        let step = s.poll().await.unwrap();
        assert!(matches!(step, SyncStep::StillWaiting { .. }), "{step:?}");
        let SyncStep::Finished { summary } = s.poll().await.unwrap() else {
            panic!("approved, no documents")
        };
        assert!(summary.warnings.is_empty(), "{:?}", summary.warnings);
    }

    #[tokio::test]
    async fn a_skipped_approval_only_leaves_the_documents_out() {
        let (mut w, log) = wrapped(false, Some(vec![doc("Kontoauszug", "x")]));
        let (out, asked) = sync(&mut w, &mut ctx(&[]), |_| PromptAnswer::Skip).await;
        assert_eq!(asked.len(), 1);
        assert_eq!(out.accounts.len(), 4);
        assert!(!out.postbox_fetched, "the PostBox stays due");
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(!log.lock().unwrap().contains(&"rest list"));
    }

    #[tokio::test]
    async fn an_automatic_sync_does_not_start_the_web_login() {
        let (mut w, log) = wrapped(false, Some(Vec::new()));
        let c = ctx(&[]);
        w.begin(&c).await.unwrap();
        let out = w.fetch(&c).await.unwrap();
        assert_eq!(out.accounts.len(), 4);
        assert!(!out.postbox_fetched && out.warnings.is_empty());
        assert!(!log.lock().unwrap().contains(&"rest begin"));
    }

    #[tokio::test]
    async fn many_documents_are_downloaded_in_batches_with_progress() {
        let docs: Vec<_> = (0..45)
            .map(|i| doc(&format!("Information {i}"), "Neue Bedingungen"))
            .collect();
        let (mut w, _) = wrapped(false, Some(docs));
        let (out, asked) = approved(&mut w, &[]).await;
        let seen: Vec<&str> = asked[2..].iter().map(|q| q.message.as_str()).collect();
        assert_eq!(seen.len(), 3, "{seen:?}");
        for (m, n) in seen.iter().zip(["0 von 45", "20 von 45", "40 von 45"]) {
            assert!(m.contains(n), "{m}");
        }
        assert_eq!(out.documents.len(), 45);
        // nothing in the texts names an account and the login has two Girokonten: none is chosen
        assert!(out.documents.iter().all(|d| d.account_ref.is_empty()));
    }

    #[tokio::test]
    async fn skipping_the_downloads_keeps_what_came_and_the_postbox_due() {
        let docs: Vec<_> = (0..45)
            .map(|i| doc(&format!("Information {i}"), "Neue Bedingungen"))
            .collect();
        let (mut w, _) = wrapped(false, Some(docs));
        let (out, _) = sync(&mut w, &mut ctx(&[]), |q| {
            if q.message.contains("20 von 45") {
                PromptAnswer::Skip
            } else {
                PromptAnswer::Poll
            }
        })
        .await;
        assert_eq!(out.documents.len(), 20);
        assert!(!out.postbox_fetched && out.postbox_partial);
        assert!(out.postbox_failed.is_empty(), "the others were not tried");
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(out.warnings[0].contains("20 von 45"), "{:?}", out.warnings);
    }

    #[tokio::test]
    async fn skipping_the_downloads_does_not_count_a_failed_one_as_loaded() {
        let mut docs: Vec<_> = (0..45)
            .map(|i| doc(&format!("Information {i}"), "Neue Bedingungen"))
            .collect();
        docs[3] = doc("Fehler Steuermitteilung", "nicht geladen");
        let (mut w, _) = wrapped(false, Some(docs));
        let (out, _) = sync(&mut w, &mut ctx(&[]), |q| {
            if q.message.contains("20 von 45") {
                PromptAnswer::Skip
            } else {
                PromptAnswer::Poll
            }
        })
        .await;
        assert_eq!(out.warnings.len(), 2, "{:?}", out.warnings);
        assert!(out.warnings[0].contains("19 von 45"), "{:?}", out.warnings);
        assert!(out.warnings[1].contains("1 von 45"), "{:?}", out.warnings);
        assert_eq!(out.postbox_failed.len(), 1);
    }

    /// A document that failed before the web session was rejected still counts its try; the
    /// rejected one does not.
    #[tokio::test]
    async fn a_failure_before_the_session_is_rejected_still_counts() {
        let docs = vec![
            doc("Finanzreport", "x"),
            doc("Fehler Steuermitteilung", "nicht geladen"),
            doc("Depotauszug", "y"),
        ];
        let (mut w, _) = wrapped_with(false, Some(docs), |r| r.reject_at = Some(2));
        let (out, _) = approved(&mut w, &[]).await;
        assert!(out.postbox_auth_failed);
        assert_eq!(
            out.postbox_failed,
            ["comdirect:postbox:Fehler Steuermitteilung"]
        );
        assert!(
            out.documents.iter().all(|d| d.title != "Depotauszug"),
            "the rejected document is no failed try"
        );
    }

    #[tokio::test]
    async fn failed_download_without_text_gets_no_account() {
        let docs = vec![
            doc("Fehler Steuermitteilung", "nicht geladen"),
            doc("Finanzreport", "x"),
        ];
        let (mut w, _) = wrapped(false, Some(docs));
        let (out, _) = approved(&mut w, &[]).await;
        assert!(out.documents[0].bytes.is_empty());
        assert_eq!(
            out.documents[0].account_ref, "",
            "a title alone names no depot (#4112)"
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
    async fn cancelled_during_the_approval_nothing_more_goes_to_the_web() {
        let (mut w, log) = wrapped(false, Some(vec![doc("Finanzreport", "x")]));
        let mut c = ctx(&[]);
        let cancelled = c.cancelled.clone();
        let (out, _) = sync(&mut w, &mut c, |_| {
            cancelled.set();
            PromptAnswer::Poll
        })
        .await;
        assert!(out.documents.is_empty());
        assert_eq!(
            log.lock().unwrap()[3..],
            ["rest begin", "rest finish"],
            "no listing after a cancel"
        );
    }

    #[tokio::test]
    async fn cancelled_during_fints_the_web_login_does_not_start() {
        let (mut w, log) = wrapped(false, Some(Vec::new()));
        let mut c = ctx(&[]);
        c.cancelled.set();
        let (_, asked) = sync(&mut w, &mut c, |_| PromptAnswer::Poll).await;
        assert!(asked.is_empty());
        assert!(!log.lock().unwrap().contains(&"rest begin"));
    }

    #[tokio::test]
    async fn no_download_after_a_cancel() {
        let docs = vec![doc("Finanzreport", "x"), doc("Kontoauszug", "y")];
        let (mut w, _) = wrapped_with(false, Some(docs), |r| r.cancel_at = Some(0));
        let (out, _) = approved(&mut w, &[]).await;
        assert_eq!(out.documents.len(), 1, "only the one already on its way");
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
        let (out, _) = approved(&mut w, &[]).await;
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
        let (out, _) = approved(&mut w, &[]).await;
        assert!(out.postbox_fetched, "{:?}", out.warnings);
        assert!(out.postbox_failed.is_empty() && out.warnings.is_empty());
    }

    #[tokio::test]
    async fn incomplete_listing_keeps_the_postbox_due_while_still_downloading() {
        let docs = vec![
            doc("Finanzreport", "x"),
            doc("Fehler Kontoauszug", "nicht geladen"),
        ];
        let (mut w, _) = wrapped_with(false, Some(docs), |r| r.incomplete = true);
        let (out, _) = approved(&mut w, &[]).await;
        assert!(!out.documents[0].bytes.is_empty(), "what came is kept");
        assert!(!out.postbox_fetched, "the omitted part must be retried");
        assert!(out.postbox_partial);
        // the failed download does not hide that the list itself was incomplete
        assert_eq!(out.warnings.len(), 2, "{:?}", out.warnings);
    }

    #[tokio::test]
    async fn an_empty_postbox_counts_as_fetched() {
        let (mut w, _) = wrapped(false, Some(Vec::new()));
        let (out, asked) = approved(&mut w, &[]).await;
        assert!(out.postbox_fetched);
        assert_eq!(asked.len(), 2, "no download step");
    }

    #[tokio::test]
    async fn failed_postbox_listing_keeps_the_postbox_due() {
        let (mut w, _) = wrapped(false, None);
        let (out, _) = approved(&mut w, &[]).await;
        assert!(!out.postbox_fetched);
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    }

    #[tokio::test]
    async fn a_document_of_a_skipped_account_gets_no_other_account() {
        // the joint account is skipped, the Girokonto and the depot remain: the statement is not theirs
        let docs = vec![doc("Kontoauszug", "IBAN DE75 2004 1155 0765 4321 00")];
        let (mut w, _) = wrapped(false, Some(docs));
        let (out, _) = approved(&mut w, &[JOINT_IBAN]).await;
        assert_eq!(out.documents[0].account_ref, "");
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
        // one Girokonto, or one account at all: still no evidence in the document (#4112)
        let one: Vec<&RemoteAccount> = all
            .iter()
            .filter(|a| a.external_ref != JOINT_IBAN)
            .collect();
        let only = [one[0]];
        for accounts in [&one[..], &only[..]] {
            let mut again = vec![doc("Information", "Neue Bedingungen")];
            assign_documents(&mut again, accounts);
            assert_eq!(again[0].account_ref, "");
        }
    }

    #[test]
    fn the_blocks_of_a_clearing_iban_are_no_depot_number() {
        let depot = acc("depot", "", "011550100", AccountKind::Brokerage);
        let refs = [&depot];
        let text = "Verrechnungskonto IBAN DE43 2004 1155 0100 9876 00";
        assert!(assign_account("Wertpapierabrechnung Kauf", text, &refs).is_none());
        // a split depot number beside the IBAN still counts
        let named = format!("{text} Depotnr.: 0115501 00");
        assert!(assign_account("Wertpapierabrechnung Kauf", &named, &refs).is_some());
    }

    #[test]
    fn only_a_labelled_pair_of_digit_groups_is_one_number() {
        let depot = acc("depot", "", "123456789", AccountKind::Brokerage);
        let refs = [&depot];
        let named = |text: &str| !named_accounts(text, &refs).is_empty();
        assert!(named("IBAN AT61 1904 3002 3457 3201 Depot-Nr. 1234567 89"));
        assert!(named("Depotnummer: 1234567 89"));
        assert!(!named("Depotnr.: 9999999 00 Auftragsnummer 1234567 89"));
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
