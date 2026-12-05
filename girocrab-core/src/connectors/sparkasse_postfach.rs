//! Sparkasse e-Postfach on the Finanz Informatik "myif" platform: login forms,
//! a device trust cookie and PDF downloads from the electronic mailbox.
//!
//! The flow was captured end to end with a real Sparkasse Bremen account
//! (December 2026) and matches what MoneyMoney's bundled `Finanz
//! Informatik.lua` extension does:
//!
//! 1. `GET /de/home/onlinebanking/e_postfach.html` shows a two-step login:
//!    user name (Weiter), then PIN (Anmelden). Field names are per-session
//!    obfuscated tokens and are always parsed from the current response.
//! 2. The login form offers "Dieses Gerät speichern und künftig schneller
//!    anmelden". Checking it routes the login through `geraet-speichern.html`
//!    (`DEVICE_REGISTRATION`): one pushTAN approval sets a long-lived
//!    `DeviceID` cookie and marks `IF_SPKDE_CHECK` trusted. Logins on a
//!    trusted device go straight to `NBF_POSTBOX_INBOX` without a TAN.
//! 3. `Posteingang.html` lists the mailbox rows directly in the HTML: a
//!    `postbox-message-direct-download` link with the document title and a
//!    per-row checkbox (one shared `name`, the document token as `value`).
//! 4. Selecting checkboxes and posting the "Herunterladen" button redirects
//!    to `sammeldownload.html` (`NBF_POSTBOX_MULTIDOWNLOAD`): submit "Senden",
//!    then "Speichern" on the `multipart/form-data` form, then follow the
//!    redirect to `/services/download.service/…/*.ZIP` (or a direct `.PDF`).
//!
//! Documents without "zu Konto …" in the title (terms, product notices) are
//! stored without an account. Downloaded ids and the trust cookies live in
//! the connector state, so repeated syncs stay silent and fetch only new
//! documents.
//!
//! Rules that carry over from the other portal connectors: money is `i64`
//! cents, secrets are never logged, `external_id` stays empty when the bank
//! offers no stable id (the vault derives a content id), and every request
//! goes only to the bank's own host.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use regex::Regex;
use reqwest::cookie::{CookieStore, Jar};
use serde::Deserialize;
use serde_json::json;

use super::html::{self, FORM, INPUT, LINK};
use super::{
    BankConnector, BodyError, Challenge, ChallengeKind, ChallengeResponse, ConnectContext,
    FetchResult, KnownDocuments, MAX_DOC_BYTES, MAX_TEXT_BYTES, Phase, RemoteAccount,
    broker_documents, client_builder, read_body_checked,
};
use crate::{
    documents::{RemoteDocument, account_document_type},
    error::{CoreError, CoreResult},
    i18n::{tr, trf},
    models::AccountKind,
    secret::SecretJson,
};

/// `spk:<blz>:<host>` connector key parts.
pub(crate) fn spk_target(key: &str) -> Option<(&str, &str)> {
    crate::models::ConnectorKind::spk_target(key)
}

/// Hosts this connector may talk to: Sparkasse portals on the FI platform.
/// DNS characters only, on a `.de` domain that names a Sparkasse, so a stored
/// or preset key cannot point the login at an arbitrary server.
fn valid_host(host: &str) -> bool {
    static HOST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(www\.)?([a-z0-9-]*sparkasse[a-z0-9-]*|s-[a-z0-9-]+)\.de$").unwrap()
    });
    host.len() <= 253 && HOST.is_match(host)
}

// ------------------------------------------------------------------ connector

pub struct SparkassePostfachConnector {
    blz: String,
    host: String,
    portal: Box<dyn Portal>,
    /// `sp:ac` action token of the SCA page the poll belongs to.
    sca_action: String,
    /// Form fields of the pending SCA page (submitted after approval).
    sca_form: Option<SpkForm>,
    /// Cookies/doc ids learned this session; persisted via [`FetchResult::state`].
    state: SpkState,
    logged_in: bool,
}

impl SparkassePostfachConnector {
    pub fn for_key(key: &str) -> Self {
        let (blz, host) = spk_target(key).unwrap_or(("29050101", "www.sparkasse-bremen.de"));
        Self::new(blz, host)
    }

    pub fn new(blz: &str, host: &str) -> Self {
        Self {
            blz: blz.to_string(),
            host: host.to_string(),
            portal: Box::new(HttpPortal::new(host)),
            sca_action: String::new(),
            sca_form: None,
            state: SpkState::default(),
            logged_in: false,
        }
    }

    #[cfg(test)]
    fn with_portal(blz: &str, host: &str, portal: Box<dyn Portal>) -> Self {
        let mut c = Self::new(blz, host);
        c.portal = portal;
        c
    }

    /// Login + document dialogue on `portal`, split from HTTP so a mock can
    /// replay captured pages in tests.
    async fn login(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        self.portal
            .seed_cookies(&SpkState::trust(&self.state.cookies));
        let mut page = self.followed(self.portal.get(ENTRY).await?).await?;
        // A warm session lands on the inbox or on a parked workflow page
        // (settings, a half-finished download). The latter is exited via
        // the portal's process-abort URL, then the postbox opens again.
        if page.wfid() != "NBF_POSTBOX_INBOX"
            && page.logged_in()
            && login_form(&page.body).is_none_or(|f| f.kind == FormKind::Other)
        {
            self.followed(self.portal.get(ABORT).await?).await?;
            page = self.followed(self.portal.get(ENTRY).await?).await?;
        }
        if page.wfid() == "NBF_POSTBOX_INBOX" {
            self.logged_in = true;
            return Ok(Phase::Ready);
        }
        let mut form = login_form(&page.body)
            .filter(|f| f.kind != FormKind::Other)
            .ok_or_else(|| CoreError::protocol(tr("Login-Formular der Bank nicht gefunden")))?;
        // Step 1: user name (the labelled text box; myif pre-fills "-").
        form.set_login_name(ctx.login_name.trim());
        form.click_submit();
        let page = self
            .followed(self.portal.post(&form.action, &form.fields).await?)
            .await?;
        let mut form = login_form(&page.body)
            .ok_or_else(|| CoreError::protocol(tr("PIN-Schritt des Logins nicht gefunden")))?;
        if form.kind != FormKind::Pin {
            return Err(CoreError::Authentication {
                message: tr("Der Anmeldename wurde nicht akzeptiert.").into(),
            });
        }
        form.set_password(ctx.secret.expose());
        // Register this device when none is known yet: one pushTAN at setup,
        // then silent logins (what MoneyMoney relies on as well).
        if self.state.device_id().is_none() {
            form.check_trust_box();
        }
        form.click_submit();
        let page = self.portal.post(&form.action, &form.fields).await?;
        self.after_login(page).await
    }

    /// The portal answers posts with a 302 more often than not: fetch the
    /// target before looking at the page's workflow marker.
    async fn followed(&self, mut page: Page) -> CoreResult<Page> {
        while let Some(loc) = page.location.take() {
            page = self.portal.get(&loc).await?;
        }
        Ok(page)
    }

    /// Where the workflow stands after a login or form submit. Device
    /// registration steps are confirmed in place (each may send the one-time
    /// pushTAN); SCA legitimation ends the loop as a challenge.
    async fn after_login(&mut self, mut page: Page) -> CoreResult<Phase> {
        loop {
            page = self.followed(page).await?;
            match page.wfid() {
                "NBF_POSTBOX_INBOX" => {
                    self.logged_in = true;
                    return Ok(Phase::Ready);
                }
                "DEVICE_REGISTRATION" => {
                    // Confirming the registration form sends the one-time pushTAN.
                    page = self
                        .portal
                        .post(&page.form_action()?, &page.form_fields(true))
                        .await?;
                }
                "SCA_LEGITIMATION" => {
                    self.sca_action = page.sp_ac();
                    self.sca_form = Some(login_form(&page.body).ok_or_else(|| {
                        CoreError::protocol(tr("Legitimations-Formular nicht gefunden"))
                    })?);
                    return Ok(Phase::Challenge(push_tan_challenge()));
                }
                _ => {
                    if login_form(&page.body).is_some_and(|f| f.kind == FormKind::Pin) {
                        return Err(CoreError::Authentication {
                            message: tr("PIN wurde nicht akzeptiert.").into(),
                        });
                    }
                    return Err(CoreError::protocol(trf(
                        "Unbekannter Anmeldeschritt der Bank ({0}).",
                        &[&page.wfid()],
                    )));
                }
            }
        }
    }

