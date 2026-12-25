//! ING Post-Box next to a FinTS login (GitHub #1465).
//!
//! ING offers neither HKEKA, HKEKP nor HKKAA over FinTS; statements, securities
//! settlements and tax documents lie only in the Post-Box of the online banking
//! (`banking.ing.de`). [`IngPostbox`] is a [`PostboxSource`] for
//! [`FintsWithPostbox`](super::comdirect_postbox::FintsWithPostbox): it signs in
//! to the online banking with the login's access number and PIN, waits for the
//! approval in the ING app, reads the Post-Box of every owner, downloads the
//! documents not stored yet and logs out. It never creates accounts or bookings.
//! The pages are an Apache Wicket application without an API; this module drives
//! them like a browser (unofficial, they may change at any time).
//!
//! ```text
//!  GET  banking.ing.de/app/obligo           -> OAuth redirects to access.ing.de/delogin/w/login
//!  POST login form (view:alias:alias, view:secret:secret, button view:next-inline)
//!                                           -> "Log-in bestätigen" with a Wicket Ajax timer
//!                                              (`…userInteraction-status…`)
//!  GET  the timer URL (Ajax, every ~1.5 s)  -> <ajax-response> without <redirect> while open,
//!                                              with <redirect> to the OAuth authorize URL once approved
//!  GET  the redirect                        -> banking.ing.de/app/login/oauth2/code/ibbr -> /app/obligo,
//!                                              possibly /app/postlogin?checks=… -> /app/postlogin/process
//!  GET  /app/obligo/postbox                 -> /app/postbox/postbox: one chip per owner (single and joint
//!                                              accounts), select `…zeitraum:zeitraum` (MONATE3/6/12/120),
//!                                              rows `ibbr-table-row` (unread: `postbox-unread`) with a
//!                                              "Download" link that answers with the PDF
//! ```
//!
//! Wicket links (`?x=…`) are only valid in the session that rendered them, so a
//! document's key is a hash of its date and the row's text, never its link.
//! Every download marks the document read at the bank, which is why known
//! documents are skipped before downloading. Consent pages after the login
//! (new terms, notices) are never answered: the fetch stops and asks the user to
//! sign in once in the browser.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use regex::Regex;
use reqwest::{Method, Url};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::comdirect_postbox::{PostboxSource, assign_account, named_accounts};
use super::html::{INPUT, LINK, attr, attrs, text};
use super::{
    BROWSER_UA, Challenge, ChallengeKind, ChallengeResponse, ConnectContext, MAX_DOC_BYTES, Phase,
    RemoteAccount, client_builder, read_body_limited,
};
use crate::documents::RemoteDocument;
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::models::AccountKind;

/// Bank code of ING's FinTS logins.
pub(crate) const ING_BLZ: &str = "50010517";
const BANKING: &str = "https://banking.ing.de";
const START: &str = "/app/obligo";
const POSTBOX: &str = "/app/obligo/postbox";
const LOGOUT: &str = "/app/logout";
/// The only hosts the session talks to (redirects elsewhere end the request).
const HOSTS: &[&str] = &["banking.ing.de", "access.ing.de"];
/// `source_url` prefix of Post-Box documents.
pub(crate) const SOURCE_PREFIX: &str = "ing:postbox:";
/// The approval in the app expires after about five minutes.
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(300);
const METHOD_APP: &str = "Post-Box · ING App";
const MAX_REDIRECTS: usize = 15;
/// Upper bound of Post-Boxes (owners) read per fetch.
const MAX_BOXES: usize = 8;
/// Words of a row's text that only show its read state: left out of the key.
const STATE_WORDS: &[&str] = &["ungelesen", "gelesen", "neu", "download", "herunterladen"];

// ------------------------------------------------------------------ page helpers

/// Is `url` one of ING's banking hosts, over https?
fn allowed(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(|h| HOSTS.contains(&h))
}

/// `Wicket-Ajax-BaseURL` of a page: its path below the application's first
/// segment (`/app/postbox/postbox?x=1` -> `postbox/postbox?x=1`).
fn wicket_base(url: &Url) -> String {
    let path = url.path().trim_start_matches('/');
    let rest = path.split_once('/').map_or("", |(_, r)| r);
    match url.query() {
        Some(q) => format!("{rest}?{q}"),
        None => rest.to_string(),
    }
}

/// A URL from a Wicket script (`"u":"./login?x=…"`): JSON escapes undone.
fn unescape_js(s: &str) -> String {
    crate::text::decode_html_entities(
        &s.replace("\\/", "/")
            .replace("\\u0026", "&")
            .replace("\\u003d", "="),
    )
}

/// The URL of the Ajax timer that asks whether the login was approved: the
/// call inside `Wicket.Timer.set(…)` (the bank encrypts its URLs, `?x=…`),
/// or one that names the status component in clear text.
fn approval_poll_url(html: &str) -> Option<String> {
    static TIMER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)Wicket\.Timer\.set\(.{0,400}?"u"\s*:\s*"([^"]+)""#).expect("valid regex")
    });
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"["']([^"'\s<>]*userInteraction-status[^"'\s<>]*)["']"#).expect("valid regex")
    });
    TIMER
        .captures(html)
        .or_else(|| NAMED.captures(html))
        .map(|c| unescape_js(&c[1]))
}

/// The redirect target of a Wicket Ajax answer, once there is one.
fn ajax_redirect(xml: &str) -> Option<String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)<redirect>\s*(?:<!\[CDATA\[)?\s*(.*?)\s*(?:\]\]>)?\s*</redirect>")
            .expect("valid regex")
    });
    RE.captures(xml)
        .map(|c| crate::text::decode_html_entities(c[1].trim()))
        .filter(|u| !u.is_empty())
}

