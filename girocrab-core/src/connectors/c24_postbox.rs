//! C24 account statements next to an Enable Banking connection.
//!
//! PSD2 delivers no documents, so [`C24Postbox`] signs in to the web banking
//! (`banking.c24.de`): a rotating QR code is scanned with the C24 app, then the
//! web PIN is typed. The PIN is never stored. The interface is unofficial.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use async_trait::async_trait;
use qrcode::{Color, EcLevel, QrCode};
use reqwest::Method;
use serde_json::{Value, json};

use super::comdirect_postbox::PostboxSource;
use super::{
    Challenge, ChallengeKind, ChallengeResponse, ConnectContext, MAX_DOC_BYTES, Phase,
    RemoteAccount, client_builder, read_body_limited,
};
use crate::documents::RemoteDocument;
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;

/// Connector key of C24 through Enable Banking.
pub(crate) const C24_KEY: &str = "enablebanking:DE:C24";
/// `source_url` prefix of C24 statements.
pub(crate) const SOURCE_PREFIX: &str = "c24:statement:";
const BASE: &str = "https://api.c24.de/api";
const METHOD: &str = "C24 · Web-Banking";
/// QR codes shown before giving up (each lives about 6.5 s).
const MAX_QR_CHANGES: u32 = 8;

enum Login {
    Idle,
    Qr { token: String, changes: u32 },
    Pin { token: String, uuid: String },
    Ready { access: String, uuid: String },
}

pub(crate) struct C24Postbox {
    known: HashSet<String>,
    all_accounts: bool,
    /// IBANs and numbers of the connection's active accounts.
    linked: HashSet<String>,
    login: Login,
    /// `source_url` -> (IBAN, account or pocket number) of the listed statements.
    owners: HashMap<String, (String, String)>,
    incomplete: bool,
    partial_selection: bool,
    client: std::sync::OnceLock<reqwest::Client>,
    cancelled: super::CancelFlag,
}

