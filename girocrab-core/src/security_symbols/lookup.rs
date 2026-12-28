//! Finds the ticker symbol of an ISIN, only on the user's click („Ermitteln“).
//!
//! OpenFIGI names the venues a security trades on; ticker plus venue suffix is the symbol as Yahoo
//! writes it, and Yahoo's chart must confirm that it trades in the currency of the position. When
//! OpenFIGI does not answer or knows no such listing, Yahoo's search is asked instead (at most
//! three more requests), and only hits whose name fits the position count. Neither redirects nor
//! retries are followed, so these limits hold. Nothing is stored: the user saves the proposal.
//! Sent are the ISIN and then the tickers found, never names, amounts or holdings.
//! The answers are untrusted (size-limited, odd symbols dropped); errors never name the ISIN.

use std::time::Duration;

use serde_json::{Value, json};

use super::{SecuritySymbolHit, symbol_ok, valid_isin};
use crate::connectors::{BROWSER_UA, client_builder, read_body_limited};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;

const MAX_BYTES: usize = 512 * 1024;
/// Listings whose chart is checked at most, per source (one request each).
const MAX_CHECKS: usize = 2;

/// OpenFIGI venue code → Yahoo suffix, the preferred venues first (Xetra, German, other).
const VENUES: [(&str, &str); 19] = [
    ("GY", ".DE"),
    ("GR", ".DE"),
    ("GF", ".F"),
    ("GS", ".SG"),
    ("GD", ".DU"),
    ("GH", ".HM"),
    ("GM", ".MU"),
    ("GB", ".BE"),
    ("NA", ".AS"),
    ("FP", ".PA"),
    ("IM", ".MI"),
    ("SW", ".SW"),
    ("AV", ".VI"),
    ("SM", ".MC"),
    ("UN", ""),
    ("UW", ""),
    ("UQ", ""),
    ("UA", ""),
    ("UP", ""),
];

pub(super) struct Endpoints<'a> {
    pub figi: &'a str,
    pub search: &'a str,
    pub chart: &'a str,
}

const LIVE: Endpoints<'static> = Endpoints {
    figi: "https://api.openfigi.com/v3/mapping",
    search: "https://query2.finance.yahoo.com/v1/finance/search",
    chart: "https://query1.finance.yahoo.com/v8/finance/chart",
};

/// The currency the suffix of a symbol stands for; empty where it does not tell (London lists in
/// GBP and USD). A symbol without suffix is a US listing.
fn suffix_currency(symbol: &str) -> &'static str {
    let Some((_, suffix)) = symbol.rsplit_once('.') else {
        return "USD";
    };
    match suffix {
        "DE" | "F" | "SG" | "DU" | "HM" | "MU" | "BE" | "HA" | "AS" | "PA" | "MI" | "VI" | "MC" => {
            "EUR"
        }
        "SW" => "CHF",
        "L" => "",
        _ => "?",
    }
}

/// The candidates worth a chart request for a position in `want`, best first.
fn shortlist(mut symbols: Vec<String>, want: &str) -> Vec<String> {
    let rank = |s: &str| {
        let suffix = s.rfind('.').map_or("", |i| &s[i..]);
        VENUES.iter().position(|v| v.1 == suffix).unwrap_or(99)
    };
    // an unknown suffix (`?`) may well list in `want`: the chart decides
    symbols.retain(|s| [want, "", "?"].contains(&suffix_currency(s)));
    symbols.sort_by_key(|s| (suffix_currency(s) != want, rank(s)));
    symbols.dedup();
    symbols.truncate(MAX_CHECKS);
    symbols
}

/// An ISO code in main units (London states pence as `GBp`); `None` for anything else.
fn main_currency(code: &str) -> Option<String> {
    let code = code.trim();
    if code == "GBp" {
        return Some("GBP".into());
    }
    (code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| code.to_ascii_uppercase())
}

/// Words of a security name that tell securities apart.
fn name_words(name: &str) -> Vec<String> {
    const COMMON: [&str; 14] = [
        "inc",
        "corp",
        "plc",
        "ltd",
        "etf",
        "ucits",
        "usd",
        "eur",
        "acc",
        "dist",
        "the",
        "registered",
        "shares",
        "namens",
    ];
    let mut words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !COMMON.contains(&w.as_str()))
        .collect();
    words.sort();
    words.dedup();
    words
}