/// The re-rendered components of a Wicket Ajax answer, joined.
fn ajax_components(xml: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)<component\b[^>]*>\s*<!\[CDATA\[(.*?)\]\]>\s*</component>")
            .expect("valid regex")
    });
    RE.captures_iter(xml)
        .map(|c| c[1].to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The login form: action and fields, with access number and PIN filled in
/// and the submit button clicked.
fn login_form(html: &str, user: &str, pin: &str) -> Option<(String, Vec<(String, String)>)> {
    static FORM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<form\b([^>]*)>(.*?)</form\s*>").expect("valid regex"));
    static BUTTON: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<button\b([^>]*)>").expect("valid regex"));
    let form = FORM
        .captures_iter(html)
        .find(|c| c[2].contains("view:alias:alias"))?;
    let action = attr(&attrs(&form[1]), "action")?.trim().to_string();
    let body = &form[2];
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut button = None;
    for input in INPUT.captures_iter(body) {
        let a = attrs(&input[1]);
        let Some(name) = attr(&a, "name").filter(|n| !n.is_empty()) else {
            continue;
        };
        let kind = attr(&a, "type").unwrap_or("text").to_ascii_lowercase();
        match kind.as_str() {
            "hidden" | "text" | "password" | "tel" | "number" => {
                fields.push((name.to_string(), attr(&a, "value").unwrap_or("").into()));
            }
            "submit" if name.contains("next") => {
                button = Some((
                    name.to_string(),
                    attr(&a, "value").unwrap_or("").to_string(),
                ));
            }
            _ => {}
        }
    }
    if button.is_none() {
        button = BUTTON.captures_iter(body).find_map(|b| {
            let a = attrs(&b[1]);
            let name = attr(&a, "name").filter(|n| n.contains("next"))?;
            Some((
                name.to_string(),
                attr(&a, "value").unwrap_or("").to_string(),
            ))
        });
    }
    let mut set = |name: &str, value: &str| match fields.iter_mut().find(|(n, _)| n == name) {
        Some((_, v)) => *v = value.to_string(),
        None => fields.push((name.to_string(), value.to_string())),
    };
    set("view:alias:alias", user);
    set("view:secret:secret", pin);
    let (name, value) = button.unwrap_or_else(|| ("view:next-inline".into(), String::new()));
    fields.push((name, value));
    Some((action, fields))
}

/// The Post-Boxes of the owners (chips) without duplicates: (link, label).
fn postbox_chips(html: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for l in LINK.captures_iter(html) {
        let a = attrs(&l[1]);
        let chip = attr(&a, "class").is_some_and(|c| c.to_ascii_lowercase().contains("chip"));
        let Some(href) = attr(&a, "href").map(str::trim) else {
            continue;
        };
        if chip && !href.is_empty() && !href.starts_with('#') && !href.starts_with("javascript:") {
            let href = href.to_string();
            if !out.iter().any(|(h, _)| *h == href) {
                out.push((href, box_label(&text(&l[2]))));
            }
        }
    }
    out
}

/// The first link of the account overview that leads to the Post-Box.
fn postbox_link(html: &str) -> Option<String> {
    LINK.captures_iter(html).find_map(|l| {
        let a = attrs(&l[1]);
        let href = attr(&a, "href")?.trim();
        href.to_ascii_lowercase()
            .contains("postbox")
            .then(|| href.to_string())
    })
}

/// The time range select of the Post-Box: (field name, element id, options).
fn range_select(html: &str) -> Option<(String, String, Vec<String>)> {
    static SELECT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<select\b([^>]*)>(.*?)</select\s*>").expect("valid regex")
    });
    static OPTION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<option\b([^>]*)>").expect("valid regex"));
    SELECT.captures_iter(html).find_map(|s| {
        let a = attrs(&s[1]);
        let name = attr(&a, "name").filter(|n| n.ends_with("zeitraum:zeitraum"))?;
        let id = attr(&a, "id").unwrap_or_default();
        let options = OPTION
            .captures_iter(&s[2])
            .filter_map(|o| attr(&attrs(&o[1]), "value").map(str::to_string))
            .collect();
        Some((name.to_string(), id.to_string(), options))
    })
}

/// The Ajax URL Wicket registered for the element `id` (`{"u":"…","c":"id",…}`).
fn ajax_url_for(html: &str, id: &str) -> Option<String> {
    static ATTRS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\{[^{}]*"u"\s*:\s*"[^"]*"[^{}]*\}"#).expect("valid regex"));
    static URL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""u"\s*:\s*"([^"]*)""#).expect("valid regex"));
    if id.is_empty() {
        return None;
    }
    let component = format!("\"c\":\"{id}\"");
    ATTRS
        .find_iter(html)
        .map(|m| m.as_str())
        .find(|o| o.replace(' ', "").contains(&component))
        .and_then(|o| URL.captures(o))
        .map(|c| unescape_js(&c[1]))
}

/// The range option that covers `since` (`YYYY-MM-DD`, empty = everything).
fn range_for(since: &str, today: jiff::civil::Date, options: &[String]) -> Option<String> {
    let days = crate::dates::parse_iso(since).map(|d| crate::dates::days_between(d, today));
    let wanted: &[&str] = match days {
        Some(d) if d <= 90 => &["MONATE3", "MONATE6", "MONATE12", "MONATE120"],
        Some(d) if d <= 180 => &["MONATE6", "MONATE12", "MONATE120"],
        Some(d) if d <= 365 => &["MONATE12", "MONATE120"],
        // everything (first fetch) or more than a year: only the longest period covers it
        _ => &["MONATE120"],
    };
    wanted
        .iter()
        .find(|w| options.iter().any(|o| o == *w))
        .map(|w| w.to_string())
}

/// One row of the Post-Box table.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    key: String,
    href: String,
    date: String,
    /// The row's text without links and read-state words (holds the account).
    text: String,
    unread: bool,
}

/// End of the element `tag` whose opening tag ends at `from`: behind its own closing
/// tag, nested elements of the same name skipped. `None` when it is never closed.
fn element_end(html: &str, tag: &str, from: usize) -> Option<usize> {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<(/?)(tr|div|li)\b[^>]*>").expect("valid regex"));
    let mut depth = 1usize;
    for c in TAG.captures_iter(&html[from..]) {
        if !c[2].eq_ignore_ascii_case(tag) {
            continue;
        }
        if c[1].is_empty() {
            depth += 1;
            continue;
        }
        depth -= 1;
        if depth == 0 {
            return c.get(0).map(|m| from + m.end());
        }
    }
    None
}

/// The rows of a Post-Box page or Ajax fragment that have a download link. A row ends at
/// its own closing tag: what follows the table must not get into the last row's key.
/// Also counts the downloadable rows without a readable date, which are left out.
fn read_rows(html: &str) -> (Vec<Row>, usize) {
    static ROW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?is)<(tr|div|li)\b[^>]*class\s*=\s*["'](?:[^"']*\s)?ibbr-table-row(?:\s[^"']*)?["'][^>]*>"#,
        )
        .expect("valid regex")
    });
    let starts: Vec<(usize, usize, &str, &str)> = ROW
        .captures_iter(html)
        .filter_map(|c| {
            let (all, tag) = (c.get(0)?, c.get(1)?);
            Some((all.start(), all.end(), tag.as_str(), all.as_str()))
        })
        .collect();
    let mut out: Vec<Row> = Vec::new();
    let mut undated = 0;
    let mut done = 0;
    for (i, (start, open_end, name, tag)) in starts.iter().enumerate() {
        if *start < done {
            continue; // a row element inside the row just read
        }
        let end = element_end(html, name, *open_end)
            .or_else(|| starts.get(i + 1).map(|s| s.0))
            .unwrap_or(html.len());
        done = end;
        let segment = &html[*start..end];
        let Some(href) = download_href(segment) else {
            continue;
        };
        let plain = text(&LINK.replace_all(segment, " "));
        let Some(date) = crate::dates::find_de_date(&plain) else {
            undated += 1;
            continue;
        };
        let words: Vec<&str> = plain
            .split_whitespace()
            .filter(|w| !STATE_WORDS.contains(&w.to_lowercase().as_str()))
            .collect();
        let row_text = words.join(" ");
        let date = crate::dates::iso(date);
        if out.iter().any(|r| r.href == href) {
            continue; // the same document shown twice
        }
        out.push(Row {
            key: row_key(&date, &row_text),
            href,
            date,
            text: row_text,
            unread: tag.contains("postbox-unread"),
        });
    }
    (out, undated)
}