impl C24Postbox {
    pub(crate) fn new(known: HashSet<String>, all_accounts: bool) -> Self {
        Self {
            known,
            all_accounts,
            linked: HashSet::new(),
            login: Login::Idle,
            owners: HashMap::new(),
            incomplete: false,
            partial_selection: false,
            client: std::sync::OnceLock::new(),
            cancelled: Default::default(),
        }
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> CoreResult<Vec<u8>> {
        let client = match self.client.get() {
            Some(client) => client,
            None => {
                let built = client_builder(Duration::from_secs(30))
                    .redirect(reqwest::redirect::Policy::none())
                    .build()?;
                self.client.get_or_init(|| built)
            }
        };
        let mut req = client
            .request(method, format!("{BASE}{path}"))
            .header("Origin", "https://banking.c24.de");
        if let Login::Ready { access, uuid } = &self.login {
            req = req
                .bearer_auth(access)
                .header("x-c24-guid", uuid::Uuid::new_v4().to_string())
                .header(
                    "x-c24-timestamp",
                    jiff::Timestamp::now().as_second().to_string(),
                )
                .header("x-c24-unicorn-guid", uuid)
                .header("x-c24-tracingSession", uuid);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            return Err(CoreError::Authentication {
                message: format!("C24: HTTP {}", resp.status().as_u16()),
            });
        }
        read_body_limited(resp, MAX_DOC_BYTES).await
    }

    async fn get(&self, path: &str) -> CoreResult<Value> {
        parse(&self.call(Method::GET, path, None).await?)
    }

    async fn post(&self, path: &str, body: Value) -> CoreResult<Value> {
        parse(&self.call(Method::POST, path, Some(body)).await?)
    }

    async fn items(&self, path: &str, key: &str) -> Option<Vec<Value>> {
        if self.cancelled.is_set() {
            return None;
        }
        self.get(path).await.ok()?[key].as_array().cloned()
    }

    /// The statements of one account or pocket since the month of `since`.
    async fn statements(
        &mut self,
        path: &str,
        kind: &str,
        owner: (String, String),
        since: &str,
        out: &mut Vec<Value>,
    ) -> Option<()> {
        if self.cancelled.is_set() {
            return None;
        }
        let data = self.get(path).await.ok()?;
        for e in data[format!("{kind}_statements")].as_array()? {
            let field = |name: &str| e[format!("{kind}_statement_{name}")].as_str();
            let (Some(date), Some(link)) = (field("date").and_then(month_end), field("link"))
            else {
                self.incomplete = true;
                continue;
            };
            if date.get(..7) < since.get(..7) {
                continue;
            }
            let name = field("file_name").unwrap_or("Kontoauszug.pdf");
            let source = format!("{SOURCE_PREFIX}{}:{date}:{name}", owner.1);
            self.owners.insert(source.clone(), owner.clone());
            out.push(json!({"source": source, "date": date, "link": link, "name": name}));
        }
        Some(())
    }
}

fn parse(bytes: &[u8]) -> CoreResult<Value> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(bytes).map_err(|_| CoreError::protocol("C24: unreadable answer"))
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn compact(s: &str) -> String {
    s.replace(' ', "").to_uppercase()
}

fn is_linked(item: &Value, number: &str, linked: &HashSet<String>) -> bool {
    [text(&item["iban"]), text(&item[number])]
        .iter()
        .any(|v| !v.is_empty() && linked.contains(&compact(v)))
}

fn is_joint(item: &Value) -> bool {
    item["accountplan_key"] == "jointaccount" || item["product_type"] == "joint_pocket"
}

/// The linked accounts and their pockets. C24 names no parent account for a
/// pocket: joint pockets go with a joint account, own ones with any other.
fn selected<'a>(
    accounts: &'a [Value],
    pockets: &'a [Value],
    linked: &HashSet<String>,
) -> (Vec<&'a Value>, Vec<&'a Value>) {
    let chosen: Vec<&Value> = accounts
        .iter()
        .filter(|a| is_linked(a, "account_number", linked))
        .collect();
    let joint = chosen.iter().any(|a| is_joint(a));
    let single = chosen.iter().any(|a| !is_joint(a));
    let pockets = pockets
        .iter()
        .filter(|p| {
            let parent = accounts
                .iter()
                .find(|a| !text(&a["iban"]).is_empty() && a["iban"] == p["iban"]);
            match parent {
                _ if is_linked(p, "pocket_number", linked) => true,
                Some(a) => is_linked(a, "account_number", linked),
                None if is_joint(p) => joint,
                None => single && p["shared"]["me"]["role"] != "participant",
            }
        })
        .collect();
    (chosen, pockets)
}

/// `MM/yyyy` -> last day of that month as `YYYY-MM-DD`.
fn month_end(s: &str) -> Option<String> {
    let (month, year) = s.split_once('/')?;
    let first = jiff::civil::Date::new(year.parse().ok()?, month.parse().ok()?, 1).ok()?;
    Some(first.last_of_month().to_string())
}

/// The path below [`BASE`] of a statement link; `None` for anything that could
/// leave the API.
fn api_path(link: &str) -> Option<String> {
    let rest = link.strip_prefix("/api/").unwrap_or(link);
    let rest = rest.trim_start_matches('/');
    (!rest.is_empty() && !rest.contains("://") && !rest.contains("..")).then(|| format!("/{rest}"))
}

fn qr_challenge(token: &str) -> CoreResult<Challenge> {
    let code = QrCode::with_error_correction_level(token.as_bytes(), EcLevel::M)
        .map_err(|_| CoreError::protocol("C24: QR code"))?;
    Ok(Challenge {
        kind: ChallengeKind::DecoupledPush,
        title: tr("QR-Code mit der C24-App scannen").into(),
        message: if cfg!(any(target_os = "ios", target_os = "android")) {
            tr("Scannen Sie den Code mit der C24-App auf einem zweiten Handy. Er wechselt alle paar Sekunden. Auf Mobilgeräten geht das nur mit zwei Handys.")
        } else {
            tr("Scannen Sie den Code mit der C24-App. Er wechselt alle paar Sekunden.")
        }.into(),
        method_name: METHOD.into(),
        redirect_url: None,
        image: Some(png(&code)),
        expires_in_seconds: None,
        poll_interval_seconds: 1,
    })
}

