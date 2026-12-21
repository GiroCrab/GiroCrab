//! Ethereum addresses, watch-only: the ETH balance of one or more public
//! addresses via the JSON-RPC method `eth_getBalance` of an Ethereum node
//! (default PublicNode, or the user's own node in the setting
//! [`SERVER_SETTING`]). Every address becomes one depot with a single
//! position "Ethereum" (quantity in ETH, value in EUR at the current price
//! from the crypto price source). A node keeps no index by address, so there
//! are no transactions; tokens (ERC-20) are not read.
//!
//! The login field holds the addresses; there is no password. The node sees
//! the addresses, the price source only the ticker.

#[cfg(test)]
mod tests;

use std::collections::HashSet;

use async_trait::async_trait;
use serde_json::{Value, json};

use super::{
    BankConnector, ChallengeResponse, ConnectContext, FetchResult, Phase, RemoteAccount,
    RemoteHolding,
};
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;
use crate::models::{AccountKind, Holding};

/// Setting with the user's own node (e.g. `http://node.local:8545`).
pub const SERVER_SETTING: &str = "ethereum.rpc_url";
/// Public JSON-RPC endpoint used when no own node is set.
pub const DEFAULT_SERVER: &str = "https://ethereum-rpc.publicnode.com";
/// Chain id of the Ethereum mainnet (`eth_chainId`).
const MAINNET: u64 = 1;
/// More addresses in one login are almost certainly a mistake (and a burden for public nodes).
const MAX_ADDRESSES: usize = 50;
const WEI_PER_ETH: f64 = 1e18;
/// Pause between two requests to the node.
const REQUEST_GAP: std::time::Duration = std::time::Duration::from_millis(250);
/// Waits after "HTTP 429 Too Many Requests".
const BACKOFF_SECS: [u64; 3] = [2, 5, 10];

// ------------------------------------------------------------------ input

/// Why the login field was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    Empty,
    /// 64 hex digits: a private key, never an address.
    PrivateKey,
    /// A list of words: the recovery phrase.
    RecoveryPhrase,
    Malformed,
    TooMany,
}

fn input_message(e: InputError) -> String {
    match e {
        InputError::Empty => tr("Bitte mindestens eine Ethereum-Adresse (0x…) eintragen."),
        InputError::PrivateKey => tr("Das ist ein privater Schlüssel. Bitte nur öffentliche Ethereum-Adressen (0x gefolgt von 40 Zeichen) eintragen."),
        InputError::RecoveryPhrase => tr("Das sind Wiederherstellungswörter. Bitte niemals eingeben, sondern nur öffentliche Ethereum-Adressen (0x…)."),
        InputError::Malformed => tr("Eine Ethereum-Adresse ist ungültig. Erwartet wird 0x gefolgt von 40 Zeichen (0–9, a–f), mehrere getrennt durch Komma oder Zeilenumbruch."),
        InputError::TooMany => tr("Es sind höchstens 50 Ethereum-Adressen je Zugang möglich."),
    }
    .to_string()
}

fn is_hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The addresses of the login field, lower case, in input order, each once.
/// Separators: comma, semicolon, white space. Upper and lower case are both
/// accepted (the EIP-55 checksum is not checked).
pub fn parse_addresses(input: &str) -> Result<Vec<String>, InputError> {
    let parts: Vec<&str> = input
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(InputError::Empty);
    }
    if parts.len() >= 12
        && parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_alphabetic()))
    {
        return Err(InputError::RecoveryPhrase);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in parts {
        let digits = p
            .strip_prefix("0x")
            .or_else(|| p.strip_prefix("0X"))
            .unwrap_or(p);
        if digits.len() == 64 && is_hex(digits) {
            return Err(InputError::PrivateKey);
        }
        if p.len() != 42 || digits.len() != 40 || !is_hex(digits) {
            return Err(InputError::Malformed);
        }
        let address = format!("0x{}", digits.to_ascii_lowercase());
        if seen.insert(address.clone()) {
            out.push(address);
        }
    }
    if out.len() > MAX_ADDRESSES {
        return Err(InputError::TooMany);
    }
    Ok(out)
}