fn parse_rows(html: &str) -> Vec<Row> {
    read_rows(html).0
}

/// Does the text name an account (an IBAN or a number of ten digits and more)? An ISIN
/// or WKN does not count: two owners can hold the same security.
fn names_account(row_text: &str) -> bool {
    static ACCOUNT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bDE\d{2}(?:\s?\d){18}\b|\b\d{10,}\b").expect("valid regex")
    });
    ACCOUNT.is_match(row_text)
}

/// Does `text` name an IBAN or a number of ten digits and more that none of `accounts` has?
fn names_unknown_account(text: &str, accounts: &[&RemoteAccount]) -> bool {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bDE\d{2}(?:\s?\d){18}\b|\b\d{10,}\b").expect("valid regex")
    });
    let ibans: Vec<String> = accounts
        .iter()
        .map(|a| {
            a.iban
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_uppercase()
        })
        .collect();
    let numbers: Vec<String> = accounts
        .iter()
        .map(|a| {
            a.account_number
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
                .trim_start_matches('0')
                .to_string()
        })
        .collect();
    TOKENS.find_iter(text).any(|m| {
        let token = m.as_str();
        if token.to_uppercase().starts_with("DE") {
            let compact: String = token
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_uppercase();
            !ibans.contains(&compact)
        } else {
            let digits = token.trim_start_matches('0');
            // the account number is the end of its IBAN
            !numbers.iter().any(|n| n == digits)
                && !(token.len() == 10 && ibans.iter().any(|i| i.ends_with(token)))
        }
    })
}

/// Makes the keys of one Post-Box's listing unique without losing a document:
///
/// * A row that names its account is the same document in every Post-Box and login (a joint
///   account's statement). Any other row could be another owner's: `scope` goes into its key.
/// * Rows with the same date and text are numbered from the oldest one, i.e. from the end
///   of the list (newest first), so a new document does not renumber the stored ones.
fn unique_keys(rows: &mut [Row], scope: &str) {
    let mut count: HashMap<String, usize> = HashMap::new();
    for r in rows.iter_mut().rev() {
        let base = if names_account(&r.text) {
            r.key.clone()
        } else {
            row_key(&r.date, &format!("{}\n{scope}", r.text))
        };
        let n = count.entry(base.clone()).or_default();
        *n += 1;
        r.key = if *n == 1 { base } else { format!("{base}-{n}") };
    }
}

/// A chip's label without its counters and read state (hashed only, never logged).
fn box_label(label: &str) -> String {
    label
        .to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty() && !STATE_WORDS.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Scope of a key for rows that name no account. When two chips share a label,
/// their occurrence among those labels keeps their documents distinguishable.
fn box_scope(login: &str, chips: &[(Url, String)], boxno: usize) -> Option<String> {
    let (_, label) = chips.get(boxno)?;
    let mut scope = format!("{login}\n{label}");
    let same = chips.iter().filter(|(_, l)| l == label).count();
    if same > 1 {
        let nth = chips[..boxno].iter().filter(|(_, l)| l == label).count() + 1;
        scope = format!("{scope}\n{nth}");
    }
    Some(scope)
}

/// Does the list offer another page (or more rows to load)?
fn has_more_pages(html: &str) -> bool {
    static CONTROL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<(a|button)\b([^>]*)>(.*?)</(?:a|button)\s*>").expect("valid regex")
    });
    CONTROL.captures_iter(html).any(|c| {
        let a = attrs(&c[2]);
        if c[2].to_lowercase().contains("disabled")
            && attr(&a, "aria-disabled").is_none_or(|v| v != "false")
        {
            return false;
        }
        let class = attr(&a, "class").unwrap_or_default().to_lowercase();
        let shown = text(&c[3]).trim().to_lowercase();
        if attr(&a, "rel") == Some("next") || (class.contains("pagina") && shown == "2") {
            return true;
        }
        [
            shown.as_str(),
            attr(&a, "title").unwrap_or_default(),
            attr(&a, "aria-label").unwrap_or_default(),
        ]
        .iter()
        .map(|t| t.trim().to_lowercase())
        .any(|t| {
            matches!(
                t.as_str(),
                "weiter" | "nächste" | "mehr" | "›" | "»" | ">" | ">>"
            ) || [
                "nächste seite",
                "mehr anzeigen",
                "mehr laden",
                "mehr dokumente",
                "weitere anzeigen",
                "weitere laden",
                "weitere dokumente",
                "weitere einträge",
                "weitere nachrichten",
                "ältere",
            ]
            .iter()
            .any(|w| t.contains(w))
        })
    })
}

/// Does the list say that it is empty? Only then no rows are a result: without this notice
/// the bank may have changed its page, and nothing on it was understood.
fn says_empty(html: &str) -> bool {
    static EMPTY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\bkeine\s+(?:[a-zäöüß]+\s+){0,2}(?:dokumente?|nachrichten?|mitteilung(?:en)?|einträge|post|ergebnisse|treffer)\b|\bpost-?box\s+ist\s+(?:[a-zäöüß]+\s+)?leer\b",
        )
        .expect("valid regex")
    });
    !html.contains("ibbr-table-row") && EMPTY.is_match(&text(html))
}

/// Why the answer to the range request is not the whole list since `since`, if so.
/// `shown` = the rows of the page before (its default period).
fn incomplete_listing(
    shown: &[Row],
    rows: &[Row],
    fragment: &str,
    since: &str,
) -> Option<&'static str> {
    let wanted = |r: &Row| since.is_empty() || r.date.as_str() >= since;
    if rows.is_empty() && shown.iter().any(wanted) {
        return Some("no readable rows in the answer, the page had some");
    }
    if rows.is_empty() && !says_empty(fragment) {
        return Some("no readable rows and no notice that the list is empty");
    }
    // newest first: a page that reaches back before `since` holds everything asked for
    let covered = !since.is_empty()
        && rows.is_sorted_by(|a, b| a.date >= b.date)
        && rows.last().is_some_and(|r| r.date.as_str() < since);
    (has_more_pages(fragment) && !covered).then_some("the list has more pages")
}

/// What a listing looks like, for the debug log: counts and yes/no only.
fn listing_shape(html: &str, rows: &[Row]) -> String {
    static ISIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b[A-Z]{2}[A-Z0-9]{9}\d\b").expect("valid regex"));
    let count = |f: &dyn Fn(&Row) -> bool| rows.iter().filter(|r| f(r)).count();
    let securities: Vec<&Row> = rows.iter().filter(|r| is_securities(&r.text)).collect();
    let same = rows
        .iter()
        .enumerate()
        .filter(|(i, r)| {
            rows[..*i]
                .iter()
                .any(|o| o.date == r.date && o.text == r.text)
        })
        .count();
    let after = html
        .rfind("ibbr-table-row")
        .map(|i| text(&html[i..]).chars().count())
        .unwrap_or_default();
    format!(
        "{} rows ({} name an account), {} securities ({} with ISIN, {} name an account), \
         {same} same date and text, newest first {}, more pages {}, {after} characters from the last row on",
        rows.len(),
        count(&|r| names_account(&r.text)),
        securities.len(),
        securities.iter().filter(|r| ISIN.is_match(&r.text)).count(),
        securities.iter().filter(|r| names_account(&r.text)).count(),
        rows.is_sorted_by(|a, b| a.date >= b.date),
        has_more_pages(html),
    )
}