/// Whether a search hit can be the position: both names have the same telling words. Anything
/// looser lets another fund of the same issuer and index family through.
fn name_fits(position: &[String], quote: &Value) -> bool {
    ["longname", "shortname"].iter().any(|key| {
        let theirs = name_words(quote[*key].as_str().unwrap_or_default());
        !position.is_empty() && theirs == position
    })
}

fn figi_symbols(body: &Value) -> Vec<String> {
    let data = body.pointer("/0/data").and_then(Value::as_array);
    data.into_iter()
        .flatten()
        .filter_map(|item| {
            let code = item.get("exchCode")?.as_str()?;
            let suffix = VENUES.iter().find(|v| v.0 == code)?.1;
            let ticker = item.get("ticker")?.as_str()?.replace('/', "-");
            let symbol = format!("{ticker}{suffix}").to_ascii_uppercase();
            (!ticker.is_empty() && symbol_ok(&symbol)).then_some(symbol)
        })
        .collect()
}

fn search_symbols(body: &Value, name: &str) -> Vec<String> {
    let position = name_words(name);
    let quotes = body.get("quotes").and_then(Value::as_array);
    quotes
        .into_iter()
        .flatten()
        .filter(|q| matches!(q["quoteType"].as_str(), Some("EQUITY" | "ETF")))
        .filter(|q| name_fits(&position, q))
        .filter_map(|q| Some(q.get("symbol")?.as_str()?.to_ascii_uppercase()))
        .filter(|s| symbol_ok(s))
        .collect()
}

fn unreachable_search() -> CoreError {
    CoreError::invalid(tr(
        "Die Symbolsuche ist nicht erreichbar. Bitte das Symbol selbst eintragen.",
    ))
}

async fn answer(request: reqwest::RequestBuilder) -> CoreResult<Value> {
    let response = request.send().await.map_err(|_| unreachable_search())?;
    if matches!(response.status().as_u16(), 403 | 429) {
        return Err(CoreError::invalid(tr(
            "Der Anbieter lehnt die Anfrage gerade ab (zu viele Anfragen). Bitte später erneut versuchen oder das Symbol selbst eintragen.",
        )));
    }
    if !response.status().is_success() {
        return Err(unreachable_search());
    }
    let body = read_body_limited(response, MAX_BYTES)
        .await
        .map_err(|_| unreachable_search())?;
    serde_json::from_slice(&body).map_err(|_| unreachable_search())
}

/// The first of `symbols` whose chart states the currency `want`.
async fn verified(
    client: &reqwest::Client,
    chart: &str,
    symbols: Vec<String>,
    want: &str,
) -> Option<SecuritySymbolHit> {
    for symbol in shortlist(symbols, want) {
        let request = client
            .get(format!("{chart}/{symbol}"))
            .header("User-Agent", BROWSER_UA)
            .query(&[("range", "5d"), ("interval", "1d")]);
        let Ok(body) = answer(request).await else {
            continue;
        };
        let meta = |k: &str| body["chart"]["result"][0]["meta"][k].as_str();
        if meta("currency").and_then(main_currency).as_deref() == Some(want) {
            let exchange = meta("exchangeName").filter(|e| symbol_ok(e));
            return Some(SecuritySymbolHit {
                exchange: exchange.unwrap_or_default().to_string(),
                currency: want.to_string(),
                symbol,
            });
        }
    }
    None
}

async fn find(
    client: &reqwest::Client,
    at: &Endpoints<'_>,
    isin: &str,
    name: &str,
    currency: &str,
) -> CoreResult<SecuritySymbolHit> {
    let isin = valid_isin(isin)?;
    let Some(want) = main_currency(currency) else {
        return Err(CoreError::invalid(tr(
            "Die Währung der Position ist unbekannt. Bitte das Symbol selbst eintragen.",
        )));
    };
    let mapping = client
        .post(at.figi)
        .json(&json!([{ "idType": "ID_ISIN", "idValue": isin }]));
    // any failure here just means: ask the search
    if let Ok(body) = answer(mapping).await
        && let Some(hit) = verified(client, at.chart, figi_symbols(&body), &want).await
    {
        return Ok(hit);
    }
    let search = client
        .get(at.search)
        .header("User-Agent", BROWSER_UA)
        .query(&[
            ("q", isin.as_str()),
            ("quotesCount", "15"),
            ("newsCount", "0"),
        ]);
    let symbols = search_symbols(&answer(search).await?, name);
    verified(client, at.chart, symbols, &want)
        .await
        .ok_or_else(|| {
            CoreError::invalid(tr(
                "Kein Symbol in der Währung der Position gefunden. Bitte das Symbol selbst eintragen.",
            ))
        })
}