    /// Poll the decoupled pushTAN status; on approval submit the SCA form.
    async fn poll_sca(&mut self) -> CoreResult<Phase> {
        let status = self.portal.sca_status(&self.sca_action).await?;
        if !status {
            return Ok(Phase::Pending(push_tan_challenge()));
        }
        let Some(form) = self.sca_form.take() else {
            return Err(CoreError::protocol(tr(
                "Legitimations-Formular nicht gefunden",
            )));
        };
        let page = self.portal.post(&form.action, &form.fields).await?;
        self.after_login(page).await
    }

    /// Mailbox rows not yet known, grouped by account number for one
    /// Sammeldownload per account.
    async fn fetch_documents(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let mut out = FetchResult::default();
        let mut page = self.followed(self.portal.get(INBOX).await?).await?;
        if page.wfid() != "NBF_POSTBOX_INBOX" && page.logged_in() {
            // Session lives but the workflow is parked elsewhere: cancel it
            // and open the postbox again.
            self.followed(self.portal.get(ABORT).await?).await?;
            page = self.followed(self.portal.get(INBOX).await?).await?;
        }
        if page.wfid() != "NBF_POSTBOX_INBOX" {
            if login_form(&page.body).is_some_and(|f| f.kind != FormKind::Other) {
                return Err(CoreError::Authentication {
                    message: tr("Sitzung abgelaufen – bitte den Zugang erneut abrufen.").into(),
                });
            }
            return Err(CoreError::protocol(trf(
                "Posteingang nicht erreichbar (Schritt {0}).",
                &[&page.wfid()],
            )));
        }
        let mut docs = Vec::new();
        let mut account_numbers = Vec::<String>::new();
        let mut seen = std::collections::HashSet::new();
        // Mailbox pages: the next page is a button named like its number.
        for _ in 0..MAX_PAGES {
            let (rows, next) = inbox_rows(&page.body);
            let mut fresh = 0;
            for r in rows {
                if let Some(n) = &r.account_number
                    && !account_numbers.contains(n)
                {
                    account_numbers.push(n.clone());
                }
                if seen.insert(r.id.clone()) {
                    fresh += 1;
                }
                docs.push(r);
            }
            // Past the last page the server repeats it — stop then, or the
            // ">>" button would loop the same rows forever.
            if fresh == 0 {
                break;
            }
            let Some(btn) = next else { break };
            page = self
                .followed(self.portal.post(&btn.0, &btn.1).await?)
                .await?;
        }
        for nr in &account_numbers {
            out.accounts.push(RemoteAccount {
                external_ref: iban_de(&self.blz, nr),
                name: trf("Sparkassen-Konto {0}", &[&mask(nr)]),
                owner: ctx.login_name.trim().to_string(),
                iban: iban_de(&self.blz, nr),
                account_number: nr.clone(),
                currency: "EUR".into(),
                kind: AccountKind::Checking,
                balance_cents: 0,
                balance_date: super::today(),
            });
        }
        out.balances_unknown = out
            .accounts
            .iter()
            .map(|a| a.external_ref.clone())
            .collect();
        out.accounts_complete = true;

        let mut known = KnownDocuments::from_state(&ctx.state);
        let wanted: Vec<&InboxRow> = docs
            .iter()
            .filter(|r| !known.contains(&r.id))
            .filter(|r| self.doc_wanted(ctx, r))
            .collect();
        // One Sammeldownload for everything wanted: after a download the
        // workflow leaves the inbox and its form tokens rotate, so a second
        // batch on the same page would replay the first.
        if !wanted.is_empty() {
            match self.download_batch(&page, &wanted).await {
                Ok(remote) => {
                    for (doc, row_id) in remote {
                        if let Some(id) = row_id {
                            known.insert(id);
                        }
                        out.documents.push(doc);
                    }
                    // Rows whose files match no name stay unmatchable —
                    // mark every asked row as seen or every sync would
                    // re-download them.
                    for row in &wanted {
                        known.insert(row.id.clone());
                    }
                }
                Err(e) => {
                    out.documents_incomplete = true;
                    out.warnings.push(trf(
                        "Postfach-Dokumente konnten nicht geladen werden: {0}",
                        &[&e.to_string()],
                    ));
                }
            }
        }
        out.postbox_fetched = true;
        self.state.cookies = SpkState::trust(&self.portal.cookies());
        out.state = self.state.to_json(&known).ok().or(out.state);
        Ok(out)
    }

    /// Whether this sync wants `row`: explicit statement fetch of one account,
    /// due accounts of the automatic fetch, or everything while documents are
    /// simply on.
    fn doc_wanted(&self, ctx: &ConnectContext, row: &InboxRow) -> bool {
        match &ctx.documents {
            super::Documents::Off => false,
            crate::connectors::types::Documents::StatementsOnly(r) => row
                .account_number
                .as_ref()
                .is_some_and(|n| iban_de(&self.blz, n) == *r || *n == *r),
            super::Documents::On { statements, .. } => {
                row.account_number.as_ref().is_none_or(|n| {
                    let iban = iban_de(&self.blz, n);
                    statements.iter().any(|r| r == &iban || r == n)
                })
            }
        }
    }

    /// One Sammeldownload pass: post the selected checkboxes, walk the
    /// Senden/Speichern steps and fetch the ZIP (or PDF) it yields. Returned
    /// documents line up with `rows` in order: the bank puts the selected
    /// files into one archive.
    async fn download_batch(
        &mut self,
        inbox: &Page,
        rows: &[&InboxRow],
    ) -> CoreResult<Vec<(RemoteDocument, Option<String>)>> {
        let mut fields = inbox.inbox_form_fields();
        for row in rows {
            fields.push((row.checkbox_name.clone(), row.checkbox_value.clone()));
        }
        fields.push(inbox.download_button()?);
        let page = self.portal.post(&inbox.inbox_action()?, &fields).await?;
        let page = self.portal.get(&page.location()?).await?;
        // sammeldownload.html: submit "Senden" on the workflow form (the page
        // also carries a logout form without sp:ac – matching it would end
        // the session).
        let action = sammel_form_action(&page.body)?;
        let senden = submit_fields(&page.body, &action, "Senden")?;
        let page = self.portal.post(&action, &senden).await?;
        let page = self.portal.get(&page.location()?).await?;
        let (action, speichern) = multipart_form(&page.body, "Speichern")?;
        let page = self.portal.post_multipart(&action, &speichern).await?;
        let (mime, bytes) = self.portal.download(&page.location()?).await?;
        zip_or_pdf(&self.blz, &mime, &bytes, rows)
    }
}

#[async_trait]
impl BankConnector for SparkassePostfachConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        if ctx.login_name.trim().is_empty() || ctx.secret.expose().is_empty() {
            return Err(CoreError::Authentication {
                message: tr("Anmeldename und PIN werden benötigt.").into(),
            });
        }
        if !valid_host(&self.host) {
            return Err(CoreError::protocol(tr("Kein Sparkassen-Portal-Host")));
        }
        self.state = SpkState::from(&ctx.state);
        self.login(ctx).await
    }

    async fn respond(
        &mut self,
        _ctx: &ConnectContext,
        response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        match response {
            ChallengeResponse::Poll => self.poll_sca().await,
            _ => Err(CoreError::InvalidInput {
                message: tr("Diese Freigabe erwartet keinen Code.").into(),
            }),
        }
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        if !self.logged_in {
            return Err(CoreError::protocol(tr("Nicht angemeldet")));
        }
        self.fetch_documents(ctx).await
    }

    fn state_after_failed_fetch(&self) -> Option<SecretJson> {
        // Fresh trust cookies must survive a failed fetch, otherwise every
        // sync asks for a new pushTAN.
        SecretJson::encode(&json!({ "cookies": SpkState::trust(&self.state.cookies) })).ok()
    }

    async fn finish(&mut self, _ctx: &ConnectContext) {
        // The portal session expires on its own within ~30 minutes; the
        // trust cookies in `state` are what matters across syncs.
    }
}

