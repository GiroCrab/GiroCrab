//! Raisin / WeltSparen portal: the clearing account, the call/fixed-term deposits at the partner
//! banks and the investment portfolios, as balances. The data are read inside the embedded
//! browser; only the selected fields cross the bridge. The portal is the only interface (no
//! FinTS/PSD2), see `docs/raisin-connector.md`.
use std::{collections::HashSet, sync::Arc};

use serde_json::Value;

use super::{FetchResult, RemoteAccount, SyncSummary};
use crate::{
    error::{CoreError, CoreResult},
    i18n::tr,
    models::{AccountKind, ConnectorKind},
    vault::Vault,
};

fn invalid() -> CoreError {
    CoreError::InvalidInput {
        message: tr("Raisin: Unvollständige oder ungültige Portalantwort. Es wurden keine Daten übernommen.").into(),
    }
}

fn text<'a>(v: &'a Value, key: &str) -> CoreResult<&'a str> {
    v[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)
}

fn optional<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn date(s: &str) -> CoreResult<String> {
    let s = s.get(..10).ok_or_else(invalid)?;
    jiff::civil::Date::strptime("%Y-%m-%d", s).map_err(|_| invalid())?;
    Ok(s.into())
}

/// The portal's own ids (`TRA_…`, `OMA_…`, `FDA_…`, `INV_…`): letters, digits, `_`, `-`.
fn id(v: &Value) -> CoreResult<&str> {
    let s = text(v, "id")?;
    if s.len() > 40
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(invalid());
    }
    Ok(s)
}

fn currency(v: &Value) -> CoreResult<String> {
    let c = text(v, "currency")?.to_ascii_uppercase();
    if c.len() != 3 || !c.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(invalid());
    }
    Ok(c)
}