/// The download link of a row: the link named "Download", else one marked
/// `data-no-busy-indicator` (the bank's file links).
fn download_href(segment: &str) -> Option<String> {
    let links: Vec<(Vec<(String, String)>, String)> = LINK
        .captures_iter(segment)
        .map(|l| (attrs(&l[1]), text(&l[2])))
        .collect();
    let usable = |a: &[(String, String)]| {
        attr(a, "href")
            .map(str::trim)
            .filter(|h| !h.is_empty() && !h.starts_with('#') && !h.starts_with("javascript:"))
            .map(str::to_string)
    };
    links
        .iter()
        .find(|(a, t)| {
            t.to_lowercase().contains("download")
                || attr(a, "title").is_some_and(|t| t.to_lowercase().contains("download"))
        })
        .and_then(|(a, _)| usable(a))
        .or_else(|| {
            links
                .iter()
                .find(|(a, _)| attr(a, "data-no-busy-indicator").is_some())
                .and_then(|(a, _)| usable(a))
        })
}

/// Stable key of a document: its date and the row's text, hashed.
fn row_key(date: &str, row_text: &str) -> String {
    let mut h = Sha256::new();
    h.update(date.as_bytes());
    h.update(b"\n");
    h.update(row_text.to_lowercase().as_bytes());
    let digest = h.finalize();
    digest[..12].iter().map(|b| format!("{b:02x}")).collect()
}

/// Document kinds of the Post-Box: (word in the row, GiroCrab type, title).
const KINDS: &[(&str, &str, &str)] = &[
    ("kontoauszug", "kontoauszug", "Kontoauszug"),
    ("rechnungsabschluss", "kontoauszug", "Rechnungsabschluss"),
    (
        "jahressteuerbescheinigung",
        "steuer",
        "Jahressteuerbescheinigung",
    ),
    ("steuer", "steuer", "Steuerdokument"),
    // before "abrechnung", which "Kreditkartenabrechnung" contains
    ("kreditkarte", "kontoauszug", "Kreditkartenabrechnung"),
    ("ertragsabrechnung", "abrechnung", "Ertragsabrechnung"),
    ("dividende", "abrechnung", "Dividendengutschrift"),
    ("vorabpauschale", "abrechnung", "Vorabpauschale"),
    ("abrechnung", "abrechnung", "Abrechnung"),
    ("depotauszug", "postbox", "Depotauszug"),
];

/// (GiroCrab document type, title) of a row.
fn kind_of(row_text: &str) -> (&'static str, String) {
    let t = row_text.to_lowercase();
    KINDS.iter().find(|(word, _, _)| t.contains(word)).map_or(
        ("postbox", tr("Dokument aus der Post-Box").into()),
        |(_, ty, title)| (*ty, (*title).to_string()),
    )
}

fn is_securities(row_text: &str) -> bool {
    let t = row_text.to_lowercase();
    [
        "wertpapier",
        "depot",
        "ertrag",
        "dividende",
        "vorabpauschale",
        "fonds",
        "isin",
    ]
    .iter()
    .any(|w| t.contains(w))
}

/// The entry of a row in the listing (`box` = index of its Post-Box).
fn entry(row: &Row, boxno: usize) -> Value {
    let (doc_type, title) = kind_of(&row.text);
    json!({
        "key": row.key,
        "box": boxno,
        "href": row.href,
        "date": row.date,
        "text": row.text,
        "type": doc_type,
        "title": title,
        "unread": row.unread,
    })
}

/// A listed document without its bytes.
fn stub(entry: &Value) -> Option<RemoteDocument> {
    let key = entry["key"].as_str().filter(|s| !s.is_empty())?;
    let date = entry["date"].as_str().unwrap_or_default();
    let title = entry["title"].as_str().unwrap_or_default();
    Some(RemoteDocument {
        account_ref: String::new(),
        booking_external_id: None,
        title: title.to_string(),
        doc_type: entry["type"].as_str().unwrap_or("postbox").to_string(),
        mime_type: "application/pdf".into(),
        file_name: default_file_name(title, date),
        bytes: Vec::new(),
        source_url: format!("{SOURCE_PREFIX}{key}"),
        date: date.to_string(),
        delivered: String::new(),
    })
}

fn default_file_name(title: &str, date: &str) -> String {
    let t: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    format!("ING_{t}_{date}.pdf")
}

/// The file name in a `Content-Disposition` header, made safe.
fn disposition_file_name(header: &str) -> Option<String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)filename\*?\s*=\s*(?:UTF-8'')?"?([^";]+)"?"#).expect("valid regex")
    });
    let raw = RE.captures(header)?.get(1)?.as_str().trim();
    let name: String = raw
        .replace("%20", " ")
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| {
            if matches!(c, '/' | '\\' | ':') {
                '-'
            } else {
                c
            }
        })
        .collect();
    let name = name.trim().trim_start_matches('.').to_string();
    (!name.is_empty() && name.to_lowercase().ends_with(".pdf")).then_some(name)
}

// ------------------------------------------------------------------ session

/// An answer of the online banking after all redirects.
struct Answer {
    url: Url,
    status: u16,
    content_type: String,
    disposition: String,
    body: Vec<u8>,
}

impl Answer {
    fn html(&self) -> String {
        crate::text::decode_bank_bytes(&self.body)
    }
}

pub(crate) struct IngPostbox {
    client: Option<reqwest::Client>,
    /// The page the last relative link belongs to.
    page: Option<Url>,
    poll: Option<(Url, String)>,
    polls: u32,
    started: Option<Instant>,
    challenge: Option<Challenge>,
    /// Keys of the documents already stored for this login.
    known: HashSet<String>,
    /// Listed entries by `source_url`, for [`assign`](PostboxSource::assign).
    listed: HashMap<String, Value>,
    /// The Post-Boxes: `None` = the one the Post-Box link opens, else a chip link.
    box_count: usize,
    /// The window of the listing, to reopen a Post-Box with the same rows.
    since: String,
    /// The Post-Box open in the session and its download links by key.
    current_box: Option<usize>,
    links: HashMap<String, Url>,
    /// The Post-Box link of the account overview, resolved against that page.
    entry_url: Option<Url>,
    /// Access number of the login; goes (hashed) into keys that name no account.
    login: String,
    /// Set once the user cancels the sync: no further download (each marks a document read).
    cancelled: super::CancelFlag,
    logged_in: bool,
    /// `list` had to leave something out (a Post-Box, a row without a date): what it
    /// returned is loaded, and the fetch stays due.
    listing_partial: bool,
}