fn push_tan_challenge() -> Challenge {
    Challenge {
        kind: ChallengeKind::DecoupledPush,
        title: tr("Freigabe erforderlich").into(),
        message: tr("Bitte bestätigen Sie die Anmeldung in der pushTAN-App der Sparkasse.").into(),
        method_name: "pushTAN".into(),
        redirect_url: None,
        image: None,
        expires_in_seconds: Some(180),
        poll_interval_seconds: 2,
    }
}

const MAX_PAGES: usize = 10;
const ENTRY: &str = "/de/home/onlinebanking/e_postfach.html";
const INBOX: &str = "/de/home/onlinebanking/e_postfach/Posteingang.html";
/// "Vorgang abbrechen": leaves a parked workflow and lands on the
/// Finanzübersicht, from where the postbox opens fresh.
const ABORT: &str = "/de/home/onlinebanking/finanzuebersicht.html?n=true&stref=close";
const RESTAPI: &str = "/if/restapi/process";

fn mask(number: &str) -> String {
    number
        .get(number.len().saturating_sub(4)..)
        .unwrap_or(number)
        .to_string()
}

// ------------------------------------------------------------------ state

/// Cookies worth keeping (trust cookies live a year; the session ones just
/// get refreshed). Downloaded ids come from [`KnownDocuments`].
#[derive(Default)]
struct SpkState {
    cookies: Vec<(String, String)>,
}

impl SpkState {
    fn from(state: &SecretJson) -> Self {
        #[derive(Deserialize)]
        struct Stored {
            #[serde(default)]
            cookies: Vec<(String, String)>,
        }
        Self {
            cookies: state
                .decode::<Stored>()
                .map(|s| s.cookies)
                .unwrap_or_default(),
        }
    }

    fn device_id(&self) -> Option<&str> {
        self.cookies
            .iter()
            .find(|(n, _)| n == "DeviceID")
            .map(|(_, v)| v.as_str())
    }

    /// Cookies worth keeping across syncs: the device trust pair only.
    /// Session cookies (JSESSIONID, SESSION, TS*, IFCLONE …) must not be
    /// persisted or seeded — a re-used session can serve a stale mailbox
    /// view (observed: restored documents invisible until a fresh login).
    fn trust(cookies: &[(String, String)]) -> Vec<(String, String)> {
        cookies
            .iter()
            .filter(|(n, _)| n == "DeviceID" || n.starts_with("IF_SPKDE"))
            .cloned()
            .collect()
    }

    /// `{"cookies": …, "documents": …}` – the `documents` key is what
    /// [`KnownDocuments::from_state`] reads back next sync.
    fn to_json(&self, known: &KnownDocuments) -> serde_json::Result<SecretJson> {
        let mut v = json!({ "cookies": self.cookies });
        if let Some(docs) = known.to_state() {
            docs.with_value(|dv| {
                if let Some(ids) = dv.get("documents").cloned() {
                    v["documents"] = ids;
                }
            });
        }
        SecretJson::encode(&v)
    }
}

// ------------------------------------------------------------------ portal

/// One HTTP response as the connector logic needs it.
pub(crate) struct Page {
    /// `Location` of a 3xx answer.
    pub location: Option<String>,
    pub body: String,
}

impl Page {
    /// `data-wfid` of the workflow step this page shows, "" when unknown.
    fn wfid(&self) -> &str {
        wfid_of(&self.body)
    }

    /// Authenticated pages carry the `nav-logout` form; public ones do not.
    fn logged_in(&self) -> bool {
        self.body.contains("nav-logout")
    }

    /// The `sp:ac` token of the current step's form action.
    fn sp_ac(&self) -> String {
        sp_ac_of(&self.body)
    }

    /// Action of the step's form (must carry `?sp:ac=`; anything else is the
    /// logout form and posting it would end the session).
    fn form_action(&self) -> CoreResult<String> {
        sammel_form_action(&self.body)
    }

    /// Fields of the step's form; `with_submit` adds the submit button value.
    fn form_fields(&self, _with_submit: bool) -> Vec<(String, String)> {
        sammel_form_action(&self.body)
            .and_then(|a| submit_fields(&self.body, &a, ""))
            .unwrap_or_default()
    }

    fn location(&self) -> CoreResult<String> {
        self.location
            .clone()
            .ok_or_else(|| CoreError::protocol(tr("Bank lieferte keinen Redirect")))
    }

    /// Fields of the Posteingang inbox form (without the row checkboxes and
    /// without a button – the caller adds both).
    fn inbox_form_fields(&self) -> Vec<(String, String)> {
        inbox_form(&self.body).map(|f| f.fields).unwrap_or_default()
    }

    /// Action of the Posteingang inbox form.
    fn inbox_action(&self) -> CoreResult<String> {
        inbox_form(&self.body)
            .map(|f| f.action)
            .ok_or_else(|| CoreError::protocol(tr("Posteingang-Formular nicht gefunden")))
    }

    /// `name=value` of the "Herunterladen" bulk button. Never fall back to
    /// "the last submit" — the flyout also offers "Löschen" and a wrong
    /// click deletes the mailbox documents.
    fn download_button(&self) -> CoreResult<(String, String)> {
        inbox_form(&self.body)
            .and_then(|f| {
                f.submits
                    .iter()
                    .find(|(_, v)| v.contains("Herunterladen"))
                    .map(|(n, v)| (n.clone(), v.clone()))
            })
            .ok_or_else(|| CoreError::protocol(tr("Herunterladen-Schalter nicht gefunden")))
    }
}

/// The bank side of the connector, behind a trait for tests.
#[async_trait]
pub(crate) trait Portal: Send + Sync {
    /// GET `path` (portal-relative or absolute on the portal host).
    async fn get(&self, path: &str) -> CoreResult<Page>;
    /// POST a form body; redirects are NOT followed (the location comes back
    /// in `Page::location`) so credentials are never replayed.
    async fn post(&self, action: &str, fields: &[(String, String)]) -> CoreResult<Page>;
    /// POST `multipart/form-data` (the "Speichern" step insists on it; the
    /// core's reqwest has no multipart feature, so the body is hand-rolled).
    async fn post_multipart(&self, action: &str, fields: &[(String, String)]) -> CoreResult<Page>;
    /// pushTAN status of the current SCA step (`orderApproved`).
    async fn sca_status(&self, action: &str) -> CoreResult<bool>;
    /// GET a download.service URL: content type and bytes.
    async fn download(&self, url: &str) -> CoreResult<(String, Vec<u8>)>;
    /// Restore cookies persisted in the connector state.
    fn seed_cookies(&self, cookies: &[(String, String)]);
    /// Cookies to persist (trust cookies live up to a year).
    fn cookies(&self) -> Vec<(String, String)>;
}

struct HttpPortal {
    client: reqwest::Client,
    base: String,
    jar: Arc<Jar>,
}

impl HttpPortal {
    fn new(host: &str) -> Self {
        let jar = Arc::new(Jar::default());
        let client = client_builder(std::time::Duration::from_secs(60))
            .cookie_provider(jar.clone())
            // the myif portal serves its slim workflow pages only to browsers
            .user_agent(super::BROWSER_UA)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("reqwest client");
        Self {
            client,
            base: format!("https://{host}"),
            jar,
        }
    }

