//! Raisin / WeltSparen portal: the clearing account, the call/fixed-term deposits at the partner
//! banks and the investment portfolios, with balances, booked transactions and holdings.
//! Data are read in the embedded browser; only selected fields cross the bridge. The portal
//! is the only interface (no FinTS/PSD2), see `docs/raisin-connector.md`.
use std::{collections::HashSet, sync::Arc};

use serde_json::Value;

use super::{FetchResult, RemoteAccount, RemoteHolding, RemoteTransaction, SyncSummary};
use crate::{
    error::{CoreError, CoreResult},
    i18n::{tr, trf},
    models::{AccountKind, ConnectorKind, Holding},
    sync_log::{SyncLogOutcome, SyncLogSource},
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

/// Booked bookings of the clearing account. The amount carries its sign; the portal's
/// placeholders ("-" purpose, `NOTPROVIDED`) are read as empty. The browser maps the
/// portal's `currencyCode` to the snapshot's `currency` field.
fn clearing_bookings(item: &Value, account_ref: &str) -> CoreResult<Vec<RemoteTransaction>> {
    let mut out = Vec::new();
    for t in item["transactions"].as_array().into_iter().flatten() {
        if text(t, "status")? != "BOOKED" {
            continue;
        }
        let booking = date(text(t, "bookingDate")?)?;
        let clean = |key: &str, none: &str| {
            optional(t, key)
                .filter(|s| *s != none)
                .unwrap_or_default()
                .to_string()
        };
        out.push(RemoteTransaction {
            account_ref: account_ref.into(),
            external_id: text(t, "id")?.into(),
            value_date: optional(t, "valueDate").map_or(Ok(booking.clone()), date)?,
            booking_date: booking,
            amount_cents: money(t, "amount")?.ok_or_else(invalid)?,
            currency: currency(t)?,
            counterparty: clean("counterparty", ""),
            counterparty_iban: optional(t, "counterpartyIban")
                .map(crate::iban::normalize_iban)
                .unwrap_or_default(),
            purpose: clean("purpose", "-"),
            end_to_end_id: clean("endToEndId", "NOTPROVIDED"),
            ..Default::default()
        });
    }
    Ok(out)
}

/// Booked bookings of a deposit. The portal delivers the amount unsigned; the type gives the
/// direction, an unknown type is an error rather than a guess.
fn deposit_bookings(item: &Value, account_ref: &str) -> CoreResult<Vec<RemoteTransaction>> {
    let mut out = Vec::new();
    for t in item["transactions"].as_array().into_iter().flatten() {
        if text(t, "state")? != "BOOKED" {
            continue;
        }
        let sign = match text(t, "type")?.to_ascii_uppercase().as_str() {
            "PAY IN" | "INTEREST" | "BONUS" | "CREDIT" => 1,
            "PAY OUT" | "WITHDRAWAL" | "TAX" | "FEE" | "PENALTY" | "DEBIT" => -1,
            _ => return Err(invalid()),
        };
        let day = date(text(t, "date")?)?;
        out.push(RemoteTransaction {
            account_ref: account_ref.into(),
            external_id: text(t, "id")?.into(),
            booking_date: day.clone(),
            value_date: day,
            amount_cents: sign * money(t, "amount")?.ok_or_else(invalid)?.abs(),
            currency: currency(t)?,
            booking_text: text(t, "type")?.into(),
            ..Default::default()
        });
    }
    Ok(out)
}

/// The positions of a portfolio; `None` when the portal delivered no details. The purchase
/// price stays 0 (unknown): the portal's history does not reliably explain the quantity.
fn positions(item: &Value, depot_ref: &str) -> CoreResult<Option<(Vec<RemoteHolding>, i64)>> {
    let Some(list) = item["holdings"].as_array() else {
        return Ok(None);
    };
    let (mut out, mut total, mut isins) = (Vec::new(), 0i64, HashSet::new());
    for h in list {
        let isin = text(h, "isin")?;
        let quantity = text_number(h, "quantity")?;
        let value = money(h, "value")?.ok_or_else(invalid)?;
        if isin.len() != 12
            || !isin.bytes().all(|b| b.is_ascii_alphanumeric())
            || quantity < 0.0
            || !isins.insert(isin)
        {
            return Err(invalid());
        }
        // a position sold after a change of strategy stays in the list with 0
        if quantity == 0.0 && value == 0 {
            continue;
        }
        if quantity == 0.0 {
            return Err(invalid());
        }
        total += value;
        out.push(RemoteHolding {
            classification: crate::asset_classification::from_labels(
                optional(h, "category").unwrap_or_default(),
                "",
            ),
            direct_crypto: false,
            account_ref: depot_ref.into(),
            holding: Holding {
                isin: isin.into(),
                name: optional(h, "name").unwrap_or(isin).into(),
                quantity,
                current_price_cents: (value as f64 / quantity).round() as i64,
                value_cents: value,
                ..Default::default()
            },
        });
    }
    Ok(Some((out, total)))
}

/// Positions and cash of a portfolio checked against its value. Every position is rounded on
/// its own, so the sum may be off by a cent per position.
fn portfolio(
    item: &Value,
    depot_ref: &str,
    value: Option<i64>,
) -> CoreResult<Option<(Vec<RemoteHolding>, i64, Option<i64>)>> {
    let Some((holdings, total)) = positions(item, depot_ref)? else {
        return Ok(None);
    };
    let cash = money(item, "cash")?;
    let tolerance = holdings.len().max(2) as i64;
    match value {
        Some(v) if (total + cash.unwrap_or(0) - v).abs() <= tolerance => {
            Ok(Some((holdings, total, cash)))
        }
        _ => Err(invalid()),
    }
}

fn text_number(v: &Value, key: &str) -> CoreResult<f64> {
    match &v[key] {
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
    .filter(|n| n.is_finite())
    .ok_or_else(invalid)
}

fn snapshot(json: &str, existing_liquidity: &HashSet<String>) -> CoreResult<FetchResult> {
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
            "investment" => {
                let name = format!(
                    "WeltSparen {}",
                    optional(item, "name").unwrap_or("Investment")
                );
                if item["positionsUnavailable"].as_bool() == Some(true) {
                    result.warnings.push(trf(
                        "Raisin: Das Portfolio „{0}“ wurde übersprungen, weil die Positionen nicht abgerufen werden konnten. Der bisherige Bestand bleibt erhalten.",
                        &[&name],
                    ));
                    continue;
                }
                (
                    format!("inv:{id}"),
                    name,
                    AccountKind::Brokerage,
                    None,
                    money(item, "value")?,
                )
            }
            _ => return Err(invalid()),
        };
        // a portfolio that does not add up is skipped on its own: the rest is still taken and the
        // stored positions of that depot stay as they are
        let mut checked = None;
        if item["type"].as_str() == Some("investment") {
            match portfolio(item, &external_ref, balance) {
                Ok(p) => checked = p,
                Err(_) => {
                    result.warnings.push(trf(
                        "Raisin: Das Portfolio „{0}“ wurde übersprungen, weil die Positionen nicht zum Portfoliowert passen. Der bisherige Bestand bleibt erhalten.",
                        &[&name],
                    ));
                    continue;
                }
            }
        }
        if !seen.insert(external_ref.clone()) || name.chars().count() > 200 {
            return Err(invalid());
        }
        // a balance the portal did not report stays as it is, it is never read as 0
        match balance {
            Some(_) => result.balances_reported.push(external_ref.clone()),
            None => result.balances_unknown.push(external_ref.clone()),
        }
        let mut balance = balance;
        let mut account_number = optional(item, "accountNumber")
            .unwrap_or_default()
            .to_string();
        match item["type"].as_str() {
            Some("clearing") => result
                .transactions
                .extend(clearing_bookings(item, &external_ref)?),
            Some("deposit") => result
                .transactions
                .extend(deposit_bookings(item, &external_ref)?),
            _ => {
                if let Some((holdings, total, cash)) = checked {
                    balance = Some(total);
                    result.holdings.extend(holdings);
                    result.holdings_fetched.push(external_ref.clone());
                    let liquid = format!("liquid:{id}");
                    if let Some(cash) = cash
                        && (cash != 0 || existing_liquidity.contains(&liquid))
                    {
                        result.balances_reported.push(liquid.clone());
                        result.accounts.push(RemoteAccount {
                            external_ref: liquid,
                            name: format!("{name} – {}", tr("Liquidität")),
                            owner: String::new(),
                            iban: String::new(),
                            account_number: String::new(),
                            currency: currency.clone(),
                            kind: AccountKind::Checking,
                            balance_cents: cash,
                            balance_date: as_of.clone(),
                        });
                    }
                }
            }
        }
        if item["type"].as_str() != Some("investment") {
            account_number.clear();
        }
        result.accounts.push(RemoteAccount {
            external_ref,
            name,
            owner: String::new(),
            iban: iban.unwrap_or_default(),
            account_number,
            currency,
            kind,
            balance_cents: balance.unwrap_or(0),
            balance_date: as_of.clone(),
        });
    }
    if result.accounts.is_empty() {
        return Err(if result.warnings.is_empty() {
            invalid()
        } else {
            CoreError::InvalidInput {
                message: result.warnings.join(" / "),
            }
        });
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
        let result = (|| {
            if self.portal_connection(connection_id)?.0 != ConnectorKind::Raisin {
                return Err(invalid());
            }
            crate::banking_gate::check_connector("raisin")?;
            let existing_liquidity = {
                let db = self.db()?;
                let mut stmt = db.prepare(
                    "SELECT external_ref FROM accounts WHERE connection_id = ?1
                     AND external_ref LIKE 'liquid:%' AND deleted_ms IS NULL",
                )?;
                stmt.query_map([connection_id], |row| row.get(0))?
                    .collect::<Result<HashSet<String>, _>>()?
            };
            super::store_fetch(
                &self,
                ConnectorKind::Raisin,
                connection_id,
                snapshot(&snapshot_json, &existing_liquidity)?,
            )
        })();
        let (outcome, message, imported) = match &result {
            Ok(summary) if summary.warnings.is_empty() => (
                SyncLogOutcome::Ok,
                String::new(),
                summary.transactions_imported,
            ),
            Ok(summary) => (
                SyncLogOutcome::Partial,
                summary.warnings.join(" / "),
                summary.transactions_imported,
            ),
            Err(error) => (SyncLogOutcome::Error, error.to_string(), 0),
        };
        let _ = self.log_sync(
            Some(connection_id),
            SyncLogSource::Manual,
            outcome,
            message,
            imported,
        );
        let _ = self.checkpoint();
        result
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

    fn snapshot(json: &str) -> CoreResult<FetchResult> {
        super::snapshot(json, &HashSet::new())
    }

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
    fn clearing_bookings_keep_their_sign_and_drop_placeholders() {
        let mut f = fixture();
        f["accounts"][0]["transactions"] = json!([
            {"id":"a1","status":"BOOKED","currency":"EUR","amount":-15.0,"bookingDate":"2026-11-02T10:00:00","valueDate":"2026-11-02T00:00:00",
             "counterparty":"Shop","counterpartyIban":"DE89 3704 0044 0532 0130 00","purpose":"-","endToEndId":"NOTPROVIDED"},
            {"id":"a2","status":"BOOKED","currency":"USD","amount":300,"bookingDate":"2026-11-03T10:00:00","purpose":"Gehalt"},
            {"id":"a3","status":"PENDING","amount":1,"bookingDate":"2026-11-04T10:00:00"}]);
        let r = snapshot(&f.to_string()).unwrap();
        let t = &r.transactions;
        assert_eq!(t.len(), 2);
        assert_eq!(
            (
                t[0].amount_cents,
                t[0].purpose.as_str(),
                t[0].end_to_end_id.as_str()
            ),
            (-1_500, "", "")
        );
        assert_eq!(t[0].currency, "EUR");
        assert_eq!(t[1].currency, "USD");
        assert_eq!(t[0].booking_date, "2026-11-02");
        assert_eq!(t[0].counterparty_iban, "DE89370400440532013000");
        assert_eq!(
            (t[1].amount_cents, t[1].value_date.as_str()),
            (30_000, "2026-11-03")
        );
    }

    #[test]
    fn deposit_bookings_are_signed_by_type() {
        let mut f = fixture();
        let tx = |id: &str, ty: &str| json!({"id":id,"state":"BOOKED","date":"2026-11-02","type":ty,"currency":"EUR","amount":"25.50"});
        f["accounts"][1]["transactions"] = json!([tx("t1","PAY IN"), tx("t2","TAX"),
            {"id":"t3","state":"PENDING","date":"2026-11-02","type":"PAY IN","amount":"1.00"}]);
        let r = snapshot(&f.to_string()).unwrap();
        assert_eq!(
            r.transactions
                .iter()
                .map(|t| t.amount_cents)
                .collect::<Vec<_>>(),
            vec![2_550, -2_550]
        );
        f["accounts"][1]["transactions"][0]["currency"] = json!("SEK");
        let r = snapshot(&f.to_string()).unwrap();
        assert_eq!(r.accounts[1].currency, "EUR");
        assert_eq!(r.transactions[0].currency, "SEK");
        assert_eq!(r.transactions[0].amount_cents, 2_550);
        // an unknown type is an error, the direction is never guessed
        f["accounts"][1]["transactions"] = json!([tx("t1", "SURPRISE")]);
        assert!(snapshot(&f.to_string()).is_err());
    }

    fn with_positions(value: f64, cash: &str) -> Value {
        let mut f = fixture();
        f["accounts"][3]["value"] = json!(value);
        f["accounts"][3]["cash"] = json!(cash);
        f["accounts"][3]["accountNumber"] = json!("127585746");
        f["accounts"][3]["holdings"] = json!([
            {"isin":"IE00BKX55R35","quantity":"10.5000000000","value":"15000.00","name":"ETF A","category":"Aktien Nordamerika"},
            {"isin":"IE00B18GC888","quantity":"0.0000000000","value":"0.00"},
            {"isin":"IE00B4L5Y983","quantity":"2.0000000000","value":"932.68","name":"ETF B"}]);
        f
    }

    #[test]
    fn portfolio_positions_replace_the_depot_and_skip_sold_ones() {
        let r = snapshot(&with_positions(15_932.68, "0.00").to_string()).unwrap();
        assert_eq!(r.holdings.len(), 2);
        assert_eq!(r.holdings[0].holding.isin, "IE00BKX55R35");
        assert_eq!(r.holdings[0].holding.current_price_cents, 142_857);
        assert_eq!(r.holdings[0].holding.purchase_price_cents, 0);
        assert_eq!(r.holdings_fetched, vec!["inv:INV_4".to_string()]);
        assert_eq!(r.accounts.len(), 4, "no 0.00 liquidity account");
        assert_eq!(r.accounts[3].account_number, "127585746");
    }

    #[test]
    fn portfolio_cash_is_its_own_account_and_a_mismatch_takes_nothing() {
        let r = snapshot(&with_positions(16_000.00, "67.32").to_string()).unwrap();
        assert_eq!(r.accounts.len(), 5);
        let liquid = r
            .accounts
            .iter()
            .find(|a| a.external_ref == "liquid:INV_4")
            .unwrap();
        assert_eq!(liquid.balance_cents, 6_732);
        let depot = r
            .accounts
            .iter()
            .find(|a| a.external_ref == "inv:INV_4")
            .unwrap();
        assert_eq!(depot.balance_cents, 1_593_268);
    }

    #[test]
    fn an_inconsistent_portfolio_is_skipped_alone_and_the_rounding_is_tolerated() {
        // 7 positions, each rounded on its own: 5 cents off is no mismatch
        let mut f = with_positions(15_932.73, "0.00");
        f["accounts"][3]["holdings"] = json!(
            (0..7)
                .map(|i| json!({"isin":format!("IE00BKX55R3{i}"),
            "quantity":"1.0000000000","value":"2276.10"}))
                .collect::<Vec<_>>()
        );
        f["accounts"][3]["value"] = json!(15_932.73);
        let r = snapshot(&f.to_string()).unwrap();
        assert_eq!(r.holdings.len(), 7);
        assert!(r.warnings.is_empty());
        // a real mismatch skips only the portfolio; the other accounts and its stored data stay
        let r = snapshot(&with_positions(16_500.00, "0.00").to_string()).unwrap();
        assert_eq!(r.accounts.len(), 3);
        assert!(r.accounts.iter().all(|a| a.external_ref != "inv:INV_4"));
        assert!(r.holdings.is_empty() && r.holdings_fetched.is_empty());
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].contains("Portfolio 1"));
    }

    #[test]
    fn existing_liquidity_is_cleared_only_when_zero_is_reported() {
        let dir = crate::test_support::TempDir::new("raisin-liquidity");
        let vault =
            Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let connection = vault
            .add_bank_connection(ConnectorKind::Raisin, "Test".into(), "x".into())
            .unwrap();
        let import = |f: Value| {
            vault
                .clone()
                .import_raisin_snapshot(connection, f.to_string())
                .unwrap()
        };
        let balance = || {
            vault.db().unwrap().query_row(
                "SELECT balance_cents FROM accounts WHERE connection_id = ?1 AND external_ref = 'liquid:INV_4'",
                [connection],
                |row| row.get::<_, i64>(0),
            ).unwrap()
        };
        import(with_positions(16_000.00, "67.32"));
        assert_eq!(balance(), 6_732);

        let mut unavailable = with_positions(15_932.68, "0.00");
        unavailable["accounts"][3]["positionsUnavailable"] = json!(true);
        unavailable["accounts"][3]["value"] = json!("unavailable");
        let summary = import(unavailable);
        assert_eq!(summary.accounts_updated, 3);
        assert_eq!(summary.warnings.len(), 1);
        assert!(summary.warnings[0].contains("Portfolio 1"));
        assert_eq!(balance(), 6_732);

        let mut unknown = with_positions(15_932.68, "0.00");
        unknown["accounts"][3]["cash"] = Value::Null;
        import(unknown);
        assert_eq!(balance(), 6_732);

        import(with_positions(15_932.68, "0.00"));
        assert_eq!(balance(), 0);
        let entries = vault.list_sync_log(Default::default()).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[2].outcome, SyncLogOutcome::Partial);
        assert!(entries[2].message.contains("Portfolio 1"));
    }

    #[test]
    fn the_snapshot_is_stored_twice_without_duplicates() {
        let dir = crate::test_support::TempDir::new("raisin");
        let vault =
            Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
        let connection = vault
            .add_bank_connection(ConnectorKind::Raisin, "Test".into(), "x".into())
            .unwrap();
        let mut f = fixture();
        f["accounts"][1]["transactions"] = json!([
            {"id":"t1","state":"BOOKED","date":"2026-11-02","type":"PAY IN","currency":"SEK","amount":"25.50"}
        ]);
        for expected_imports in [1, 0] {
            let sum = vault
                .clone()
                .import_raisin_snapshot(connection, f.to_string())
                .unwrap();
            assert_eq!(sum.accounts_updated, 4);
            assert_eq!(sum.transactions_imported, expected_imports);
        }
        let booking: (i64, String) = vault
            .db()
            .unwrap()
            .query_row(
                "SELECT amount_cents, currency FROM transactions",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(booking, (2_550, "SEK".into()));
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

        assert!(
            vault
                .clone()
                .import_raisin_snapshot(connection, "invalid".into())
                .is_err()
        );

        vault
            .db()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER reject_raisin_account_update BEFORE UPDATE ON accounts
             BEGIN SELECT RAISE(ABORT, 'test storage failure'); END;",
            )
            .unwrap();
        assert!(
            vault
                .clone()
                .import_raisin_snapshot(connection, fixture().to_string())
                .is_err()
        );

        let entries = vault.list_sync_log(Default::default()).unwrap();
        assert_eq!(entries.len(), 5);
        assert_eq!(
            entries.iter().map(|e| e.outcome).collect::<Vec<_>>(),
            vec![
                SyncLogOutcome::Error,
                SyncLogOutcome::Error,
                SyncLogOutcome::Error,
                SyncLogOutcome::Ok,
                SyncLogOutcome::Ok
            ]
        );
        assert_eq!(entries[2].connection_id, Some(other));
        assert_eq!(entries[4].imported, 1);
    }
}