/// Checks the user's node URL: https anywhere, plain http only for hosts on
/// the own network. Returns it without a trailing slash.
pub fn validate_server_url(url: &str) -> CoreResult<String> {
    let bad = || {
        CoreError::invalid(tr(
            "Die Adresse des Ethereum-Servers ist ungültig. Erwartet wird z. B. https://node.local:8545.",
        ))
    };
    let trimmed = url.trim().trim_end_matches('/');
    let parsed = url::Url::parse(trimmed).map_err(|_| bad())?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(bad());
    }
    let host = parsed.host_str().ok_or_else(bad)?.to_ascii_lowercase();
    match parsed.scheme() {
        "https" => {}
        "http" if super::bitcoin::is_local_host(&host) => {}
        _ => return Err(bad()),
    }
    Ok(trimmed.to_string())
}

/// Stable account reference that does not show the address itself.
pub fn account_ref(address: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(address.as_bytes());
    format!("ethereum-{}", hex::encode(&h[..8]))
}

/// Account name: the address shortened as wallets show it (`0x1234…abcd`).
pub fn account_name(address: &str) -> String {
    format!(
        "Ethereum {}…{}",
        &address[..6],
        &address[address.len() - 4..]
    )
}

// ------------------------------------------------------------------ node

fn unexpected() -> CoreError {
    CoreError::invalid(tr("Der Ethereum-Server hat unerwartet geantwortet."))
}

/// A JSON-RPC quantity (`"0x1bc16d674ec80000"`) in wei. More than 32 hex
/// digits would be more ether than exists.
pub fn parse_quantity(v: &Value) -> CoreResult<u128> {
    let s = v.as_str().ok_or_else(unexpected)?;
    let digits = s.strip_prefix("0x").ok_or_else(unexpected)?;
    if digits.is_empty() || digits.len() > 32 || !is_hex(digits) {
        return Err(unexpected());
    }
    u128::from_str_radix(digits, 16).map_err(|_| unexpected())
}

/// The `result` of a JSON-RPC answer; an `error` object is refused with its message.
pub fn rpc_result(answer: &Value) -> CoreResult<&Value> {
    if let Some(e) = answer.get("error") {
        // only the code: a server's message may repeat the address
        let code = e.get("code").and_then(Value::as_i64).unwrap_or_default();
        crate::depot_debug::log(&format!("ethereum: rpc error {code}"));
        return Err(CoreError::invalid(tr(
            "Der Ethereum-Server hat die Anfrage abgelehnt",
        )));
    }
    answer.get("result").ok_or_else(unexpected)
}

/// Where balances come from (a JSON-RPC node, or a fake in tests).
#[async_trait]
pub trait BalanceSource: Send + Sync {
    async fn chain_id(&self) -> CoreResult<u64>;
    /// Balance of `address` in wei at the latest block.
    async fn balance(&self, address: &str) -> CoreResult<u128>;
}

struct Node {
    http: reqwest::Client,
    url: String,
}

impl Node {
    async fn call(&self, method: &str, params: Value) -> CoreResult<Value> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let mut waits = BACKOFF_SECS.iter();
        loop {
            tokio::time::sleep(REQUEST_GAP).await;
            let resp = self.http.post(&self.url).json(&body).send().await?;
            let status = resp.status();
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS
                && let Some(wait) = waits.next()
            {
                crate::depot_debug::log(&format!("ethereum: HTTP 429, waiting {wait} s"));
                tokio::time::sleep(std::time::Duration::from_secs(*wait)).await;
                continue;
            }
            if !status.is_success() {
                crate::depot_debug::log(&format!("ethereum: HTTP {}", status.as_u16()));
                return Err(CoreError::invalid(format!(
                    "{} (HTTP {})",
                    tr("Der Ethereum-Server hat die Anfrage abgelehnt"),
                    status.as_u16()
                )));
            }
            let text = super::read_text_limited(resp).await?;
            let answer: Value = serde_json::from_str(&text).map_err(|_| unexpected())?;
            return rpc_result(&answer).cloned();
        }
    }
}

#[async_trait]
impl BalanceSource for Node {
    async fn chain_id(&self) -> CoreResult<u64> {
        let id = parse_quantity(&self.call("eth_chainId", json!([])).await?)?;
        u64::try_from(id).map_err(|_| unexpected())
    }