    fn url(&self, path: &str) -> CoreResult<String> {
        if path.starts_with('/') && !path.starts_with("//") {
            return Ok(format!("{}{}", self.base, path));
        }
        if path.starts_with(&self.base) {
            return Ok(path.to_string());
        }
        Err(CoreError::protocol(trf(
            "Bank verwies auf fremden Host: {0}",
            &[&path],
        )))
    }

    async fn page(&self, resp: reqwest::Response, binary: bool) -> CoreResult<Page> {
        let location = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let body = if binary {
            String::new()
        } else {
            let bytes = read_body_checked(resp, MAX_TEXT_BYTES)
                .await
                .map_err(|e| match e {
                    BodyError::TooLarge(e) | BodyError::Read(e) => e,
                })?;
            String::from_utf8_lossy(&bytes).into_owned()
        };
        Ok(Page { location, body })
    }
}

#[async_trait]
impl Portal for HttpPortal {
    async fn get(&self, path: &str) -> CoreResult<Page> {
        let url = self.url(path)?;
        let resp = self.client.get(&url).send().await?;
        self.page(resp, false).await
    }

    async fn post(&self, action: &str, fields: &[(String, String)]) -> CoreResult<Page> {
        let url = self.url(action)?;
        let resp = self.client.post(&url).form(fields).send().await?;
        self.page(resp, false).await
    }

    async fn post_multipart(&self, action: &str, fields: &[(String, String)]) -> CoreResult<Page> {
        let url = self.url(action)?;
        let boundary = "----GiroCrabSpkBoundary7f3a2c";
        let mut body = Vec::new();
        for (k, v) in fields {
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n"
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        let resp = self
            .client
            .post(&url)
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body)
            .send()
            .await?;
        self.page(resp, false).await
    }

    async fn sca_status(&self, action: &str) -> CoreResult<bool> {
        let body = json!({
            "apiVersion": "1.0",
            "process": {
                "processModule": "ifaemsignature",
                "processName": "pushTanDecoupledStatus",
                "processMethod": "",
                "processInput": {
                    "processParameter": [{ "name": "action", "value": action }]
                }
            }
        });
        let url = format!("{}{}", self.base, RESTAPI);
        let resp = self
            .client
            .post(&url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await?;
        let bytes = read_body_checked(resp, MAX_TEXT_BYTES)
            .await
            .map_err(|e| match e {
                BodyError::TooLarge(e) | BodyError::Read(e) => e,
            })?;
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        Ok(v.pointer("/processResultData/orderApproved")
            .and_then(|v| v.as_bool())
            .unwrap_or(false))
    }

    async fn download(&self, url: &str) -> CoreResult<(String, Vec<u8>)> {
        let url = self.url(url)?;
        let resp = self.client.get(&url).send().await?;
        let mime = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let bytes = read_body_checked(resp, MAX_DOC_BYTES)
            .await
            .map_err(|e| match e {
                BodyError::TooLarge(e) | BodyError::Read(e) => e,
            })?;
        Ok((mime, bytes))
    }

    fn seed_cookies(&self, cookies: &[(String, String)]) {
        let url = self.base.parse().unwrap();
        for (name, value) in cookies {
            self.jar.add_cookie_str(&format!("{name}={value}"), &url);
        }
    }

    fn cookies(&self) -> Vec<(String, String)> {
        let url = self.base.parse().unwrap();
        let Some(header) = self.jar.cookies(&url) else {
            return Vec::new();
        };
        header
            .to_str()
            .unwrap_or("")
            .split(';')
            .filter_map(|kv| {
                let (n, v) = kv.trim().split_once('=')?;
                Some((n.to_string(), v.to_string()))
            })
            .collect()
    }
}

// ------------------------------------------------------------------ forms

/// What a login page form is for.
#[derive(PartialEq, Clone, Copy)]
enum FormKind {
    /// User name only.
    Name,
    /// PIN step (has a password field).
    Pin,
    /// Anything else (SCA form, registration …).
    Other,
}

/// A page form as the browser would submit it: inputs (checkboxes incl.),
/// the clicked submit appended as `name=value`.
#[derive(Clone)]
struct SpkForm {
    action: String,
    kind: FormKind,
    fields: Vec<(String, String)>,
    /// `(name, value)` of submit inputs/buttons.
    submits: Vec<(String, String)>,
    /// `(name, value)` of checkbox inputs, not yet in `fields`.
    checkboxes: Vec<(String, String)>,
    /// `(field index, label text)` of text inputs.
    text_fields: Vec<(usize, String)>,
    pin_index: Vec<usize>,
}

impl SpkForm {
    /// Fill the user-name box: the field labelled like one ("Anmeldename",
    /// "Legitimations-ID" …), else the first text input left empty or
    /// pre-filled with the "-" placeholder the myif portal ships.
    fn set_login_name(&mut self, value: &str) {
        let labeled = self
            .text_fields
            .iter()
            .find(|(_, l)| {
                let l = l.to_lowercase();
                l.contains("name") || l.contains("legitimation")
            })
            .map(|&(i, _)| i);
        if let Some(i) = labeled.or_else(|| {
            self.text_fields.iter().map(|&(i, _)| i).find(|&i| {
                let v = self.fields[i].1.trim();
                v.is_empty() || v == "-"
            })
        }) {
            self.fields[i].1 = value.to_string();
        }
    }

    fn set_password(&mut self, value: &str) {
        for &i in &self.pin_index {
            self.fields[i].1 = value.to_string();
        }
    }

    /// "Dieses Gerät speichern": the single checkbox of the PIN step.
    fn check_trust_box(&mut self) {
        for (n, v) in self.checkboxes.clone() {
            self.fields.push((n, v));
        }
    }

    /// Append the last submit as if clicked (the login buttons sit at the end).
    fn click_submit(&mut self) {
        if let Some((n, v)) = self.submits.last() {
            self.fields.push((n.clone(), v.clone()));
        }
    }
}

/// The form that carries the login: first prefer one with a password field,
/// else the first form on the page.
fn login_form(body: &str) -> Option<SpkForm> {
    let all: Vec<SpkForm> = FORM
        .captures_iter(body)
        .filter_map(|c| parse_form(&c[1], &c[2]))
        .collect();
    all.iter()
        .position(|f| f.kind == FormKind::Pin)
        .or((!all.is_empty()).then_some(0))
        .map(|i| all[i].clone())
}

fn parse_form(tag_attrs: &str, inner: &str) -> Option<SpkForm> {
    let a = html::attrs(tag_attrs);
    let action = html::attr(&a, "action")?.trim().to_string();
    if action.is_empty() {
        return None;
    }
    let mut f = SpkForm {
        action,
        kind: FormKind::Other,
        fields: Vec::new(),
        submits: Vec::new(),
        checkboxes: Vec::new(),
        text_fields: Vec::new(),
        pin_index: Vec::new(),
    };
    let mut text_ids: Vec<(usize, String)> = Vec::new();
    for input in INPUT.captures_iter(inner) {
        let a = html::attrs(&input[1]);
        let Some(name) = html::attr(&a, "name").filter(|n| !n.is_empty()) else {
            continue;
        };
        if html::attr(&a, "disabled").is_some() {
            continue;
        }
        let kind = html::attr(&a, "type")
            .unwrap_or("text")
            .to_ascii_lowercase();
        let value = html::attr(&a, "value").unwrap_or("").to_string();
        match kind.as_str() {
            "submit" | "image" => f.submits.push((name.to_string(), value)),
            "checkbox" => f.checkboxes.push((name.to_string(), value)),
            "password" => {
                f.pin_index.push(f.fields.len());
                f.fields.push((name.to_string(), value));
            }
            _ => {
                if kind == "text" {
                    text_ids.push((
                        f.fields.len(),
                        html::attr(&a, "id").unwrap_or("").to_string(),
                    ));
                }
                f.fields.push((name.to_string(), value));
            }
        }
    }
    // Buttons (`Weiter` / `Anmelden` / `Senden`) are <button type=submit>.
    static BUTTON: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<button\b([^>]*)>(.*?)</button>").unwrap());
    for b in BUTTON.captures_iter(inner) {
        let a = html::attrs(&b[1]);
        if html::attr(&a, "type").is_some_and(|t| t != "submit") {
            continue;
        }
        if let Some(name) = html::attr(&a, "name").filter(|n| !n.is_empty()) {
            // Buttons usually carry no `value`; the bank accepts the label
            // ("Herunterladen") which is also the safer match key.
            let value = html::attr(&a, "value")
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| html::text(&b[2]).trim().to_string());
            f.submits.push((name.to_string(), value));
        }
    }
    for (i, id) in text_ids {
        f.text_fields.push((i, input_label(inner, &id)));
    }
    f.kind = if f.pin_index.is_empty() {
        if f.text_fields.is_empty() {
            FormKind::Other
        } else {
            FormKind::Name
        }
    } else {
        FormKind::Pin
    };
    Some(f)
}