/// One request per call: a followed redirect or a silent retry (also on a reused connection)
/// would exceed the promised number.
fn single_requests(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .pool_max_idle_per_host(0)
}

/// Proposes the symbol of `isin` in the currency of the position; `name` only checks the hits of
/// the search and is not sent. Stores nothing ([`crate::vault::Vault::set_found_security_symbol`]).
pub(crate) async fn lookup_security_symbol(
    isin: String,
    name: String,
    currency: String,
) -> CoreResult<SecuritySymbolHit> {
    let client = single_requests(client_builder(Duration::from_secs(15)))
        .build()
        .map_err(|_| unreachable_search())?;
    find(&client, &LIVE, &isin, &name, &currency).await
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    const IWDA: &str = "IE00B4L5Y983";
    const PM: &str = "US7181721090";
    const XEON: &str = "LU0290358497";

    /// Answers the next requests in turn and keeps what was sent.
    fn serve(answers: &[(u16, String)]) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (log, answers) = (sent.clone(), answers.to_vec());
        let base = url.clone();
        std::thread::spawn(move || {
            for (status, body) in answers {
                let (mut s, _) = listener.accept().unwrap();
                let mut buffer = [0u8; 4096];
                let n = s.read(&mut buffer).unwrap();
                log.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buffer[..n]).into_owned());
                let _ = write!(
                    s,
                    "HTTP/1.1 {status} X\r\nLocation: {base}/moved\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (url, sent)
    }

    fn figi(listings: &[(&str, &str)]) -> (u16, String) {
        let data: Vec<_> = listings
            .iter()
            .map(|(ticker, venue)| json!({ "ticker": ticker, "exchCode": venue }))
            .collect();
        (200, json!([{ "data": data }]).to_string())
    }

    fn chart(currency: &str) -> (u16, String) {
        let meta = json!({ "currency": currency, "exchangeName": "GER" });
        (
            200,
            json!({ "chart": { "result": [{ "meta": meta }] } }).to_string(),
        )
    }

    fn hits(found: &[(&str, &str)]) -> (u16, String) {
        let quotes: Vec<_> = found
            .iter()
            .map(|(symbol, name)| json!({ "symbol": symbol, "longname": name, "quoteType": "ETF" }))
            .collect();
        (200, json!({ "quotes": quotes }).to_string())
    }

    /// Looks `isin` up against a local server, with the client settings of the app.
    async fn look_up(
        isin: &str,
        name: &str,
        currency: &str,
        answers: &[(u16, String)],
    ) -> (CoreResult<String>, Vec<String>) {
        let (url, sent) = serve(answers);
        // a proxy from the environment would take the request instead of the local server
        let client = single_requests(reqwest::Client::builder().no_proxy())
            .build()
            .unwrap();
        let at = Endpoints {
            figi: &url,
            search: &url,
            chart: &url,
        };
        let result = find(&client, &at, isin, name, currency).await;
        let sent = sent.lock().unwrap().clone();
        (result.map(|hit| hit.symbol), sent)
    }

    const WORLD: &str = "iShares Core MSCI World UCITS ETF";

    #[tokio::test]
    async fn the_euro_listing_is_taken_and_only_isin_and_ticker_are_sent() {
        // London and Amsterdam come first in the answer, Xetra wins
        let listings = figi(&[("IWDA", "LN"), ("IWDA", "NA"), ("EUNL", "GY")]);
        let (found, sent) = look_up(IWDA, WORLD, "EUR", &[listings, chart("EUR")]).await;
        assert_eq!(found.unwrap(), "EUNL.DE");
        assert_eq!(sent.len(), 2);
        assert!(sent[0].contains(IWDA), "{}", sent[0]);
        assert!(sent[1].starts_with("GET /EUNL.DE?range=5d&interval=1d "));
        assert!(!sent[1].contains(IWDA));
        assert!(sent.iter().all(|r| !r.contains("MSCI")));
    }

    #[tokio::test]
    async fn the_currency_of_the_position_decides() {
        let listings = figi(&[("PM", "UN"), ("4I1", "GY")]);
        let answers = [listings.clone(), chart("EUR")];
        let (found, _) = look_up(PM, "Philip Morris", "EUR", &answers).await;
        assert_eq!(found.unwrap(), "4I1.DE");
        let (found, _) = look_up(PM, "Philip Morris", "USD", &[listings, chart("USD")]).await;
        assert_eq!(found.unwrap(), "PM");
    }

    #[tokio::test]
    async fn without_a_currency_nothing_is_asked() {
        let (found, sent) = look_up(IWDA, WORLD, "", &[]).await;
        assert!(found.unwrap_err().to_string().contains("unbekannt"));
        assert!(sent.is_empty());
    }

    #[tokio::test]
    async fn london_pence_count_as_pounds() {
        let answers = [
            figi(&[("VUSA", "XX")]),
            hits(&[("VUSA.L", WORLD)]),
            chart("GBp"),
        ];
        let (found, _) = look_up(IWDA, WORLD, "GBP", &answers).await;
        assert_eq!(found.unwrap(), "VUSA.L");
    }

    #[tokio::test]
    async fn empty_answers_give_the_message() {
        let answers = [(200, "[]".to_string()), (200, "{}".to_string())];
        let (found, sent) = look_up(IWDA, WORLD, "EUR", &answers).await;
        let message = found.unwrap_err().to_string();
        assert!(message.contains("Kein Symbol"), "{message}");
        assert_eq!(sent.len(), 2);
        // a chart without a result is no confirmation
        let listings = figi(&[("EUNL", "GY")]);
        let answers = [listings, (200, "{}".to_string()), (200, "{}".to_string())];
        let (found, _) = look_up(IWDA, WORLD, "EUR", &answers).await;
        assert!(found.is_err());
    }

    #[tokio::test]
    async fn the_search_takes_over_when_openfigi_fails_and_wants_a_fitting_name() {
        let xeon = "Xtrackers II EUR Overnight Rate Swap UCITS ETF 1C";
        let answers = [
            (429, String::new()),
            // a hit of another security comes first and is never asked for
            hits(&[("OTHER.DE", "Acme Industries AG"), ("XEON.DE", xeon)]),
            chart("EUR"),
        ];
        let (found, sent) = look_up(XEON, xeon, "EUR", &answers).await;
        assert_eq!(found.unwrap(), "XEON.DE");
        assert_eq!(sent.len(), 3);
    }

    #[tokio::test]
    async fn another_fund_of_the_same_family_is_no_hit() {
        let other = "iShares Core MSCI Emerging Markets IMI UCITS ETF";
        let answers = [(429, String::new()), hits(&[("IS3N.DE", other)])];
        let world = "iShares Core MSCI World UCITS ETF";
        let (found, sent) = look_up(IWDA, world, "EUR", &answers).await;
        assert!(found.is_err());
        assert_eq!(sent.len(), 2);
        // nor a name that only states issuer and family, or adds to the position's
        for other in ["iShares Core MSCI", "iShares Core MSCI World Small Cap"] {
            let answers = [(429, String::new()), hits(&[("X.DE", other)])];
            let (found, _) = look_up(IWDA, world, "EUR", &answers).await;
            assert!(found.is_err(), "{other}");
        }
    }

    #[tokio::test]
    async fn an_unknown_venue_suffix_is_left_to_the_chart() {
        let answers = [
            (429, String::new()),
            hits(&[("RY.TO", "Royal Bank of Canada")]),
            chart("CAD"),
        ];
        let (found, _) = look_up(IWDA, "Royal Bank of Canada", "CAD", &answers).await;
        assert_eq!(found.unwrap(), "RY.TO");
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let answers = [(307, String::new()), (302, String::new()), chart("EUR")];
        let (found, sent) = look_up(IWDA, WORLD, "EUR", &answers).await;
        assert!(found.is_err());
        assert_eq!(sent.len(), 2);
        assert!(sent.iter().all(|r| !r.contains("/moved")));
    }

    #[tokio::test]
    async fn another_currency_is_no_hit_and_the_message_hides_the_isin() {
        // a dollar listing is not even asked for; London states dollars
        let answers = [
            figi(&[("PM", "UN")]),
            hits(&[("PM", "Philip Morris"), ("PMI.L", "Philip Morris")]),
            chart("USD"),
        ];
        let (found, sent) = look_up(PM, "Philip Morris", "EUR", &answers).await;
        let message = found.unwrap_err().to_string();
        assert!(message.contains("Währung der Position"), "{message}");
        assert!(!message.contains(PM));
        assert_eq!(sent.len(), 3);
    }

    #[tokio::test]
    async fn a_refusal_of_the_search_is_explained() {
        let answers = [(500, String::new()), (429, String::new())];
        let (found, _) = look_up(IWDA, WORLD, "EUR", &answers).await;
        let message = found.unwrap_err().to_string();
        assert!(message.contains("zu viele Anfragen"), "{message}");
    }
}