impl IngPostbox {
    pub(crate) fn new(known: HashSet<String>) -> Self {
        Self {
            client: None,
            page: None,
            poll: None,
            polls: 0,
            started: None,
            challenge: None,
            known,
            listed: HashMap::new(),
            box_count: 0,
            since: String::new(),
            current_box: None,
            links: HashMap::new(),
            entry_url: None,
            login: String::new(),
            cancelled: Default::default(),
            logged_in: false,
            listing_partial: false,
        }
    }

    fn incomplete(why: impl Into<String>) -> CoreError {
        let why = why.into();
        Self::log(&format!("listing incomplete ({why})"));
        CoreError::Protocol {
            message: "ing postbox: listing incomplete".into(),
        }
    }

    /// The usable Post-Boxes, and whether none had to be left out (more than
    /// [`MAX_BOXES`], or a link that does not resolve).
    fn usable_chips(
        found: Vec<(String, String)>,
        resolve: impl Fn(&str) -> CoreResult<Url>,
    ) -> (Vec<(Url, String)>, bool) {
        let total = found.len();
        let chips: Vec<_> = found
            .into_iter()
            .take(MAX_BOXES)
            .filter_map(|(h, label)| Some((resolve(&h).ok()?, label)))
            .collect();
        let all = chips.len() == total;
        (chips, all)
    }

    fn log(msg: &str) {
        crate::depot_debug::log(&format!("ing postbox: {msg}"));
        // the manual `live` test shows its steps with --nocapture
        #[cfg(test)]
        println!("  [log] {msg}");
    }

    fn client(&self) -> CoreResult<&reqwest::Client> {
        self.client.as_ref().ok_or(CoreError::SessionClosed)
    }

    fn resolve(&self, href: &str) -> CoreResult<Url> {
        let base = self
            .page
            .clone()
            .unwrap_or_else(|| Url::parse(BANKING).expect("valid base"));
        let url = base.join(href.trim()).map_err(|_| unknown_page())?;
        if allowed(&url) {
            Ok(url)
        } else {
            Err(unknown_page())
        }
    }