/// Text of the `<label for=id>` pointing at an input.
fn input_label(inner: &str, id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    Regex::new(&format!(
        r#"(?is)<label\b[^>]*for="{}"[^>]*>(.*?)</label>"#,
        regex::escape(id)
    ))
    .ok()
    .and_then(|re| re.captures(inner).map(|c| html::text(&c[1])))
    .unwrap_or_default()
}

// ------------------------------------------------------------------ inbox parsing

/// One mailbox row.
struct InboxRow {
    /// Stable id for dedup: title + document date.
    id: String,
    title: String,
    date: String,
    /// "84771740" out of "… zu Konto 84771740"; "" rows hold notices.
    account_number: Option<String>,
    checkbox_name: String,
    checkbox_value: String,
}

static ROW_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<tr\b[^>]*postbox-message-row[^>]*>(.*?)</tr>").unwrap());
static CHECKBOX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<input\b[^>]*type="checkbox"[^>]*name="([^"]+)"[^>]*value="([^"]*)""#)
        .unwrap()
});
static KONTO_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Konto\s+(\d{5,12})").unwrap());

/// `(rows, next page as (action, fields))` of one Posteingang page.
fn inbox_rows(body: &str) -> (Vec<InboxRow>, Option<(String, Vec<(String, String)>)>) {
    let mut rows = Vec::new();
    for m in ROW_RE.captures_iter(body) {
        let frag = &m[1];
        let mut title = String::new();
        for link in LINK.captures_iter(frag) {
            let a = html::attrs(&link[1]);
            if html::attr(&a, "class").is_some_and(|c| {
                c.split_whitespace()
                    .any(|c| c == "postbox-message" || c == "postbox-message-direct-download")
            }) {
                // The link text carries the full title ("Kundeninformation
                // <November 2026>"); the title attribute truncates it.
                title = {
                    let t = html::text(&link[2]);
                    if t.is_empty() {
                        html::attr(&a, "title").unwrap_or("").to_string()
                    } else {
                        t
                    }
                };
                break;
            }
        }
        if title.is_empty() {
            title = html::text(frag);
        }
        let Some(cb) = CHECKBOX_RE.captures(frag) else {
            continue;
        };
        let date = crate::dates::find_de_date(&title)
            .or_else(|| crate::dates::find_de_date(&html::text(frag)))
            .map(crate::dates::iso)
            .unwrap_or_default();
        let account_number = KONTO_RE.captures(&title).map(|c| c[1].to_string());
        let title = title.trim().to_string();
        rows.push(InboxRow {
            id: format!("{title}|{date}"),
            title,
            date,
            account_number,
            checkbox_name: cb[1].to_string(),
            checkbox_value: cb[2].to_string(),
        });
    }
    let next = next_page_button(body).and_then(|btn| {
        inbox_form(body).map(|f| {
            let mut fields = f.fields;
            fields.push(btn);
            (f.action, fields)
        })
    });
    (rows, next)
}

/// `(name, value)` of the pager button leading forward: in `pagerbuttons`
/// the active page's submit is `disabled`, the first enabled submit after
/// it is the next page (or the ">>" block button on the last visible one).
fn next_page_button(body: &str) -> Option<(String, String)> {
    let start = body.find("pagerbuttons")?;
    let end = body[start..]
        .find("bterm")
        .map(|i| start + i)
        .unwrap_or(body.len());
    let mut past_active = false;
    for input in INPUT.captures_iter(&body[start..end]) {
        let a = html::attrs(&input[1]);
        if !html::attr(&a, "type").is_some_and(|t| t.eq_ignore_ascii_case("submit")) {
            continue;
        }
        if html::attr(&a, "disabled").is_some() {
            past_active = true;
            continue;
        }
        if past_active {
            return html::attr(&a, "name").map(|n| {
                (
                    n.to_string(),
                    html::attr(&a, "value").unwrap_or("").to_string(),
                )
            });
        }
    }
    None
}

/// The Posteingang form that carries the row checkboxes: the one containing
/// "Posteingang" in its action and the most checkboxes.
fn inbox_form(body: &str) -> Option<SpkForm> {
    FORM.captures_iter(body)
        .filter_map(|c| parse_form(&c[1], &c[2]))
        .filter(|f| f.action.contains("Posteingang"))
        .max_by_key(|f| f.checkboxes.len())
}

/// Alphanumeric lowercase key with umlauts expanded the way the bank
/// transliterates them in file names ("Geschaeftsbedingungen").
fn norm_key(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.to_lowercase().chars() {
        match c {
            'ä' => o.push_str("ae"),
            'ö' => o.push_str("oe"),
            'ü' => o.push_str("ue"),
            'ß' => o.push_str("ss"),
            c if c.is_alphanumeric() => o.push(c),
            _ => {}
        }
    }
    o
}

/// "Kontoauszug 11/2026" -> (11, 2026).
fn auszug_no(title: &str) -> Option<(u32, i32)> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)auszug\D+(\d{1,2})/(\d{4})").unwrap());
    let c = RE.captures(title)?;
    Some((c[1].parse().ok()?, c[2].parse().ok()?))
}

/// "…auszug20260011" -> (2026, 11).
fn auszug_file(norm: &str) -> Option<(i32, u32)> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"auszug(\d{4})\d{2}(\d{2})").unwrap());
    let c = RE.captures(norm)?;
    Some((c[1].parse().ok()?, c[2].parse().ok()?))
}

/// (year, month) a file name carries: "november2026" (month name) or the
/// "auszug" pattern above.
fn file_month_year(norm: &str) -> Option<(i32, u32)> {
    const MONTHS: [&str; 12] = [
        "januar",
        "februar",
        "maerz",
        "april",
        "mai",
        "juni",
        "juli",
        "august",
        "september",
        "oktober",
        "november",
        "dezember",
    ];
    for (i, m) in MONTHS.iter().enumerate() {
        if let Some(pos) = norm.find(m)
            && let Some(y) = norm[pos + m.len()..].get(..4).and_then(|y| y.parse().ok())
            && (2000..2100).contains(&y)
        {
            return Some((y, i as u32 + 1));
        }
    }
    auszug_file(norm)
}

/// "…konto0084771740…" -> the account number without leading zeros.
fn file_account(blz: &str, stem: &str) -> Option<String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)konto\D*(\d{6,12})").unwrap());
    let n = RE.captures(stem)?[1].trim_start_matches('0').to_string();
    (!n.is_empty()).then(|| iban_de(blz, &n))
}

/// How strongly an archive file name points at a mailbox row.
fn match_score(row: &InboxRow, stem: &str) -> u32 {
    let file = norm_key(stem);
    let title = norm_key(&row.title);
    let mut score = 0;
    if row
        .account_number
        .as_deref()
        .is_some_and(|n| file.contains(n))
    {
        score += 4;
    }
    if !title.is_empty() {
        if file == title {
            score += 3;
        } else if file.contains(&title) || title.contains(&file) {
            score += 2;
        }
    }
    if let Some((an, ay)) = auszug_no(&row.title)
        && let Some((fy, fno)) = auszug_file(&file)
        && an == fno
        && ay == fy
    {
        score += 5;
    }
    if let Some((fy, fm)) = file_month_year(&file)
        && let (Some(ry), Some(rm)) = (
            row.date.get(..4).and_then(|y| y.parse::<i32>().ok()),
            row.date.get(5..7).and_then(|m| m.parse::<u32>().ok()),
        )
    {
        // statement issued in the month before it landed in the box
        score += match (ry * 12 + rm as i32) - (fy * 12 + fm as i32) {
            0 => 3,
            1 => 2,
            _ => 0,
        };
    }
    score
}