fn pin_challenge() -> Challenge {
    Challenge {
        kind: ChallengeKind::Code,
        title: tr("Web-PIN eingeben").into(),
        message: tr(
            "Gescannt. Geben Sie jetzt Ihre C24 Web-PIN ein, Sie haben dafür etwa 25 Sekunden.",
        )
        .into(),
        method_name: METHOD.into(),
        redirect_url: None,
        image: None,
        expires_in_seconds: None,
        poll_interval_seconds: 1,
    }
}

/// The QR code as a grayscale PNG (8 px per module, 4 modules of border).
fn png(code: &QrCode) -> Vec<u8> {
    const SCALE: usize = 8;
    const BORDER: usize = 4;
    let modules = code.width();
    let colors = code.to_colors();
    let size = (modules + 2 * BORDER) * SCALE;
    let mut raw = Vec::with_capacity(size * (size + 1));
    for y in 0..size {
        raw.push(0); // filter: none
        for x in 0..size {
            let (mx, my) = (x / SCALE, y / SCALE);
            let dark = (BORDER..BORDER + modules).contains(&mx)
                && (BORDER..BORDER + modules).contains(&my)
                && colors[(my - BORDER) * modules + mx - BORDER] == Color::Dark;
            raw.push(if dark { 0 } else { 255 });
        }
    }
    // zlib stream of stored blocks
    let mut zlib = vec![0x78, 0x01];
    let blocks = raw.chunks(0xFFFF).count();
    for (i, block) in raw.chunks(0xFFFF).enumerate() {
        let len = block.len() as u16;
        zlib.push(u8::from(i + 1 == blocks));
        zlib.extend(len.to_le_bytes());
        zlib.extend((!len).to_le_bytes());
        zlib.extend(block);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &v| {
        let a = (a + u32::from(v)) % 65521;
        (a, (b + a) % 65521)
    });
    zlib.extend(((b << 16) | a).to_be_bytes());

    let mut header = Vec::new();
    header.extend((size as u32).to_be_bytes());
    header.extend((size as u32).to_be_bytes());
    header.extend([8, 0, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in [(b"IHDR", header), (b"IDAT", zlib), (b"IEND", Vec::new())] {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(name);
        out.extend(data);
        let crc = crc32(&out[start..]);
        out.extend(crc.to_be_bytes());
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            (c >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1))
        })
    })
}