    /// A request with redirects followed by hand, only between ING's hosts. A
    /// redirect after a POST continues as GET (the body is never sent again).
    /// `ajax` = the `Wicket-Ajax-BaseURL` of the page the request comes from.
    async fn send(
        &self,
        method: Method,
        url: Url,
        form: Option<&[(String, String)]>,
        ajax: Option<&str>,
    ) -> CoreResult<Answer> {
        let mut method = method;
        let mut url = url;
        let mut form = form;
        let mut seen: HashMap<String, u32> = HashMap::new();
        for _ in 0..MAX_REDIRECTS {
            let n = seen.entry(url.as_str().to_string()).or_default();
            *n += 1;
            if *n >= 3 {
                Self::log(&format!("redirect loop at {}", url.path()));
                return Err(CoreError::Protocol {
                    message: "ing postbox: redirect loop".into(),
                });
            }
            if !allowed(&url) {
                Self::log(&format!(
                    "not following to {} (outside the banking)",
                    url.host_str().unwrap_or_default()
                ));
                return Err(unknown_page());
            }
            let mut req = self
                .client()?
                .request(method.clone(), url.clone())
                .header("Accept-Language", "de-DE,de;q=0.9");
            // what a browser sends: the page the request comes from, and for a
            // form its origin (Wicket and the bank's firewall refuse POSTs without)
            let from = self.page.as_ref();
            if let Some(page) = from {
                req = req.header("Referer", page.as_str());
            }
            let site = match from {
                Some(p) if p.host_str() == url.host_str() => "same-origin",
                Some(_) => "same-site",
                None => "none",
            };
            req = req.header("Sec-Fetch-Site", site);
            if method == Method::POST
                && let Some(host) = url.host_str()
            {
                req = req.header("Origin", format!("{}://{host}", url.scheme()));
            }
            if let Some(base) = ajax {
                req = req
                    .header("Wicket-Ajax", "true")
                    .header("Wicket-Ajax-BaseURL", base)
                    .header("X-Requested-With", "XMLHttpRequest")
                    .header("Accept", "text/xml")
                    .header("Sec-Fetch-Mode", "cors")
                    .header("Sec-Fetch-Dest", "empty");
            } else {
                req = req
                    .header(
                        "Accept",
                        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                    )
                    .header("Sec-Fetch-Mode", "navigate")
                    .header("Sec-Fetch-Dest", "document");
                if method == Method::POST {
                    req = req.header("Sec-Fetch-User", "?1");
                }
            }
            if let Some(f) = form {
                req = req.form(f);
            }
            let resp = req.send().await?;
            let status = resp.status();
            if status.is_redirection()
                && let Some(loc) = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|h| h.to_str().ok())
            {
                let next = url.join(loc).map_err(|_| unknown_page())?;
                Self::log(&format!(
                    "{} {}{} HTTP {} -> {}{}",
                    method,
                    url.host_str().unwrap_or_default(),
                    url.path(),
                    status.as_u16(),
                    next.host_str().unwrap_or_default(),
                    next.path()
                ));
                url = next;
                method = Method::GET;
                form = None;
                continue;
            }
            let header = |name: reqwest::header::HeaderName| {
                resp.headers()
                    .get(name)
                    .and_then(|h| h.to_str().ok())
                    .unwrap_or_default()
                    .to_string()
            };
            let content_type = header(reqwest::header::CONTENT_TYPE);
            let disposition = header(reqwest::header::CONTENT_DISPOSITION);
            let final_url = resp.url().clone();
            let body = read_body_limited(resp, MAX_DOC_BYTES).await?;
            return Ok(Answer {
                url: final_url,
                status: status.as_u16(),
                content_type,
                disposition,
                body,
            });
        }
        Err(CoreError::Protocol {
            message: "ing postbox: too many redirects".into(),
        })
    }

    /// GET a page and make it the base of the next relative links.
    async fn open(&mut self, url: Url) -> CoreResult<(Url, String)> {
        let a = self.send(Method::GET, url, None, None).await?;
        let html = a.html();
        Self::log(&format!("GET {} HTTP {}", a.url.path(), a.status));
        self.page = Some(a.url.clone());
        Ok((a.url, html))
    }

    fn approval(&self) -> Challenge {
        Challenge {
            kind: ChallengeKind::DecoupledPush,
            title: tr("In der ING App freigeben").into(),
            message: tr(
                "Öffnen Sie die ING App und bestätigen Sie die Anmeldung. GiroCrab lädt danach die Dokumente aus der Post-Box.",
            )
            .into(),
            method_name: METHOD_APP.into(),
            redirect_url: None,
            image: None,
            expires_in_seconds: Some(APPROVAL_TIMEOUT.as_secs() as u32),
            poll_interval_seconds: 2,
        }
    }

    /// After the approval: through the checks after the login to the account
    /// overview. Never answers a page that asks for consent.
    async fn complete_login(&mut self, mut url: Url, mut html: String) -> CoreResult<Phase> {
        let mut waited = 0;
        for _ in 0..16 {
            let host = url.host_str().unwrap_or_default();
            let path = url.path().to_string();
            // the bank runs its checks after the login while this page shows; a browser
            // reloads it until it moves on by itself
            if host == "banking.ing.de" && path.starts_with("/app/postlogin/wait") && waited < 10 {
                waited += 1;
                Self::log(&format!("post-login wait page: {}", page_shape(&html)));
                tokio::time::sleep(Duration::from_millis(1500)).await;
                (url, html) = self.open(url.clone()).await?;
                continue;
            }
            if host == "banking.ing.de" && path.starts_with("/app/postlogin") {
                if path.starts_with("/app/postlogin/process") {
                    break; // still there after processing: something waits for the user
                }
                Self::log(&format!("post-login page: {}", page_shape(&html)));
                (url, html) = self.open(self.resolve("/app/postlogin/process")?).await?;
                continue;
            }
            if host == "banking.ing.de" && path.starts_with("/app/") && !path.contains("login") {
                self.logged_in = true;
                self.page = Some(url.clone());
                self.entry_url = postbox_link(&html).and_then(|h| self.resolve(&h).ok());
                Self::log("signed in");
                return Ok(Phase::Ready);
            }
            break;
        }
        Self::log(&format!("login ended on {}", url.path()));
        Err(CoreError::Authentication {
            message: tr(
                "Die ING zeigt nach der Anmeldung einen Hinweis, den GiroCrab nicht bestätigen darf. Bitte einmal im Browser im Online-Banking anmelden und danach erneut abrufen.",
            )
            .into(),
        })
    }

    /// Reads the Post-Box entry page and its chips. A Post-Box that has to be left
    /// out makes the listing partial.
    async fn load_chips(&mut self) -> CoreResult<(Url, String, Vec<(Url, String)>)> {
        // Wicket links belong to the page that rendered them, so always fetch it fresh
        let start = match &self.entry_url {
            Some(url) => url.clone(),
            None => self.resolve(POSTBOX)?,
        };
        let (url, html) = self.open(start).await?;
        if url.host_str() != Some("banking.ing.de") || !url.path().contains("postbox") {
            Self::log(&format!("post-box link ended on {}", url.path()));
            return Err(unknown_page());
        }
        let (chips, all) = Self::usable_chips(postbox_chips(&html), |h| self.resolve(h));
        if !all {
            Self::log("listing incomplete (post-box left out)");
            self.listing_partial = true;
        }
        if self.box_count == 0 {
            self.box_count = chips.len().max(1);
            Self::log(&format!("{} post-box(es)", self.box_count));
        }
        Ok((url, html, chips))
    }

    /// Opens Post-Box `boxno`, sets the time range and returns its rows.
    async fn open_box(&mut self, boxno: usize, since: &str) -> CoreResult<Vec<Row>> {
        // the links of the box read before belong to a page left now
        self.current_box = None;
        self.links.clear();
        let (entry_page, entry_html, chips) = self.load_chips().await?;
        let scope = if !chips.is_empty() {
            box_scope(&self.login, &chips, boxno).ok_or_else(unknown_page)?
        } else if boxno == 0 {
            self.login.clone()
        } else {
            return Err(unknown_page());
        };
        let (url, html) = if !chips.is_empty() {
            let (target, _) = chips.get(boxno).ok_or_else(unknown_page)?;
            self.open(target.clone()).await?
        } else {
            (entry_page, entry_html)
        };
        let mut rows = parse_rows(&html);
        // The page shows its default period. Without the period that covers `since` the
        // listing would be incomplete and still count as done: then it fails instead,
        // and the Post-Box stays due.
        if let Some((name, id, options)) = range_select(&html) {
            let value = range_for(since, crate::dates::today(), &options)
                .ok_or_else(|| Self::incomplete("no matching option"))?;
            let ajax = ajax_url_for(&html, &id).ok_or_else(|| Self::incomplete("no Ajax URL"))?;
            let ajax = self.resolve(&ajax)?;
            let form = [(name, value.clone())];
            let a = self
                .send(Method::POST, ajax, Some(&form), Some(&wicket_base(&url)))
                .await
                .map_err(|_| Self::incomplete(format!("{value} request failed")))?;
            let fragment = ajax_components(&a.html());
            if a.status != 200 || fragment.is_empty() {
                return Err(Self::incomplete(format!("{value} HTTP {}", a.status)));
            }
            let (updated, undated) = read_rows(&fragment);
            Self::log(&format!("page: {}", listing_shape(&html, &rows)));
            Self::log(&format!("{value}: {}", listing_shape(&fragment, &updated)));
            if let Some(why) = incomplete_listing(&rows, &updated, &fragment, since) {
                return Err(Self::incomplete(why));
            }
            if undated > 0 {
                Self::log(&format!(
                    "listing incomplete ({undated} rows without a date)"
                ));
                self.listing_partial = true;
            }
            rows = updated;
        } else {
            // the page's default period may be shorter than the one asked for
            Self::log("range not set (no period select)");
            return Err(CoreError::Protocol {
                message: "ing postbox: period not set".into(),
            });
        }
        unique_keys(&mut rows, &scope);
        self.current_box = Some(boxno);
        self.links.clear();
        for r in &rows {
            if let Ok(u) = self.resolve(&r.href) {
                self.links.insert(r.key.clone(), u);
            }
        }
        Ok(rows)
    }

    async fn entries_since(&mut self, since: &str) -> CoreResult<Vec<Value>> {
        self.since = since.to_string();
        self.listing_partial = false;
        // Read the chips once so every Post-Box is checked even if one fails.
        self.load_chips().await?;
        let count = self.box_count;
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let (mut listed, mut known, mut failed) = (0usize, 0usize, 0usize);
        for boxno in 0..count {
            let rows = match self.open_box(boxno, since).await {
                Ok(rows) => rows,
                Err(e) if failed + 1 == count => return Err(e), // none could be read
                Err(e) => {
                    failed += 1;
                    Self::log(&format!(
                        "post-box {boxno} failed ({})",
                        e.to_string().chars().take(80).collect::<String>()
                    ));
                    continue;
                }
            };
            for r in rows {
                if !since.is_empty() && r.date.as_str() < since {
                    continue;
                }
                listed += 1;
                if !seen.insert(r.key.clone()) {
                    continue; // a joint document in two Post-Boxes
                }
                if self.known.contains(&r.key) {
                    known += 1;
                } else {
                    let mut e = entry(&r, boxno);
                    if let Some(u) = self.links.get(&r.key) {
                        e["href"] = json!(u.as_str());
                    }
                    out.push(e);
                }
            }
        }
        if failed > 0 {
            self.listing_partial = true;
        }
        Self::log(&format!(
            "{listed} listed since '{since}' in {} post-box(es), {known} already stored, {} to download, {failed} failed",
            self.box_count,
            out.len()
        ));
        Ok(out)
    }

    async fn download_once(&mut self, entry: &Value) -> Result<RemoteDocument, String> {
        let boxno = entry["box"].as_u64().unwrap_or(0) as usize;
        let key = entry["key"].as_str().unwrap_or_default().to_string();
        if self.current_box != Some(boxno) {
            // the links of another Post-Box belong to its own page
            let since = self.since.clone();
            self.open_box(boxno, &since)
                .await
                .map_err(|_| "reopen".to_string())?;
            if self.cancelled.is_set() {
                return Err("cancelled".to_string());
            }
        }
        let url = match self.links.get(&key) {
            Some(u) => u.clone(),
            None => self
                .resolve(entry["href"].as_str().unwrap_or_default())
                .map_err(|_| "no link".to_string())?,
        };
        let a = self
            .send(Method::GET, url, None, None)
            .await
            .map_err(|_| "network".to_string())?;
        let pdf = a.content_type.to_lowercase().contains("pdf") || a.body.starts_with(b"%PDF-");
        if a.status != 200 || !pdf || !a.body.starts_with(b"%PDF-") {
            return Err(format!("HTTP {}", a.status));
        }
        let mut doc = stub(entry).ok_or_else(|| "entry".to_string())?;
        if let Some(name) = disposition_file_name(&a.disposition) {
            doc.file_name = name;
        }
        doc.bytes = a.body;
        Ok(doc)
    }
}