/// An amount as the portal delivers it: a decimal string ("10131.79", "74.3800000") or a number.
/// `None` for an absent value; anything unreadable is an error, never a 0.
fn money(v: &Value, key: &str) -> CoreResult<Option<i64>> {
    match &v[key] {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) => crate::money::parse_cents_rounded(s)
            .map(Some)
            .map_err(|_| invalid()),
        Value::Number(n) => n
            .as_f64()
            .filter(|n| n.is_finite() && n.abs() < 1e12)
            .map(|n| Some((n * 100.0).round() as i64))
            .ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

/// The balance of a deposit. For a call-money deposit the portal reports the balance incl.
/// credited interest as `available`, a fixed-term deposit as `balance` (see the connector doc).
fn deposit_balance(kind: &str, v: &Value) -> CoreResult<Option<i64>> {
    let (balance, available) = (money(v, "balance")?, money(v, "available")?);
    Ok(if kind == "OVERNIGHT" {
        available.or(balance)
    } else {
        balance
    })
}

fn snapshot(json: &str) -> CoreResult<FetchResult> {
    let root: Value = serde_json::from_str(json).map_err(|_| invalid())?;
    if root["version"].as_u64() != Some(1) {
        return Err(invalid());
    }
    let as_of = date(text(&root, "asOf")?)?;
    let items = root["accounts"].as_array().ok_or_else(invalid)?;
    let mut seen = HashSet::new();
    let mut result = FetchResult::default();
    for item in items {
        let id = id(item)?;
        let bank = optional(item, "bankName");
        // the portal's currency of the *balance*: a deposit can be priced in one currency and
        // paid out in another, the balance is the one that is reported
        let currency = currency(item)?;
        let (external_ref, name, kind, iban, balance) = match text(item, "type")? {
            "clearing" => (
                format!("tra:{id}"),
                match bank {
                    Some(b) => format!("{} ({b})", tr("Verrechnungskonto")),
                    None => tr("Verrechnungskonto").into(),
                },
                AccountKind::Checking,
                optional(item, "iban").map(crate::iban::normalize_iban),
                money(item, "balance")?,
            ),
            "deposit" => {
                let product = text(item, "productType")?;
                let (label, kind) = match product {
                    "OVERNIGHT" => (tr("Tagesgeld"), AccountKind::Savings),
                    "TERM" => (tr("Festgeld"), AccountKind::TimeDeposit),
                    "NOTICE" => (tr("Kündigungsgeld"), AccountKind::Savings),
                    _ => return Err(invalid()),
                };
                let mut name = format!("{} {label}", bank.unwrap_or("WeltSparen"));
                if let Some(maturity) = optional(item, "maturityDate") {
                    name = format!("{name} ({} {})", tr("bis"), date(maturity)?);
                }
                (
                    format!("deposit:{id}"),
                    name,
                    kind,
                    None,
                    deposit_balance(product, item)?,
                )
            }
            "investment" => (
                format!("inv:{id}"),
                format!(
                    "WeltSparen {}",
                    optional(item, "name").unwrap_or("Investment")
                ),
                AccountKind::Brokerage,
                None,
                money(item, "value")?,
            ),
            _ => return Err(invalid()),
        };
        if !seen.insert(external_ref.clone()) || name.chars().count() > 200 {
            return Err(invalid());
        }
        // a balance the portal did not report stays as it is, it is never read as 0
        match balance {
            Some(_) => result.balances_reported.push(external_ref.clone()),
            None => result.balances_unknown.push(external_ref.clone()),
        }
        result.accounts.push(RemoteAccount {
            external_ref,
            name,
            owner: String::new(),
            iban: iban.unwrap_or_default(),
            account_number: String::new(),
            currency,
            kind,
            balance_cents: balance.unwrap_or(0),
            balance_date: as_of.clone(),
        });
    }
    if result.accounts.is_empty() {
        return Err(invalid());
    }
    result.bank_name = Some("Raisin / WeltSparen".into());
    Ok(result)
}

#[uniffi::export]
impl Vault {
    pub fn import_raisin_snapshot(
        self: Arc<Self>,
        connection_id: i64,
        snapshot_json: String,
    ) -> CoreResult<SyncSummary> {
        if self.portal_connection(connection_id)?.0 != ConnectorKind::Raisin {
            return Err(invalid());
        }
        crate::banking_gate::check_connector("raisin")?;
        let summary = super::store_fetch(
            &self,
            ConnectorKind::Raisin,
            connection_id,
            snapshot(&snapshot_json)?,
        )?;
        let _ = self.checkpoint();
        Ok(summary)
    }
}

/// Placeholder connector: the login and the page reads run in the embedded browser.
pub struct WebOnlyConnector;

#[async_trait::async_trait]
impl super::BankConnector for WebOnlyConnector {
    async fn begin(&mut self, _ctx: &super::ConnectContext) -> CoreResult<super::Phase> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte bei Raisin im Browserfenster anmelden und die Daten abrufen.")
                .into(),
        })
    }
    async fn respond(
        &mut self,
        ctx: &super::ConnectContext,
        _response: super::ChallengeResponse,
    ) -> CoreResult<super::Phase> {
        self.begin(ctx).await
    }
    async fn fetch(&mut self, _ctx: &super::ConnectContext) -> CoreResult<FetchResult> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte bei Raisin im Browserfenster abrufen.").into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn fixture() -> Value {
        json!({"version":1,"asOf":"2026-12-03","accounts":[
            {"type":"clearing","id":"TRA_1","iban":"DE89 3704 0044 0532 0130 00","bankName":"Raisin Bank A.G.",
             "currency":"EUR","balance":542.32},
            {"type":"deposit","id":"OMA_2","productType":"OVERNIGHT","bankName":"Testbank A","currency":"EUR",
             "balance":"00.00","available":"6751.03"},
            {"type":"deposit","id":"FDA_3","productType":"TERM","bankName":"Testbank B","currency":"EUR",
             "maturityDate":"2027-07-11","balance":"10000.00","available":"2500.00"},
            {"type":"investment","id":"INV_4","name":"Portfolio 1","currency":"EUR","value":15932.68}]})
    }

    #[test]
    fn maps_the_four_account_types() {
        let r = snapshot(&fixture().to_string()).unwrap();
        let a = &r.accounts;
        assert_eq!(a.len(), 4);
        assert_eq!(
            (a[0].external_ref.as_str(), a[0].kind, a[0].balance_cents),
            ("tra:TRA_1", AccountKind::Checking, 54_232)
        );
        assert_eq!(a[0].iban, "DE89370400440532013000");
        // call money: the balance incl. interest is `available`
        assert_eq!(
            (a[1].kind, a[1].balance_cents),
            (AccountKind::Savings, 675_103)
        );
        // fixed term: `balance` (not the available amount) and the maturity in the name
        assert_eq!(
            (a[2].kind, a[2].balance_cents),
            (AccountKind::TimeDeposit, 1_000_000)
        );
        assert!(a[2].name.contains("2027-07-11"));
        assert_eq!(
            (a[3].kind, a[3].balance_cents),
            (AccountKind::Brokerage, 1_593_268)
        );
        assert_eq!(r.balances_reported.len(), 4);
        assert!(r.balances_unknown.is_empty());
        assert!(r.holdings.is_empty());
    }

    #[test]
    fn a_balance_in_another_currency_than_the_product_is_kept() {
        let mut f = fixture();
        f["accounts"] = json!([{"type":"deposit","id":"OMA_9","productType":"OVERNIGHT",
            "bankName":"Testbank C","currency":"EUR","balance":"1.00","available":"10131.79"}]);
        assert_eq!(
            snapshot(&f.to_string()).unwrap().accounts[0].currency,
            "EUR"
        );
        f["accounts"][0]["currency"] = json!("sek");
        assert_eq!(
            snapshot(&f.to_string()).unwrap().accounts[0].currency,
            "SEK"
        );
    }

    #[test]
    fn a_missing_balance_is_unknown_never_zero() {
        let mut f = fixture();
        f["accounts"] = json!([{"type":"clearing","id":"TRA_1","currency":"EUR","balance":null}]);
        let r = snapshot(&f.to_string()).unwrap();
        assert_eq!(r.balances_unknown, vec!["tra:TRA_1".to_string()]);
        assert!(r.balances_reported.is_empty());
    }

    #[test]
    fn money_strings_and_numbers_are_read_exactly() {
        let v = json!({"a":"74.3800000","b":"-288.85","c":0.0,"d":"0E-10","e":null});
        assert_eq!(money(&v, "a").unwrap(), Some(7_438));
        assert_eq!(money(&v, "b").unwrap(), Some(-28_885));
        assert_eq!(money(&v, "c").unwrap(), Some(0));
        assert_eq!(money(&v, "e").unwrap(), None);
        assert!(money(&v, "d").is_err());
        assert!(money(&json!({"a":true}), "a").is_err());
    }

    #[test]
    fn rejects_anything_that_does_not_add_up() {
        let bad = |f: Value| assert!(snapshot(&f.to_string()).is_err());
        let with = |accounts: Value| json!({"version":1,"asOf":"2026-12-03","accounts":accounts});
        bad(json!({"version":2,"asOf":"2026-12-03","accounts":[]}));
        bad(json!({"version":1,"asOf":"gestern","accounts":[]}));
        bad(with(json!([])));
        bad(with(json!([{"type":"safe","id":"X1","currency":"EUR"}])));
        bad(with(
            json!([{"type":"clearing","id":"a b","currency":"EUR","balance":1}]),
        ));
        bad(with(
            json!([{"type":"clearing","id":"TRA_1","currency":"EURO","balance":1}]),
        ));
        bad(with(
            json!([{"type":"deposit","id":"X","productType":"FUTURE","currency":"EUR","balance":"1"}]),
        ));
        bad(with(
            json!([{"type":"clearing","id":"TRA_1","currency":"EUR","balance":"abc"}]),
        ));
        // the same account twice
        bad(with(json!([
            {"type":"clearing","id":"TRA_1","currency":"EUR","balance":1},
            {"type":"clearing","id":"TRA_1","currency":"EUR","balance":2}])));
        assert!(snapshot("not json").is_err());
    }

    #[test]
    fn the_snapshot_is_stored_twice_without_duplicates() {
        let dir = crate::test_support::TempDir::new("raisin");
        let vault =
            Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let connection = vault
            .add_bank_connection(ConnectorKind::Raisin, "Test".into(), "x".into())
            .unwrap();
        for _ in 0..2 {
            let sum = vault
                .clone()
                .import_raisin_snapshot(connection, fixture().to_string())
                .unwrap();
            assert_eq!(sum.accounts_updated, 4);
        }
        let rows: i64 = vault
            .db()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 4);
        // another connector kind is refused
        let other = vault
            .add_bank_connection(ConnectorKind::Sharinbox, "Test".into(), "x".into())
            .unwrap();
        assert!(
            vault
                .clone()
                .import_raisin_snapshot(other, fixture().to_string())
                .is_err()
        );
    }
}