// ------------------------------------------------------------------ workflow steps

/// `data-wfid` of the page's workflow marker.
fn wfid_of(body: &str) -> &str {
    static W: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"data-wfid="([A-Z0-9_]+)""#).unwrap());
    W.captures(body)
        .map(|c| c.get(1).unwrap().as_str())
        .unwrap_or("")
}

/// The `sp:ac=…` token of the current step's form action.
fn sp_ac_of(body: &str) -> String {
    static AC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"sp:ac=([^&"']+)"#).unwrap());
    AC.captures(body)
        .map(|c| c[1].to_string())
        .unwrap_or_default()
}

/// Action of the workflow's real form: any form action carrying `?sp:ac=`
/// (the page's logout form does not).
fn sammel_form_action(body: &str) -> CoreResult<String> {
    FORM.captures_iter(body)
        .find_map(|c| {
            let a = html::attrs(&c[1]);
            html::attr(&a, "action")
                .filter(|a| a.contains("?sp:ac="))
                .map(str::to_string)
        })
        .ok_or_else(|| CoreError::protocol(tr("Workflow-Formular nicht gefunden")))
}

/// Fields of the form at `action` plus the submit whose value contains
/// `label` ("" = last submit).
fn submit_fields(body: &str, action: &str, label: &str) -> CoreResult<Vec<(String, String)>> {
    for c in FORM.captures_iter(body) {
        let a = html::attrs(&c[1]);
        if html::attr(&a, "action") != Some(action) {
            continue;
        }
        let Some(f) = parse_form(&c[1], &c[2]) else {
            continue;
        };
        let mut fields = f.fields;
        // the sammeldownload step lists the selected documents as checkboxes;
        // posting without them bounces back to the same step
        fields.extend(f.checkboxes);
        let submit = if label.is_empty() {
            f.submits.last()
        } else {
            f.submits.iter().find(|(_, v)| v.contains(label))
        };
        if let Some((n, v)) = submit {
            fields.push((n.clone(), v.clone()));
        }
        return Ok(fields);
    }
    Err(CoreError::protocol(tr("Workflow-Formular nicht gefunden")))
}

/// `(action, fields)` of the multipart step ("Dokumente speichern").
fn multipart_form(body: &str, label: &str) -> CoreResult<(String, Vec<(String, String)>)> {
    for c in FORM.captures_iter(body) {
        let a = html::attrs(&c[1]);
        if !html::attr(&a, "enctype").is_some_and(|e| e.contains("multipart")) {
            continue;
        }
        let action = html::attr(&a, "action")
            .filter(|a| a.contains("?sp:ac="))
            .map(str::to_string);
        if let Some(action) = action {
            let fields = submit_fields(body, &action, label)?;
            return Ok((action.to_string(), fields));
        }
    }
    Err(CoreError::protocol(tr("Speichern-Formular nicht gefunden")))
}

// ------------------------------------------------------------------ download

/// ZIP → its PDF entries, or a single PDF as is. One `RemoteDocument` per
/// `rows` entry, in order: the archive holds exactly the selected files.
fn zip_or_pdf(
    blz: &str,
    mime: &str,
    bytes: &[u8],
    rows: &[&InboxRow],
) -> CoreResult<Vec<(RemoteDocument, Option<String>)>> {
    let files: Vec<(String, Vec<u8>)> = if broker_documents::is_pdf(bytes) {
        vec![(
            file_name(rows).unwrap_or_else(|| "dokument.pdf".into()),
            bytes.to_vec(),
        )]
    } else if bytes.starts_with(b"PK\x03\x04") || mime.contains("zip") {
        unzip(bytes)?
    } else {
        return Err(CoreError::protocol(trf(
            "Bank lieferte kein Dokument ({0} Bytes, Typ {1})",
            &[&bytes.len(), &mime],
        )));
    };
    // The archive's entry order is arbitrary: pair each file with the
    // mailbox row its name points at (account digits, statement number,
    // month, title) instead of relying on positions.
    let mut remaining: Vec<&InboxRow> = rows.to_vec();
    let mut out = Vec::new();
    for (name, data) in files {
        broker_documents::validate_pdf(&data)?;
        let stem = name
            .rsplit('/')
            .next()
            .unwrap_or(&name)
            .strip_suffix(".pdf")
            .unwrap_or(&name)
            .to_string();
        let best = remaining
            .iter()
            .enumerate()
            .map(|(i, r)| (i, match_score(r, &stem)))
            .filter(|&(_, s)| s >= 3)
            .max_by_key(|&(_, s)| s);
        let (title, date, account_ref, id) = match best {
            Some((i, _)) => {
                let r = remaining.remove(i);
                (
                    r.title.clone(),
                    r.date.clone(),
                    r.account_number
                        .as_deref()
                        .map(|n| iban_de(blz, n))
                        .unwrap_or_default(),
                    Some(r.id.clone()),
                )
            }
            None => {
                // Bundle rows ("Ihre Unterlagen zur Kontoeröffnung …")
                // unpack to several files named "<row title> <doc name>":
                // the file merely prefixed by the row title adopts the
                // row's date and account but keeps its own name.
                let file = norm_key(&stem);
                let weak = remaining
                    .iter()
                    .filter(|r| {
                        let t = norm_key(&r.title);
                        t.len() >= 8 && (file.starts_with(&t) || t.starts_with(&*file))
                    })
                    .max_by_key(|r| norm_key(&r.title).len());
                let (date, account_ref) = weak
                    .map(|r| {
                        (
                            r.date.clone(),
                            r.account_number
                                .as_deref()
                                .map(|n| iban_de(blz, n))
                                .unwrap_or_default(),
                        )
                    })
                    .unwrap_or_else(|| {
                        (
                            file_month_year(&file)
                                .map(|(y, m)| format!("{y:04}-{m:02}-01"))
                                .unwrap_or_default(),
                            file_account(blz, &stem).unwrap_or_default(),
                        )
                    });
                (stem.replace('_', " "), date, account_ref, None)
            }
        };
        out.push((
            RemoteDocument {
                account_ref,
                booking_external_id: None,
                doc_type: account_document_type(&title).into(),
                title,
                mime_type: "application/pdf".into(),
                file_name: name.clone(),
                bytes: data.clone(),
                source_url: broker_documents::content_source_url("spk-postfach", "", &data),
                date,
            },
            id,
        ));
    }
    Ok(out)
}

fn file_name(rows: &[&InboxRow]) -> Option<String> {
    rows.first()
        .map(|r| format!("{}.pdf", r.title.replace(' ', "_")))
}

// ------------------------------------------------------------------ ZIP