/// Words of titles and headings that may go into the debug log.
const HEADING_WORDS: &[&str] = &[
    "log-in",
    "login",
    "anmeld",
    "bestätigen",
    "freigabe",
    "post-box",
    "banking",
    "fehler",
    "gesperrt",
    "abgelaufen",
    "wartung",
    "hinweis",
    "sicherheit",
    "einwilligung",
    "zustimm",
    "geschäftsbedingungen",
    "bitte warten",
];

/// The structure of a page for the debug log, without its content: known words of the title and
/// headings, the names of form fields and buttons, and the paths of the Wicket
/// Ajax calls and script URLs with every parameter value masked.
fn page_shape(html: &str) -> String {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<(title|h1|h2)\b[^>]*>(.*?)</(?:title|h1|h2)\s*>").expect("valid regex")
    });
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?is)<(?:input|button|select|form)\b[^>]*\b(?:name|id)\s*=\s*["']([^"']+)["']"#,
        )
        .expect("valid regex")
    });
    static AJAX_URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)["'](\.?/?[a-z0-9_./-]*\?[^"'\s<>]{1,300})["']"#).expect("valid regex")
    });
    let mask = |u: &str| -> String {
        let u = unescape_js(u);
        let (path, query) = u.split_once('?').unwrap_or((&u, ""));
        let keys: Vec<String> = query
            .split('&')
            .map(|kv| {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                // Wicket puts the component path in the key (`1-1.0-auth-status`): keep it,
                // but only letters, digits and separators; values are never kept
                let k: String = k
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || "-_.:".contains(*c))
                    .take(80)
                    .collect();
                if v.is_empty() { k } else { format!("{k}=…") }
            })
            .collect();
        format!("{path}?{}", keys.join("&"))
    };
    // a heading can greet the user by name: only known words of it are kept
    let heads: Vec<String> = HEAD
        .captures_iter(html)
        .map(|c| text(&c[2]).to_lowercase())
        .filter(|t| !t.trim().is_empty())
        .take(6)
        .map(|t| {
            let known: Vec<&str> = HEADING_WORDS
                .iter()
                .copied()
                .filter(|w| t.contains(w))
                .collect();
            if known.is_empty() {
                "…".into()
            } else {
                known.join("+")
            }
        })
        .collect();
    let mut names: Vec<String> = NAME
        .captures_iter(html)
        .map(|c| c[1].chars().take(60).collect())
        .collect();
    names.dedup();
    names.truncate(40);
    let plain = html.replace("\\/", "/");
    let mut urls: Vec<String> = AJAX_URL
        .captures_iter(&plain)
        .map(|c| mask(&c[1]))
        .filter(|u| !u.starts_with("http") || HOSTS.iter().any(|h| u.contains(h)))
        .collect();
    urls.sort();
    urls.dedup();
    urls.truncate(30);
    let lower = html.to_lowercase();
    let markers: Vec<&str> = [
        "userinteraction",
        "wicket.timer",
        "ajaxtimer",
        "setinterval",
        "settimeout",
        "pushtan",
        "apptan",
        "photo",
        "diba",
        "freigabe",
        "bestätig",
        "fehler",
        "error",
        "captcha",
    ]
    .into_iter()
    .filter(|m| lower.contains(m))
    .collect();
    format!(
        "{} bytes, wicket.ajax {}x, markers {markers:?}, headings {heads:?}, names {names:?}, urls {urls:?}",
        html.len(),
        html.matches("Wicket.Ajax").count()
    )
}

fn unknown_page() -> CoreError {
    CoreError::Protocol {
        message: tr("ING: Die Seite der Post-Box wurde nicht erkannt.").into(),
    }
}