    async fn balance(&self, address: &str) -> CoreResult<u128> {
        parse_quantity(
            &self
                .call("eth_getBalance", json!([address, "latest"]))
                .await?,
        )
    }
}

// ------------------------------------------------------------------ result

fn cents(wei: u128, eur_per_eth: f64) -> i64 {
    (wei as f64 / WEI_PER_ETH * eur_per_eth * 100.0).round() as i64
}

/// Asks `source` for every address and builds one depot per address, valued
/// at `price_cents` per ETH. The node must be on the Ethereum mainnet.
pub async fn collect(
    source: &dyn BalanceSource,
    addresses: &[String],
    price_cents: i64,
) -> CoreResult<FetchResult> {
    let chain = source.chain_id().await?;
    if chain != MAINNET {
        crate::depot_debug::log(&format!("ethereum: chain id {chain}"));
        return Err(CoreError::invalid(tr(
            "Der Ethereum-Server gehört nicht zum Ethereum-Mainnet. Bitte die Adresse des Servers prüfen.",
        )));
    }
    let mut out = FetchResult::default();
    for address in addresses {
        let wei = source.balance(address).await?;
        let reference = account_ref(address);
        let value = cents(wei, price_cents as f64 / 100.0);
        out.accounts.push(RemoteAccount {
            external_ref: reference.clone(),
            name: account_name(address),
            owner: String::new(),
            iban: String::new(),
            account_number: String::new(),
            currency: "EUR".into(),
            kind: AccountKind::Brokerage,
            balance_cents: value,
            balance_date: crate::dates::today_iso(),
        });
        out.balances_reported.push(reference.clone());
        out.holdings_fetched.push(reference.clone());
        if wei > 0 {
            out.holdings.push(RemoteHolding {
                classification: Default::default(),
                direct_crypto: true,
                account_ref: reference,
                holding: Holding {
                    isin: String::new(),
                    wkn: "ETH".into(),
                    name: "Ethereum".into(),
                    quantity: wei as f64 / WEI_PER_ETH,
                    current_price_cents: price_cents,
                    purchase_price_cents: 0,
                    value_cents: value,
                    ..Default::default()
                },
            });
        }
    }
    out.accounts_complete = true;
    Ok(out)
}

// ------------------------------------------------------------------ connector

#[derive(Default)]
pub struct EthereumConnector {
    addresses: Vec<String>,
}

impl EthereumConnector {
    pub fn new() -> Self {
        Self::default()
    }
}

fn addresses_of(ctx: &ConnectContext) -> CoreResult<Vec<String>> {
    parse_addresses(&ctx.login_name).map_err(|e| {
        crate::depot_debug::log(&format!("ethereum: input rejected: {e:?}"));
        CoreError::invalid(input_message(e))
    })
}

#[async_trait]
impl BankConnector for EthereumConnector {
    async fn begin(&mut self, ctx: &ConnectContext) -> CoreResult<Phase> {
        self.addresses = addresses_of(ctx)?;
        Ok(Phase::Ready)
    }

    async fn respond(&mut self, ctx: &ConnectContext, _r: ChallengeResponse) -> CoreResult<Phase> {
        self.begin(ctx).await
    }

    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let addresses = if self.addresses.is_empty() {
            addresses_of(ctx)?
        } else {
            self.addresses.clone()
        };
        let url = match ctx
            .settings
            .get(SERVER_SETTING)
            .map(|s| s.expose().trim().to_string())
        {
            Some(own) if !own.is_empty() => validate_server_url(&own)?,
            _ => DEFAULT_SERVER.to_string(),
        };
        let price = crate::crypto::prices::eur_spot("ETH")
            .await
            .ok()
            .flatten()
            .ok_or_else(|| {
                CoreError::invalid(tr("Der aktuelle Ethereum-Kurs ist nicht verfügbar."))
            })?;
        let node = Node {
            http: super::http_client_same_host()?,
            url,
        };
        let out = collect(&node, &addresses, (price * 100.0).round() as i64).await?;
        crate::depot_debug::log(&format!("ethereum: {} addresses", addresses.len()));
        Ok(out)
    }
}