/// Minimal ZIP reader: central directory entries → file name + bytes
/// (deflate via miniz_oxide). Enough for the bank's Sammeldownload archive.
fn unzip(zip: &[u8]) -> CoreResult<Vec<(String, Vec<u8>)>> {
    // End of central directory: last "\x50\x4b\x05\x06" in the tail.
    let tail = &zip[zip.len().saturating_sub(65_557)..];
    let eocd = tail
        .windows(22)
        .rposition(|w| w[..4] == *b"PK\x05\x06")
        .map(|i| zip.len() - tail.len() + i)
        .ok_or_else(|| CoreError::protocol("ZIP: Endeverzeichnis fehlt"))?;
    let count = u16::from_le_bytes([zip[eocd + 10], zip[eocd + 11]]) as usize;
    let mut pos = u32::from_le_bytes(zip[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    let mut out = Vec::new();
    for _ in 0..count {
        if zip.get(pos..pos + 4) != Some(b"PK\x01\x02") {
            return Err(CoreError::protocol("ZIP: Zentralverzeichnis defekt"));
        }
        let method = u16::from_le_bytes(zip[pos + 10..pos + 12].try_into().unwrap());
        let size = u32::from_le_bytes(zip[pos + 20..pos + 24].try_into().unwrap()) as usize;
        let nlen = u16::from_le_bytes(zip[pos + 28..pos + 30].try_into().unwrap()) as usize;
        let xlen = u16::from_le_bytes(zip[pos + 30..pos + 32].try_into().unwrap()) as usize;
        let clen = u16::from_le_bytes(zip[pos + 32..pos + 34].try_into().unwrap()) as usize;
        let name = String::from_utf8_lossy(&zip[pos + 46..pos + 46 + nlen]).into_owned();
        let off = u32::from_le_bytes(zip[pos + 42..pos + 46].try_into().unwrap()) as usize;
        // Local header: name/extra lengths differ from the directory entry.
        if zip.get(off..off + 4) != Some(b"PK\x03\x04") {
            return Err(CoreError::protocol("ZIP: Dateieintrag defekt"));
        }
        let lnlen = u16::from_le_bytes(zip[off + 26..off + 28].try_into().unwrap()) as usize;
        let lxlen = u16::from_le_bytes(zip[off + 28..off + 30].try_into().unwrap()) as usize;
        let start = off + 30 + lnlen + lxlen;
        let data = &zip[start..start + size];
        let bytes = match method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec(data)
                .map_err(|_| CoreError::protocol("ZIP: Deflate fehlgeschlagen"))?,
            m => {
                return Err(CoreError::protocol(format!(
                    "ZIP: Methode {m} nicht unterstützt"
                )));
            }
        };
        out.push((name, bytes));
        pos += 46 + nlen + xlen + clen;
    }
    Ok(out)
}

// ------------------------------------------------------------------ IBAN

/// German IBAN of a Sparkasse account number (BLZ + 10-digit padded number,
/// ISO 13616 check digits).
pub(crate) fn iban_de(blz: &str, konto: &str) -> String {
    let konto = format!(
        "{:0>10}",
        konto
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect::<String>()
    );
    let bban = format!("{blz}{konto}");
    // mod-97 of "BBAN + 'DE00'" (DE = 13 14): digit-wise accumulation keeps
    // it in u32 no matter the length.
    let mut rem = 0u32;
    for ch in format!("{bban}131400").bytes() {
        rem = (rem * 10 + (ch - b'0') as u32) % 97;
    }
    format!("DE{:02}{}", 98 - rem, bban)
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iban_check_digits() {
        // DE + check + BLZ + konto: example verified against the standard
        // mod-97 rule (DE44 5001 0517 5407 3249 31 is a public sample).
        assert_eq!(iban_de("50010517", "5407324931"), "DE44500105175407324931");
        assert_eq!(iban_de("29050101", "84771740"), "DE05290501010084771740");
    }

    #[test]
    fn spk_key_roundtrip() {
        assert_eq!(
            spk_target("spk:29050101:www.sparkasse-bremen.de"),
            Some(("29050101", "www.sparkasse-bremen.de"))
        );
        assert_eq!(spk_target("fints:29050101"), None);
        assert_eq!(
            crate::models::ConnectorKind::from_str("spk:29050101:www.sparkasse-bremen.de"),
            Some(crate::models::ConnectorKind::SparkassePostfach)
        );
    }

    #[test]
    fn host_validation() {
        assert!(valid_host("www.sparkasse-bremen.de"));
        assert!(valid_host("www.berliner-sparkasse.de"));
        assert!(!valid_host("evil.com"));
        assert!(!valid_host("www.sparkasse-bremen.de.evil.com"));
    }

    #[test]
    fn unzip_extracts_stored_and_deflated() {
        // Build a tiny zip with one stored and one deflated entry.
        fn local(name: &str, data: &[u8], method: u16, comp: &[u8]) -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(b"PK\x03\x04");
            v.extend_from_slice(&20u16.to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes());
            v.extend_from_slice(&method.to_le_bytes());
            v.extend_from_slice(&[0; 8]); // time/date/crc
            v.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
            v.extend_from_slice(&(name.len() as u16).to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes());
            v.extend_from_slice(name.as_bytes());
            v.extend_from_slice(comp);
            v
        }
        let raw = b"hello";
        let comp = miniz_oxide::deflate::compress_to_vec(raw, 6);
        let mut zip = local("a.txt", raw, 0, raw);
        let off2 = zip.len() as u32;
        zip.extend(local("b.txt", raw, 8, &comp));
        let cd = zip.len();
        for (name, method, comp, off) in [
            ("a.txt", 0u16, raw.to_vec(), 0u32),
            ("b.txt", 8u16, comp.clone(), off2),
        ] {
            zip.extend_from_slice(b"PK\x01\x02");
            zip.extend_from_slice(&20u16.to_le_bytes());
            zip.extend_from_slice(&20u16.to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(&method.to_le_bytes());
            zip.extend_from_slice(&[0; 8]);
            zip.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&[0; 8]); // extra/comment/disk/int attr
            zip.extend_from_slice(&0u32.to_le_bytes()); // ext attr
            zip.extend_from_slice(&off.to_le_bytes());
            zip.extend_from_slice(name.as_bytes());
        }
        zip.extend_from_slice(b"PK\x05\x06");
        zip.extend_from_slice(&[0; 4]);
        zip.extend_from_slice(&2u16.to_le_bytes());
        zip.extend_from_slice(&2u16.to_le_bytes());
        zip.extend_from_slice(&((zip.len() - cd) as u32).to_le_bytes());
        zip.extend_from_slice(&(cd as u32).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        let files = unzip(&zip).unwrap();
        assert_eq!(
            files,
            vec![
                ("a.txt".to_string(), b"hello".to_vec()),
                ("b.txt".to_string(), b"hello".to_vec())
            ]
        );
    }

    #[test]
    fn inbox_rows_find_docs() {
        let body = r##"<tr class="tablerowodd postbox-message-row"><td>
            <input type="checkbox" name="cb" value="tok1">
            <a class="postbox-message postbox-message-direct-download" href="Posteingang.html?sp:ac=x" title="Kontoauszug 11/2026 vom 01.12.2026 zu Konto 84771740">Kontoauszug 11/2026 vom 01.12.2026 zu Konto 84771740</a>
            </td></tr>"##;
        let (rows, _) = inbox_rows(body);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].account_number.as_deref(), Some("84771740"));
        assert_eq!(rows[0].date, "2026-12-01");
        assert_eq!(rows[0].checkbox_value, "tok1");
    }

    #[test]
    fn pager_offers_the_page_after_the_active_one() {
        let body = r##"<form action="Posteingang.html?sp:ac=i1">
            <div class="pagerbuttons">
            <div class="active"><input type="submit" name="p1" disabled="disabled" value="1"></div>
            <div><input type="submit" name="p2" value="2"></div>
            <div class="right"><input type="submit" name="pN" value="&gt;&gt;"></div>
            </div><br class="bterm"></form>"##;
        let (_, next) = inbox_rows(body);
        let (action, fields) = next.unwrap();
        assert_eq!(action, "Posteingang.html?sp:ac=i1");
        assert_eq!(fields.last().unwrap(), &("p2".to_string(), "2".to_string()));

        let body = r##"<div class="pagerbuttons">
            <div><input type="submit" name="p1" value="1"></div>
            <div class="active"><input type="submit" name="p2" disabled value="2"></div>
            </div><br class="bterm">"##;
        assert!(inbox_rows(body).1.is_none());
    }

    // -------------------------------------------------------------- flow test

    /// Canned page sequence: each call pops the next queued answer and the
    /// posted fields are recorded for assertions.
    struct MockPortal {
        gets: std::sync::Mutex<std::collections::VecDeque<Page>>,
        posts: std::sync::Mutex<std::collections::VecDeque<Page>>,
        downloads: std::sync::Mutex<std::collections::VecDeque<(String, Vec<u8>)>>,
        posted: std::sync::Mutex<Vec<(String, Vec<(String, String)>)>>,
        sca: bool,
    }

    impl MockPortal {
        fn page(body: &str) -> Page {
            Page {
                location: None,
                body: body.to_string(),
            }
        }
        fn redirect(location: &str) -> Page {
            Page {
                location: Some(location.to_string()),
                body: String::new(),
            }
        }
        fn pop(q: &std::sync::Mutex<std::collections::VecDeque<Page>>) -> CoreResult<Page> {
            q.lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| CoreError::protocol("mock: queue empty"))
        }
    }

    #[async_trait]
    impl Portal for MockPortal {
        async fn get(&self, _path: &str) -> CoreResult<Page> {
            Self::pop(&self.gets)
        }
        async fn post(&self, action: &str, fields: &[(String, String)]) -> CoreResult<Page> {
            self.posted
                .lock()
                .unwrap()
                .push((action.to_string(), fields.to_vec()));
            Self::pop(&self.posts)
        }
        async fn post_multipart(
            &self,
            action: &str,
            fields: &[(String, String)],
        ) -> CoreResult<Page> {
            self.posted
                .lock()
                .unwrap()
                .push((format!("multipart:{action}"), fields.to_vec()));
            Self::pop(&self.posts)
        }
        async fn sca_status(&self, _a: &str) -> CoreResult<bool> {
            Ok(self.sca)
        }
        async fn download(&self, _u: &str) -> CoreResult<(String, Vec<u8>)> {
            self.downloads
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| CoreError::protocol("mock: no download"))
        }
        fn seed_cookies(&self, _c: &[(String, String)]) {}
        fn cookies(&self) -> Vec<(String, String)> {
            vec![("DeviceID".into(), "dev123".into())]
        }
    }

    const NAME_FORM: &str = r##"<html><body><form action="/de/home/onlinebanking/e_postfach.html?sp:ac=a1" method="post">
        <input type="text" name="t1" value=""><input type="hidden" name="h1" value="x">
        <input type="submit" name="s1" value="Weiter"></form></body></html>"##;
    const PIN_FORM: &str = r##"<html><body><form action="/de/home/onlinebanking/e_postfach.html?sp:ac=a2" method="post">
        <input type="text" name="t2" value="Max"><input type="password" name="p2" value="">
        <input type="hidden" name="h2" value="y"><input type="checkbox" name="cb2" value="on">
        <input type="submit" name="s2" value="Anmelden"></form></body></html>"##;
    const INBOX_BODY: &str = r##"<html><body data-wfid="NBF_POSTBOX_INBOX">
        <form action="/de/home/onlinebanking/e_postfach/Posteingang.html?sp:ac=i1" method="post">
        <input type="hidden" name="ih" value="v">
        <tr class="tablerowodd postbox-message-row"><td>
        <input type="checkbox" name="cbi" value="tok1">
        <a class="postbox-message postbox-message-direct-download" href="Posteingang.html?sp:ac=x" title="Kontoauszug 11/2026">Kontoauszug 11/2026 vom 01.12.2026 zu Konto 84771740</a>
        </td></tr>
        <tr class="tableroweven postbox-message-row"><td>
        <input type="checkbox" name="cbi" value="tok2">
        <a class="postbox-message postbox-message-direct-download" href="Posteingang.html?sp:ac=y" title="Kundeninformation Nove…">Kundeninformation November 2026 vom 30.11.2026 zu Konto 84771740</a>
        </td></tr>
        <button type="submit" name="bdl" value="">Herunterladen</button></form>
        <form action="/de/home/logout.html"><input type="hidden" name="l" value="1"></form></body></html>"##;
    const SAMMEL: &str = r##"<html><body data-wfid="NBF_POSTBOX_MULTIDOWNLOAD">
        <form action="/de/home/logout.html"><input type="hidden" name="l" value="1"></form>
        <form action="/de/home/onlinebanking/e_postfach/sammeldownload.html?sp:ac=m1" method="post">
        <input type="hidden" name="mh" value="v"><input type="submit" name="send" value="Senden">
        </form></body></html>"##;
    const SPEICHERN: &str = r##"<html><body>
        <form action="/de/home/onlinebanking/e_postfach/sammeldownload.html?sp:ac=m2"
              method="post" enctype="multipart/form-data">
        <input type="hidden" name="sh" value="v"><input type="submit" name="save" value="Speichern">
        </form></body></html>"##;

    fn demo_zip() -> Vec<u8> {
        // one stored entry matching the first inbox row by account number
        let data = b"%PDF-fake";
        let name = b"Konto_0084771740-Auszug_2026_0011.pdf";
        let mut zip = Vec::new();
        zip.extend_from_slice(b"PK\x03\x04");
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&[0; 12]); // flags,method,time,date,crc
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(name);
        zip.extend_from_slice(data);
        let cd = zip.len();
        zip.extend_from_slice(b"PK\x01\x02");
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&[0; 12]);
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&[0; 8]);
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(name);
        zip.extend_from_slice(b"PK\x05\x06");
        zip.extend_from_slice(&[0; 4]);
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&(46u32 + name.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(cd as u32).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip
    }

    /// Trusted device (DeviceID in the state): login needs no challenge and
    /// fetch lists + downloads the new documents.
    #[tokio::test]
    async fn trusted_login_fetches_new_documents() {
        let portal = Box::new(MockPortal {
            gets: std::sync::Mutex::new(std::collections::VecDeque::from(vec![
                MockPortal::page(NAME_FORM),
                MockPortal::page(INBOX_BODY), // Posteingang list
                MockPortal::page(SAMMEL),     // sammeldownload.html
                MockPortal::page(SPEICHERN),  // after Senden redirect
            ])),
            posts: std::sync::Mutex::new(std::collections::VecDeque::from(vec![
                MockPortal::page(PIN_FORM),   // name submit
                MockPortal::page(INBOX_BODY), // pin submit -> inbox
                MockPortal::redirect(
                    "https://www.sparkasse-bremen.de/de/home/onlinebanking/e_postfach/sammeldownload.html",
                ),
                MockPortal::redirect(
                    "https://www.sparkasse-bremen.de/de/home/onlinebanking/e_postfach/sammeldownload.html?next=save",
                ),
                MockPortal::redirect(
                    "https://www.sparkasse-bremen.de/services/download.service/sk-bremen/1/x.ZIP",
                ),
            ])),
            downloads: std::sync::Mutex::new(std::collections::VecDeque::from(vec![(
                "application/zip".to_string(),
                demo_zip(),
            )])),
            posted: std::sync::Mutex::new(Vec::new()),
            sca: true,
        });
        let state = SecretJson::encode(&serde_json::json!({
            "cookies": [["DeviceID", "dev123"]],
            "documents": []
        }))
        .unwrap();
        let ctx = ConnectContext {
            connection_id: 1,
            login_name: "demo".into(),
            secret: crate::secret::SecretString::new("12345".into()),
            state,
            documents: crate::connectors::types::Documents::StatementsOnly(
                "DE05290501010084771740".into(),
            ),
            ..Default::default()
        };
        let mut c =
            SparkassePostfachConnector::with_portal("29050101", "www.sparkasse-bremen.de", portal);
        assert!(matches!(c.begin(&ctx).await.unwrap(), Phase::Ready));
        let r = c.fetch(&ctx).await.unwrap();
        // one account derived from "zu Konto 84771740"
        assert_eq!(r.accounts.len(), 1);
        assert_eq!(r.accounts[0].iban, "DE05290501010084771740");
        // only the first row produced a file in the one-entry zip
        assert_eq!(r.documents.len(), 1);
        assert!(r.documents[0].bytes.starts_with(b"%PDF-"));
        assert_eq!(r.documents[0].date, "2026-12-01");
        assert_eq!(r.documents[0].account_ref, "DE05290501010084771740");
        // state carries cookies + known doc ids
        assert!(r.state.is_some());
    }
}