#[async_trait]
impl PostboxSource for IngPostbox {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        *self = Self::new(std::mem::take(&mut self.known));
        self.cancelled = ctx.cancelled.clone();
        self.login = ctx.login_name.trim().to_string();
        self.client = Some(
            client_builder(Duration::from_secs(60))
                .user_agent(BROWSER_UA)
                .cookie_store(true)
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        );
        let (url, html) = self.open(self.resolve(START)?).await?;
        let user: String = ctx
            .login_name
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let Some((action, fields)) = login_form(&html, &user, ctx.secret.expose()) else {
            Self::log(&format!(
                "no login form on {}: {}",
                url.path(),
                page_shape(&html)
            ));
            return Err(unknown_page());
        };
        Self::log(&format!(
            "login form: action {}, fields {:?}",
            action.split('?').next().unwrap_or_default(),
            fields.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>()
        ));
        let action = self.resolve(&action)?;
        if action.host_str() != Some("access.ing.de") {
            return Err(unknown_page());
        }
        let a = self.send(Method::POST, action, Some(&fields), None).await?;
        let html = a.html();
        self.page = Some(a.url.clone());
        Self::log(&format!("login POST -> {} HTTP {}", a.url.path(), a.status));
        if a.status >= 400 {
            Self::log(&format!("login refused: {}", page_shape(&html)));
        }
        if let Some(poll) = approval_poll_url(&html) {
            let poll = self.resolve(&poll)?;
            self.poll = Some((poll, wicket_base(&a.url)));
            self.started = Some(Instant::now());
            let c = self.approval();
            self.challenge = Some(c.clone());
            return Ok(Phase::Challenge(c));
        }
        if html.contains("view:alias:alias") {
            return Err(CoreError::Authentication {
                message: tr(
                    "Die ING hat die Anmeldung zur Post-Box abgelehnt. Bitte Zugangsnummer und PIN prüfen.",
                )
                .into(),
            });
        }
        if a.url.host_str() == Some("banking.ing.de") {
            return self.complete_login(a.url, html).await;
        }
        Self::log(&format!("unknown page after login: {}", page_shape(&html)));
        Err(CoreError::Authentication {
            message: tr(
                "Die ING verlangt eine Freigabe, die GiroCrab für die Post-Box nicht unterstützt. Bitte die Freigabe mit der ING App einrichten.",
            )
            .into(),
        })
    }

    async fn respond(&mut self, _ctx: &ConnectContext, r: ChallengeResponse) -> CoreResult<Phase> {
        if !matches!(r, ChallengeResponse::Poll) {
            return Ok(Phase::Pending(
                self.challenge.clone().unwrap_or_else(|| self.approval()),
            ));
        }
        if self.started.is_none_or(|s| s.elapsed() > APPROVAL_TIMEOUT) {
            return Err(CoreError::Authentication {
                message: tr("Die Freigabe in der ING App ist abgelaufen.").into(),
            });
        }
        let Some((poll, base)) = self.poll.clone() else {
            return Err(CoreError::SessionClosed);
        };
        let mut url = poll;
        url.query_pairs_mut()
            .append_pair("_", &crate::dates::now_ms().to_string());
        let a = self.send(Method::GET, url, None, Some(&base)).await?;
        if a.status >= 400 {
            Self::log(&format!("approval status HTTP {}", a.status));
            return Err(CoreError::Authentication {
                message: tr("Die Anmeldung zur Post-Box wurde in der ING App nicht freigegeben.")
                    .into(),
            });
        }
        let answer = a.html();
        if self.polls == 0 || self.polls.is_multiple_of(20) {
            Self::log(&format!(
                "approval poll {}: HTTP {}, {} bytes, redirect {}, components {}, evaluate {}",
                self.polls,
                a.status,
                answer.len(),
                answer.contains("<redirect"),
                answer.matches("<component").count(),
                answer.matches("<evaluate").count(),
            ));
        }
        self.polls += 1;
        let Some(redirect) = ajax_redirect(&answer) else {
            return Ok(Phase::Pending(
                self.challenge.clone().unwrap_or_else(|| self.approval()),
            ));
        };
        Self::log("approval granted");
        let target = self.resolve(&redirect)?;
        let done = async {
            let (url, html) = self.open(target).await?;
            self.complete_login(url, html).await
        };
        done.await.map_err(super::after_approval_error)
    }

    async fn list(&mut self, since: &str) -> Option<Vec<Value>> {
        if !self.logged_in {
            return None;
        }
        match self.entries_since(since).await {
            Ok(list) => {
                for e in &list {
                    if let Some(d) = stub(e) {
                        self.listed.insert(d.source_url, e.clone());
                    }
                }
                Some(list)
            }
            Err(e) => {
                Self::log(&format!(
                    "listing failed ({})",
                    e.to_string().chars().take(80).collect::<String>()
                ));
                None
            }
        }
    }

    async fn download(&mut self, _ctx: &ConnectContext, entry: &Value) -> Option<RemoteDocument> {
        for attempt in 0..2u64 {
            if self.cancelled.is_set() {
                Self::log("cancelled: no further download");
                return None;
            }
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if self.cancelled.is_set() {
                    return None;
                }
            }
            match self.download_once(entry).await {
                Ok(doc) => return Some(doc),
                Err(why) => {
                    Self::log(&format!("download failed ({why}), attempt {}", attempt + 1));
                    if why.starts_with("HTTP 4") {
                        break;
                    }
                }
            }
        }
        None
    }

    fn stub(&self, entry: &Value) -> Option<RemoteDocument> {
        stub(entry)
    }

    fn listing_incomplete(&self) -> bool {
        self.listing_partial
    }

    async fn finish(&mut self, _ctx: &ConnectContext) {
        if self.logged_in
            && let Ok(url) = self.resolve(LOGOUT)
            && let Ok(a) = self.send(Method::GET, url, None, None).await
        {
            Self::log(&format!("logout HTTP {}", a.status));
        }
        self.logged_in = false;
        self.client = None;
        self.links.clear();
    }

    fn label(&self) -> String {
        tr("Post-Box").into()
    }

    /// The account whose IBAN or number is in the row (or else in the PDF
    /// text); securities documents go to the depot, or the login's only one.
    fn assign<'a>(
        &self,
        doc: &RemoteDocument,
        accounts: &[&'a RemoteAccount],
    ) -> Option<&'a RemoteAccount> {
        let row = self
            .listed
            .get(&doc.source_url)
            .and_then(|e| e["text"].as_str())
            .unwrap_or_default();
        // `assign_account` sends a securities document to the depot by words of its title;
        // a generic title ("Abrechnung") needs the row's classification
        let securities = is_securities(row) && doc.doc_type != "kontoauszug";
        let title = if securities {
            format!("{} Wertpapier", doc.title)
        } else {
            doc.title.clone()
        };
        // a row naming several depots is ambiguous, one naming no known depot but another
        // number belongs to a depot GiroCrab does not have: neither the PDF text nor the
        // only-depot rule may then pick an account (least of all the clearing account)
        let mut pdf = None;
        if securities {
            match named_depots(row, accounts).as_slice() {
                [depot] => return Some(depot),
                [_, _, ..] => return None,
                [] if names_unknown_account(row, accounts) => return None,
                [] => {}
            }
            // the PDF decides before the only-depot rule, by the same measure
            let text = pdf.insert(crate::documents::extract_pdf_text(&doc.bytes));
            match named_depots(text, accounts).as_slice() {
                [depot] => return Some(depot),
                [_, _, ..] => return None,
                [] if names_a_depot_number(text) => return None,
                [] => {}
            }
        }
        assign_account(&title, row, accounts)
            .or_else(|| {
                let pdf = pdf.unwrap_or_else(|| crate::documents::extract_pdf_text(&doc.bytes));
                assign_account(&title, &pdf, accounts)
            })
            .or_else(|| only_depot(securities, accounts))
    }
}

/// The depots among `accounts` that `text` names.
fn named_depots<'a>(text: &str, accounts: &[&'a RemoteAccount]) -> Vec<&'a RemoteAccount> {
    named_accounts(text, accounts)
        .into_iter()
        .map(|(a, _)| a)
        .filter(|a| a.kind == AccountKind::Brokerage)
        .collect()
}

/// Does a PDF's text give a depot number ("Depotnummer: 8001234567")? Other long numbers
/// (order, tax or phone numbers) are common in there and say nothing about the depot.
fn names_a_depot_number(text: &str) -> bool {
    static DEPOT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)depot(?:[-\s]*(?:konto)?[-\s]*(?:nummer|nr\b\.?)|[-\s]*konto)?[\s:]*\d{10}",
        )
        .expect("valid regex")
    });
    DEPOT.is_match(text)
}

/// The login's only depot, for a securities document that names no account.
fn only_depot<'a>(securities: bool, accounts: &[&'a RemoteAccount]) -> Option<&'a RemoteAccount> {
    if !securities {
        return None;
    }
    let mut depots = accounts
        .iter()
        .copied()
        .filter(|a| a.kind == AccountKind::Brokerage);
    match (depots.next(), depots.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
