use std::collections::HashMap;

use serde_json::json;

use super::*;

const A: &str = "0x00000000000000000000000000000000000000a1";
const B: &str = "0x00000000000000000000000000000000000000b2";

#[test]
fn addresses_are_split_lowercased_and_deduplicated() {
    let input = format!("{}, {B};\n{A}", A.to_uppercase().replace("0X", "0x"));
    assert_eq!(
        parse_addresses(&input).unwrap(),
        vec![A.to_string(), B.to_string()]
    );
}

#[test]
fn private_keys_and_recovery_words_are_refused() {
    let key = format!("0x{}", "ab".repeat(32));
    assert_eq!(parse_addresses(&key), Err(InputError::PrivateKey));
    assert_eq!(
        parse_addresses(&"ab".repeat(32)),
        Err(InputError::PrivateKey)
    );
    let words = "abandon ".repeat(11) + "about";
    assert_eq!(parse_addresses(&words), Err(InputError::RecoveryPhrase));
}

#[test]
fn malformed_and_empty_input_is_refused() {
    assert_eq!(parse_addresses("  "), Err(InputError::Empty));
    assert_eq!(parse_addresses("0x1234"), Err(InputError::Malformed));
    assert_eq!(parse_addresses(&A[2..]), Err(InputError::Malformed)); // without 0x
    assert_eq!(
        parse_addresses(&format!("{}zz", &A[..40])),
        Err(InputError::Malformed)
    );
    assert_eq!(parse_addresses("vitalik.eth"), Err(InputError::Malformed));
    let many: Vec<String> = (0..51).map(|i| format!("0x{i:040x}")).collect();
    assert_eq!(parse_addresses(&many.join(",")), Err(InputError::TooMany));
}

#[test]
fn server_url_allows_http_only_on_the_own_network() {
    assert_eq!(
        validate_server_url("https://eth.example/rpc/").unwrap(),
        "https://eth.example/rpc"
    );
    assert!(validate_server_url("http://node.local:8545").is_ok());
    assert!(validate_server_url("http://192.168.1.5:8545").is_ok());
    assert!(validate_server_url("http://eth.example").is_err());
    assert!(validate_server_url("https://user:pw@eth.example").is_err());
    assert!(validate_server_url("https://eth.example/?key=1").is_err());
}

#[test]
fn quantities_and_rpc_errors() {
    assert_eq!(parse_quantity(&json!("0x0")).unwrap(), 0);
    assert_eq!(
        parse_quantity(&json!("0x1bc16d674ec80000")).unwrap(),
        2_000_000_000_000_000_000
    );
    assert!(parse_quantity(&json!("0x")).is_err());
    assert!(parse_quantity(&json!("12")).is_err());
    assert!(parse_quantity(&json!(12)).is_err());
    assert!(parse_quantity(&json!(format!("0x1{}", "0".repeat(32)))).is_err());
    assert!(
        rpc_result(&json!({"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"bad"}}))
            .is_err()
    );
    assert_eq!(
        rpc_result(&json!({"jsonrpc":"2.0","id":1,"result":"0x1"})).unwrap(),
        &json!("0x1")
    );
}

#[test]
fn reference_and_name_do_not_reveal_the_full_address() {
    let r = account_ref(A);
    assert!(r.starts_with("ethereum-") && !r.contains(&A[2..]));
    assert_eq!(account_ref(A), r);
    assert_eq!(account_name(A), "Ethereum 0x0000…00a1");
}

struct Fake {
    chain: u64,
    balances: HashMap<String, u128>,
}

#[async_trait]
impl BalanceSource for Fake {
    async fn chain_id(&self) -> CoreResult<u64> {
        Ok(self.chain)
    }
    async fn balance(&self, address: &str) -> CoreResult<u128> {
        self.balances.get(address).copied().ok_or_else(unexpected)
    }
}

#[tokio::test]
async fn one_depot_per_address_valued_at_the_price() {
    let fake = Fake {
        chain: 1,
        balances: HashMap::from([
            (A.to_string(), 1_500_000_000_000_000_000),
            (B.to_string(), 0),
        ]),
    };
    let out = collect(&fake, &[A.to_string(), B.to_string()], 3_000_00)
        .await
        .unwrap();
    assert!(out.accounts_complete);
    assert_eq!(out.accounts.len(), 2);
    assert_eq!(out.accounts[0].balance_cents, 4_500_00);
    assert_eq!(out.accounts[0].kind, AccountKind::Brokerage);
    assert_eq!(out.accounts[1].balance_cents, 0);
    assert_eq!(out.balances_reported.len(), 2);
    assert_eq!(out.holdings_fetched.len(), 2);
    // an empty address reports its depot, but no position
    assert_eq!(out.holdings.len(), 1);
    let h = &out.holdings[0];
    assert!(h.direct_crypto);
    assert_eq!(h.account_ref, account_ref(A));
    assert_eq!(
        (h.holding.wkn.as_str(), h.holding.name.as_str()),
        ("ETH", "Ethereum")
    );
    assert!((h.holding.quantity - 1.5).abs() < 1e-12);
    assert_eq!(h.holding.value_cents, 4_500_00);
    assert!(out.security_transactions.is_empty());
}

#[tokio::test]
async fn a_node_on_another_chain_is_refused() {
    let fake = Fake {
        chain: 137,
        balances: HashMap::from([(A.to_string(), 1)]),
    };
    assert!(collect(&fake, &[A.to_string()], 3_000_00).await.is_err());
}

#[tokio::test]
async fn a_failed_balance_fails_the_whole_fetch() {
    // a partial result would make the missing depots look empty
    let fake = Fake {
        chain: 1,
        balances: HashMap::from([(A.to_string(), 1)]),
    };
    assert!(
        collect(&fake, &[A.to_string(), B.to_string()], 3_000_00)
            .await
            .is_err()
    );
}