#[async_trait]
impl PostboxSource for C24Postbox {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        self.cancelled = ctx.cancelled.clone();
        let token = text(&self.get("/qrtoken/generate/").await?["qrtoken"]);
        if token.is_empty() {
            return Err(CoreError::protocol("C24: no QR token"));
        }
        let challenge = qr_challenge(&token)?;
        self.login = Login::Qr { token, changes: 0 };
        Ok(Phase::Pending(challenge))
    }

    async fn respond(&mut self, _ctx: &ConnectContext, r: ChallengeResponse) -> CoreResult<Phase> {
        match std::mem::replace(&mut self.login, Login::Idle) {
            Login::Qr { token, mut changes } => {
                let status = self
                    .post("/qrtoken/status/", json!({"qrtoken": token}))
                    .await?;
                let new = Some(text(&status["qrtoken"]))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| token.clone());
                let uuid = text(&status["web_login_uuid"]);
                if !uuid.is_empty() {
                    self.login = Login::Pin { token: new, uuid };
                    return Ok(Phase::Challenge(pin_challenge()));
                }
                changes += u32::from(new != token);
                if changes > MAX_QR_CHANGES {
                    return Err(CoreError::Authentication {
                        message: tr("Der QR-Code wurde nicht gescannt.").into(),
                    });
                }
                let challenge = qr_challenge(&new)?;
                self.login = Login::Qr {
                    token: new,
                    changes,
                };
                Ok(Phase::Pending(challenge))
            }
            Login::Pin { token, uuid } => {
                let ChallengeResponse::Code(pin) = r else {
                    self.login = Login::Pin { token, uuid };
                    return Ok(Phase::Challenge(pin_challenge()));
                };
                let body = json!({
                    "web_login_pin": pin.expose().trim(),
                    "qrtoken": token,
                    "web_login_uuid": uuid,
                });
                let result = self.post("/web-login/complete/", body).await?;
                let access = text(&result["access_token"]);
                if access.is_empty() {
                    return Err(CoreError::protocol("C24: no access token"));
                }
                self.login = Login::Ready { access, uuid };
                Ok(Phase::Ready)
            }
            other => {
                self.login = other;
                Err(CoreError::protocol("C24: no open login step"))
            }
        }
    }

    async fn list(&mut self, since: &str) -> Option<Vec<Value>> {
        let accounts = self.items("/user/me/accounts/internal/", "accounts").await;
        let pockets = self.items("/v3/pockets/", "pockets").await;
        if accounts.is_none() && pockets.is_none() {
            return None;
        }
        self.incomplete |= accounts.is_none() || pockets.is_none();
        let accounts = &accounts.unwrap_or_default();
        let pockets = &pockets.unwrap_or_default();
        let (accounts, pockets) = if self.all_accounts {
            (accounts.iter().collect(), pockets.iter().collect())
        } else {
            let chosen = selected(accounts, pockets, &self.linked);
            if chosen.0.is_empty() && chosen.1.is_empty() {
                return None;
            }
            chosen
        };
        let mut out = Vec::new();
        for (list, key, kind) in [
            (accounts, "account_number", "account"),
            (pockets, "pocket_number", "pocket"),
        ] {
            for item in list {
                let number = text(&item[key]);
                if number.is_empty() || !number.chars().all(|c| c.is_ascii_alphanumeric()) {
                    self.incomplete = true;
                    continue;
                }
                let path = if kind == "account" {
                    format!("/account/{number}/statements/")
                } else {
                    format!("/v3/pockets/{number}/statements/")
                };
                let owner = (text(&item["iban"]), number);
                if self
                    .statements(&path, kind, owner, since, &mut out)
                    .await
                    .is_none()
                {
                    self.incomplete = true;
                }
            }
        }
        Some(out)
    }

    async fn download(&mut self, _ctx: &ConnectContext, entry: &Value) -> Option<RemoteDocument> {
        let path = api_path(entry["link"].as_str()?)?;
        let bytes = self.call(Method::GET, &path, None).await.ok()?;
        if !bytes.starts_with(b"%PDF") {
            return None;
        }
        let mut doc = self.stub(entry)?;
        doc.bytes = bytes;
        Some(doc)
    }

    fn stub(&self, entry: &Value) -> Option<RemoteDocument> {
        let date = entry["date"].as_str()?;
        let mut file_name = entry["name"].as_str()?.replace(['/', '\\'], "_");
        if !file_name.to_lowercase().ends_with(".pdf") {
            file_name.push_str(".pdf");
        }
        Some(RemoteDocument {
            account_ref: String::new(),
            booking_external_id: None,
            title: format!("{} {}", tr("Kontoauszug"), date.get(..7)?),
            doc_type: "kontoauszug".into(),
            mime_type: "application/pdf".into(),
            file_name,
            bytes: Vec::new(),
            source_url: entry["source"].as_str()?.to_string(),
            date: date.to_string(),
            delivered: String::new(),
        })
    }

    fn is_known(&self, source_url: &str) -> bool {
        source_url
            .strip_prefix(SOURCE_PREFIX)
            .is_some_and(|k| self.known.contains(k))
    }

    fn listing_incomplete(&self) -> bool {
        self.incomplete || self.partial_selection
    }

    fn set_accounts(&mut self, accounts: &[&RemoteAccount], complete: bool) {
        self.partial_selection = !complete && !self.all_accounts;
        self.linked = accounts
            .iter()
            .flat_map(|a| [compact(&a.iban), compact(&a.account_number)])
            .filter(|v| !v.is_empty())
            .collect();
    }

    async fn finish(&mut self, _ctx: &ConnectContext) {
        if matches!(self.login, Login::Ready { .. }) {
            let _ = self
                .call(Method::POST, "/web-login/logout/", Some(json!({})))
                .await;
        }
        self.login = Login::Idle;
    }

    fn label(&self) -> String {
        "C24".into()
    }

    fn assign<'a>(
        &self,
        doc: &RemoteDocument,
        accounts: &[&'a RemoteAccount],
    ) -> Option<&'a RemoteAccount> {
        let (iban, number) = self.owners.get(&doc.source_url)?;
        let by_number = |a: &&RemoteAccount| compact(&a.account_number) == compact(number);
        let by_iban = |a: &&RemoteAccount| !iban.is_empty() && compact(&a.iban) == compact(iban);
        let mut all = accounts.iter().copied();
        all.clone().find(by_number).or_else(|| all.find(by_iban))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linked_pocket_counts_without_its_account() {
        let accounts = [json!({"account_number": "1", "iban": "DE01"})];
        let pockets = [json!({"pocket_number": "11", "iban": "DE01"})];
        let linked = HashSet::from(["11".to_string()]);
        let (a, p) = selected(&accounts, &pockets, &linked);
        assert!(a.is_empty());
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn only_linked_accounts_and_their_pockets() {
        let accounts = [
            json!({"account_number": "1", "iban": "DE01"}),
            json!({"account_number": "2", "iban": "DE02", "accountplan_key": "jointaccount"}),
        ];
        let pockets = [
            json!({"pocket_number": "11", "shared": {"me": {"role": "owner"}}}),
            json!({"pocket_number": "21", "product_type": "joint_pocket"}),
            json!({"pocket_number": "31", "shared": {"me": {"role": "participant"}}}),
        ];
        let numbers = |linked: &str| {
            let (a, p) = selected(&accounts, &pockets, &HashSet::from([linked.to_string()]));
            a.iter()
                .map(|v| text(&v["account_number"]))
                .chain(p.iter().map(|v| text(&v["pocket_number"])))
                .collect::<Vec<_>>()
        };
        assert_eq!(numbers("DE01"), ["1", "11"]);
        assert_eq!(numbers("DE02"), ["2", "21"]);
        assert!(numbers("DE99").is_empty());
    }

    #[test]
    fn a_partial_account_set_leaves_the_listing_incomplete() {
        for (all, complete, incomplete) in [
            (false, false, true),
            (false, true, false),
            (true, false, false),
        ] {
            let mut c24 = C24Postbox::new(HashSet::new(), all);
            c24.set_accounts(&[], complete);
            assert_eq!(c24.listing_incomplete(), incomplete);
        }
    }

    #[test]
    fn month_end_is_the_last_day() {
        assert_eq!(month_end("02/2028").as_deref(), Some("2028-02-29"));
        assert_eq!(month_end("13/2028"), None);
    }

    #[test]
    fn links_stay_on_the_api() {
        assert_eq!(api_path("/api/a/b/").as_deref(), Some("/a/b/"));
        assert_eq!(api_path("https://example.org/a"), None);
        assert_eq!(api_path("/api/../a"), None);
    }

    #[test]
    fn qr_png_has_header_and_end() {
        let image = qr_challenge("token").unwrap().image.unwrap();
        assert!(image.starts_with(b"\x89PNG"));
        assert!(image.ends_with(&[0xAE, 0x42, 0x60, 0x82]));
    }

    #[test]
    fn crc32_matches_the_reference() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn a_pocket_statement_stays_with_the_pocket_on_a_shared_iban() {
        let account = |number: &str| RemoteAccount {
            iban: "DE01".into(),
            account_number: number.into(),
            external_ref: number.into(),
            name: String::new(),
            owner: String::new(),
            currency: "EUR".into(),
            kind: crate::models::AccountKind::Checking,
            balance_cents: 0,
            balance_date: String::new(),
        };
        let (main, pocket) = (account("1"), account("11"));
        let mut postbox = C24Postbox::new(HashSet::new(), false);
        postbox
            .owners
            .insert("doc".into(), ("DE01".into(), "11".into()));
        let doc = RemoteDocument {
            account_ref: String::new(),
            booking_external_id: None,
            title: String::new(),
            doc_type: String::new(),
            mime_type: String::new(),
            file_name: String::new(),
            bytes: Vec::new(),
            source_url: "doc".into(),
            date: String::new(),
            delivered: String::new(),
        };
        let found = postbox.assign(&doc, &[&main, &pocket]).unwrap();
        assert_eq!(found.account_number, "11");
    }
}
