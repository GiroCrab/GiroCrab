use super::*;
use serde_json::json;

fn fixture() -> Value {
    let account = |number: &str, internal: &str, cash: bool| {
        json!({
            "depotOrCashAccountId":{"depotId":{"id":internal},"subDepotId":if cash {json!({"depotId":{"id":internal},"subDepotNumber":"1"})}else{Value::Null}},
            "externalDepotNumber":{"externalDepotNumber":number},"externalDepotName":if cash {"Konto flex"}else{"Investmentdepot"},
            "closedFlag":false,"cashAccountContractTypeAndSubtype":if cash {json!("CURRENT_ACCOUNT")}else{Value::Null}
        })
    };
    let money = |value: &str, currency: &str| json!({"value":value,"currencyId":{"id":currency},"estimatedValueFlag":false});
    let mut groups = Vec::new();
    let mut details = Vec::new();
    for (owner, depot, cash, internal) in [
        ("Test Adult", "D1", "C1", "I1"),
        ("Test Child", "D2", "C2", "I2"),
    ] {
        let dep = account(depot, internal, false);
        let ca = account(cash, internal, true);
        groups.push(json!({"sortedDepotOwners":[{"displayName":owner}],
            "investmentDepots":[{"depotOrCashAccount":dep,"depotInventorySumAccountCurrency":money("1500.12","EUR")}],
            "managedDepots":[],"stockDepots":[],"preciousMetalDepots":[],
            "cashAccounts":[{"depotOrCashAccount":ca.clone(),"depotInventorySumAccountCurrency":money("12.34","EUR")}]}));
        let trade = |number: &str, amount: Value| {
            json!({"depotId":{"id":internal},
            "orderTransactionId":{"orderId":{"orderDate":"2025-01-01","orderNumber":number},"orderTransactionKindId":"1"},
            "bookingDate":"2025-01-02","fundPriceDate":"2025-01-03","transactionTypeName":"Kauf",
            "fund":{"isin":"DE0001234567","fundName":"Test Fund"},"paymentAmount":amount,"numberSign":"1"})
        };
        let mut neutral = trade("info", Value::Null);
        neutral["numberSign"] = json!("0");
        neutral["transactionTypeName"] = json!("Vorabpauschale");
        let mut cancel = trade("cancel", money("-10.00", "EUR"));
        cancel["isCancelationTransaction"] = json!(true);
        details.push(json!({"accountRef":depot,"kind":"investment","inventory":{
            "depot":dep,"investmentDepotInventories":[{"fund":{"isin":"DE0001234567","wkn":"123456","fundName":"Test Fund"},
                "pieces":{"value":"50.004","estimatedValueFlag":false},"inventory":money("1500.12","EUR"),
                "currentFundPrice":{"value":"60.00","currencyId":{"id":"USD"},"fundPriceDate":"2025-01-03","estimatedValueFlag":false},
                "currentExchangeRate":{"value":"2.00","baseCurrencyId":"EUR","targetCurrencyId":"USD"}}],
            "totalInventoryValueAccountCurrency":money("1500.12","EUR")},
            "transactions":[trade("one",money("123.45","EUR")),trade("two",money("1.23","USD")),neutral,cancel],
            "historicalTransactions":[{"migratedAabTransactionId":{"id":"old-1"},"depotId":{"id":internal},
                "bookingDate":"2018-01-01","priceDate":"2018-01-03","transactionTypeName":"Kauf",
                "shareName":"Test Fund","paymentAmount":money("5.00","EUR")}]}));
        details.push(json!({"accountRef":cash,"kind":"cash","cashAccountId":ca["depotOrCashAccountId"]["subDepotId"],
            "iban":{"iban":format!("DE00{cash}")},"transactions":[{
                "cashAccountId":ca["depotOrCashAccountId"]["subDepotId"],"orderOrTransactionId":{"orderId":null,
                    "transactionId":{"belegNummer":"B1","belegLfdNummer":"1","einzelgegenbuchung":""}},
                "bookingDate":"2025-01-02","valutaDate":"2025-01-03","amount":money("-23.40","EUR"),
                "transactionType":"Überweisung","reasonForPayment":"Test transfer",
                "countersideParticipant":{"accountHolder":"Test Recipient","iban":{"iban":"DE00TEST"}},
                "mandate":{"creditorIdentifier":"TESTCREDITOR","mandateReference":"TESTMANDATE"},"endToEndId":"TESTE2E"}]}));
    }
    json!({"version":1,"overview":{"ownerGroups":groups},"details":details,"totalsOnly":0})
}

#[test]
fn the_debug_log_names_layout_and_check_but_no_value() {
    let loud = fixture()
        .to_string()
        .replace("Test Adult", "Geheimname")
        .replace("Test Fund", "Geheimfonds")
        .replace("DE0001234567", "DE0007777777");
    let mut v: Value = serde_json::from_str(&loud).unwrap();
    // a list keyed by identifiers, as a portal might send it
    v["details"][0]["inventory"]["investmentDepotInventories"][0]["lots"] =
        json!({"DE0007777777":{"pieces":"7777"}});
    let mut lines = crate::depot_debug::captured(|| assert!(snapshot(&v.to_string()).is_ok()));
    assert!(lines.contains(&"fnz: holdings: 2 rows".into()));
    assert!(lines.contains(&"fnz: historical bookings: 2 rows".into()));
    assert!(lines.iter().any(
        |l| l.starts_with("fnz: holdings: 1x {currentExchangeRate:{")
            && l.contains("lots:{<id>:{pieces:str}},pieces:{estimatedValueFlag:bool,value:str}")
    ));
    assert_eq!(
        lines.last().unwrap(),
        "fnz: accepted: 4 accounts, 2 holdings, 12 bookings"
    );
    // two different checks behind the same message
    let mut places = HashSet::new();
    for (pointer, check) in [
        (
            "/details/0/inventory/investmentDepotInventories/0/pieces/value",
            "number",
        ),
        ("/details/1/transactions/0/amount/value", "amount"),
        (
            "/details/1/cashAccountId",
            "cash account id of the answer: str",
        ),
    ] {
        let mut broken = v.clone();
        *broken.pointer_mut(pointer).unwrap() = json!("geheim 7777");
        let log = crate::depot_debug::captured(|| {
            let error = snapshot(&broken.to_string()).err().unwrap();
            assert_eq!(error.to_string(), incomplete("").to_string());
        });
        let place = log[log.len() - 3].clone();
        assert!(
            place.starts_with(&format!("fnz: check failed: {check} (snapshot.rs:")),
            "{place}"
        );
        places.insert(place);
        lines.extend(log);
    }
    assert_eq!(places.len(), 3);
    for line in lines {
        assert!(!line.to_lowercase().contains("geheim"), "{line}");
        assert!(!line.contains("777") && !line.contains("1500"), "{line}");
    }
}

#[test]
fn imports_both_owners_depots_and_cash_with_stable_ids_and_correct_currencies() {
    let r = snapshot(&fixture().to_string()).unwrap();
    assert_eq!(r.accounts.len(), 4);
    assert_eq!(r.transactions.len(), 12);
    assert_eq!(r.holdings.len(), 2);
    assert_eq!(r.holdings_fetched, vec!["D1", "D2"]);
    assert_eq!(r.accounts[2].owner, "Test Child");
    assert_eq!(r.accounts[1].iban, "DE00C1");
    assert_eq!(r.holdings[0].holding.quantity, 50.004);
    assert_eq!(r.holdings[0].holding.current_price_cents, 3000); // USD quote normalized using EUR/USD
    assert_eq!(r.holdings[0].holding.purchase_price_cents, 0); // unknown, not guessed from lifetime gains
    assert_eq!(r.transactions[1].currency, "USD");
    assert_eq!(r.transactions[2].amount_cents, 0);
    assert_eq!(r.transactions[3].amount_cents, -1000);
    assert!(r.transactions[3].booking_text.contains("Storno"));
    assert_eq!(r.transactions[0].value_date, ""); // pricing date is not a value date
    let cash = r
        .transactions
        .iter()
        .find(|t| t.account_ref == "C2")
        .unwrap();
    assert_eq!(cash.amount_cents, -2340);
    assert_eq!(cash.value_date, "2025-01-03");
    assert_eq!(cash.end_to_end_id, "TESTE2E");
    assert_eq!(cash.mandate_id, "TESTMANDATE");
    assert_eq!(cash.creditor_id, "TESTCREDITOR");
}

#[test]
fn rejects_incomplete_wrong_account_and_duplicate_transactions() {
    for (pointer, value) in [
        ("/details/0/transactions", Value::Null),
        ("/details/0/accountRef", json!("UNKNOWN")),
        ("/details/0/transactions/0/depotId/id", json!("OTHER")),
        ("/details/1/cashAccountId/subDepotNumber", json!("OTHER")),
        (
            "/details/1/transactions/0/orderOrTransactionId/transactionId/belegNummer",
            Value::Null,
        ),
        (
            "/details/0/inventory/investmentDepotInventories/0/currentExchangeRate/value",
            json!("0"),
        ),
        (
            "/details/0/inventory/investmentDepotInventories/0/currentExchangeRate/targetCurrencyId",
            json!("GBP"),
        ),
        (
            "/details/0/inventory/investmentDepotInventories/0/inventory/value",
            json!("999"),
        ),
        ("/details/0/transactions/0/paymentAmount", Value::Null),
        (
            "/details/0/historicalTransactions/0/paymentAmount",
            Value::Null,
        ),
    ] {
        let mut v = fixture();
        *v.pointer_mut(pointer).unwrap() = value;
        assert!(snapshot(&v.to_string()).is_err(), "{pointer}");
    }
    let mut v = fixture();
    let row = v["details"][0]["transactions"][0].clone();
    v["details"][0]["transactions"]
        .as_array_mut()
        .unwrap()
        .push(row);
    assert!(snapshot(&v.to_string()).is_err());
    let mut v = fixture();
    v["details"].as_array_mut().unwrap().pop();
    assert!(snapshot(&v.to_string()).is_err());
    // Missing account IDs on every side must not pass as null == null.
    let mut v = fixture();
    v["overview"]["ownerGroups"][0]["cashAccounts"][0]["depotOrCashAccount"]["depotOrCashAccountId"]
        ["subDepotId"] = Value::Null;
    v["details"][1]["cashAccountId"] = Value::Null;
    v["details"][1]["transactions"][0]["cashAccountId"] = Value::Null;
    assert!(snapshot(&v.to_string()).is_err());
}

#[test]
fn booked_order_replaces_its_pending_cash_row() {
    let dir = crate::test_support::TempDir::new("fnz-order");
    let vault = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    let connection = vault
        .add_bank_connection(
            crate::models::ConnectorKind::Fnz,
            "Test FNZ".into(),
            "test".into(),
        )
        .unwrap();
    let live = || {
        vault
            .db()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM transactions t JOIN accounts a ON a.id = t.account_id
                  WHERE a.external_ref = 'C1' AND t.deleted_ms IS NULL",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    let mut ordered = fixture();
    ordered["details"][1]["transactions"][0]["orderOrTransactionId"] = json!({
        "orderId":{"orderDate":"2025-01-02","orderNumber":"O1"},"transactionId":null});
    vault
        .clone()
        .import_fnz_snapshot(connection, ordered.to_string())
        .unwrap();
    assert_eq!(live(), 1);
    let mut booked = ordered.clone();
    booked["details"][1]["transactions"][0]["orderOrTransactionId"]["transactionId"] =
        json!({"belegNummer":"B1","belegLfdNummer":"1","einzelgegenbuchung":""});
    vault
        .clone()
        .import_fnz_snapshot(connection, booked.to_string())
        .unwrap();
    assert_eq!(live(), 1);
}

#[test]
fn repeated_sync_is_idempotent_and_empty_inventory_clears_positions() {
    let dir = crate::test_support::TempDir::new("fnz-snapshot");
    let vault = Vault::open(dir.join("vault.db").to_string_lossy().into(), vec![7; 32]).unwrap();
    let connection = vault
        .add_bank_connection(
            crate::models::ConnectorKind::Fnz,
            "Test FNZ".into(),
            "test".into(),
        )
        .unwrap();
    let first = vault
        .clone()
        .import_fnz_snapshot(connection, fixture().to_string())
        .unwrap();
    assert_eq!(first.accounts_updated, 4);
    assert_eq!(first.transactions_imported, 12);
    assert_eq!(
        vault
            .clone()
            .import_fnz_snapshot(connection, fixture().to_string())
            .unwrap()
            .transactions_imported,
        0
    );
    let depot = vault
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.account_number == "D1")
        .unwrap();
    assert_eq!(vault.list_holdings(depot.id).unwrap().len(), 1);
    let mut broken = fixture();
    broken["details"][0]["transactions"] = Value::Null;
    assert!(
        vault
            .clone()
            .import_fnz_snapshot(connection, broken.to_string())
            .is_err()
    );
    assert_eq!(vault.list_holdings(depot.id).unwrap().len(), 1);
    let mut empty = fixture();
    empty["overview"]["ownerGroups"][0]["investmentDepots"][0]["depotInventorySumAccountCurrency"]
        ["value"] = json!("0.00");
    empty["details"][0]["inventory"]["totalInventoryValueAccountCurrency"]["value"] = json!("0.00");
    empty["details"][0]["inventory"]["investmentDepotInventories"] = json!([]);
    vault
        .clone()
        .import_fnz_snapshot(connection, empty.to_string())
        .unwrap();
    assert!(vault.list_holdings(depot.id).unwrap().is_empty());
}

#[test]
fn depot_transactions_become_security_transactions_with_direction_and_units() {
    let mut f = fixture();
    let money =
        |value: &str| json!({"value":value,"currencyId":{"id":"EUR"},"estimatedValueFlag":false});
    let mk = |number: &str, kind: &str, name: &str, pay: Value, pieces: &str| {
        json!({"depotId":{"id":"I1"},
            "orderTransactionId":{"orderId":{"orderDate":"2025-02-01","orderNumber":number},"orderTransactionKindId":kind},
            "bookingDate":"2025-02-02","fundPriceDate":"2025-02-01","transactionTypeName":name,
            "fund":{"isin":"DE0001234567","wkn":"123456","fundName":"Test Fund"},
            "paymentAmount":pay,"pieces":{"value":pieces,"estimatedValueFlag":false},"numberSign":"1"})
    };
    let mut vorab = mk("vorab", "5", "Vorabpauschale", Value::Null, "0");
    vorab["numberSign"] = json!("0");
    // distribution without units is kept; an info line without units and amount is not
    let mut no_units = mk(
        "ohne",
        "3",
        "Fondsertrag (Ausschüttung)",
        money("2.00"),
        "1",
    );
    no_units.as_object_mut().unwrap().remove("pieces");
    let mut info = mk("info", "5", "Entgeltermittlung", Value::Null, "0");
    info.as_object_mut().unwrap().remove("pieces");
    info["numberSign"] = json!("0");
    let mut cancelled = mk("c", "1", "Kauf", money("50.00"), "1");
    cancelled["wasCanceled"] = json!(true);
    f["details"][0]["transactions"] = json!([
        mk("plan", "1", "Ansparplan", money("100.00"), "2.5"),
        mk("kauf", "1", "Kauf", money("30.00"), "3"),
        mk(
            "wieder",
            "3",
            "Wiederanlage Fondsertrag",
            money("4.00"),
            "0.5"
        ),
        mk(
            "ausschuettung",
            "3",
            "Fondsertrag (Ausschüttung)",
            money("4.00"),
            "10"
        ),
        mk(
            "entgelt",
            "7",
            "Entgeltbelastung über Konto",
            money("-1.00"),
            "0"
        ),
        vorab,
        mk("verkauf", "2", "Verkauf", money("-60.00"), "-6"),
        mk("neu", "9", "Kapitalmaßnahme", money("1.00"), "1"),
        no_units,
        info,
        cancelled,
        // no units: stays a plain booking
        json!({"depotId":{"id":"I1"},
            "orderTransactionId":{"orderId":{"orderDate":"2025-02-01","orderNumber":"x"},"orderTransactionKindId":"1"},
            "bookingDate":"2025-02-02","transactionTypeName":"Kauf","fund":{"isin":"DE0001234567","fundName":"Test Fund"},
            "paymentAmount":money("9.00"),"numberSign":"1"})
    ]);
    let r = snapshot(&f.to_string()).unwrap();
    let d1: Vec<_> = r
        .security_transactions
        .iter()
        .filter(|s| s.account_ref == "D1")
        .collect();
    let dirs: Vec<_> = d1.iter().map(|s| s.transaction.direction).collect();
    use SecurityDirection::*;
    assert_eq!(
        dirs,
        [Buy, Buy, Buy, Dividend, Fee, Sell, Other, Dividend],
        "cancelled, unit-less trades and amount-less info lines are skipped"
    );
    let plan = &d1[0].transaction;
    assert_eq!(plan.quantity, 2.5);
    assert_eq!(plan.value_cents, 10000);
    assert_eq!(plan.price_cents, 4000);
    assert_eq!(plan.currency, "EUR");
    assert_eq!(plan.isin, "DE0001234567");
    assert_eq!(plan.wkn, "123456");
    assert_eq!(plan.booking_text, "Ansparplan");
    assert_eq!(d1[5].transaction.quantity, 6.0); // sold units are unsigned
    assert_eq!(d1[5].transaction.value_cents, 6000);
    // same key as the booking, so both stay in step
    let bookings: Vec<_> = r
        .transactions
        .iter()
        .filter(|t| t.account_ref == "D1")
        .collect();
    assert!(
        d1.iter()
            .all(|s| bookings.iter().any(|b| b.external_id == s.external_id))
    );
}

#[test]
fn security_transactions_are_stored_once_across_syncs() {
    let mut f = fixture();
    f["details"][0]["transactions"] = json!([{"depotId":{"id":"I1"},
        "orderTransactionId":{"orderId":{"orderDate":"2025-02-01","orderNumber":"a"},"orderTransactionKindId":"1"},
        "bookingDate":"2025-02-02","fundPriceDate":"2025-02-01","transactionTypeName":"Kauf",
        "fund":{"isin":"DE0001234567","wkn":"123456","fundName":"Test Fund"},
        "paymentAmount":{"value":"10.00","currencyId":{"id":"EUR"},"estimatedValueFlag":false},
        "pieces":{"value":"1","estimatedValueFlag":false},"numberSign":"1"}]);
    let json = f.to_string();
    let dir = crate::test_support::TempDir::new("girocrab-fnz-sec");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let conn = v
        .add_bank_connection(
            crate::models::ConnectorKind::Fnz,
            "FNZ Test".into(),
            "test".into(),
        )
        .unwrap();
    for _ in 0..2 {
        v.clone().import_fnz_snapshot(conn, json.clone()).unwrap();
        // the second login-level choice question never applies to the first connection
        let refs: Vec<String> = v
            .connection_account_choices(conn)
            .unwrap()
            .into_iter()
            .map(|c| c.account_ref)
            .collect();
        v.clone()
            .set_connection_account_choices(conn, refs)
            .unwrap();
    }
    let depot = v
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.account_number == "D1" || a.name.contains("Investmentdepot"))
        .unwrap();
    let list = v.list_security_transactions(depot.id).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].quantity, 1.0);
    assert_eq!(list[0].direction, SecurityDirection::Buy);
}

/// Per-account error isolation: a detail row the connector could not fetch
/// ("notFetched") is accepted – the account keeps its overview balance and its
/// stored data, nothing here counts as completely fetched this round.
#[test]
fn accepts_a_not_fetched_account_and_fetches_nothing_for_it() {
    let mut f = fixture();
    f["details"][0]["kind"] = json!("notFetched");
    let r = snapshot(&f.to_string()).unwrap();
    assert!(r.holdings.iter().all(|h| h.account_ref != "D1"));
    assert!(!r.holdings_fetched.contains(&"D1".to_string()));
    assert!(r.transactions.iter().all(|t| t.account_ref != "D1"));
    // The untouched accounts are still complete: one depot (D2) with its
    // holdings and every cash transaction.
    assert_eq!(r.holdings.len(), 1);
    assert_eq!(r.holdings_fetched, vec!["D2"]);
    assert!(
        r.transactions
            .iter()
            .any(|t| t.account_ref == "C1" || t.account_ref == "C2")
    );
}

/// `hold_prefix` (removes stored order rows missing from the fetch) applies
/// only when every cash account was read: a notFetched cash account keeps the
/// stored orders of the login until it is fetched completely again.
#[test]
fn a_not_fetched_cash_account_keeps_stored_orders() {
    // One pending order on cash account C1; the other cash account C2 comes
    // complete, so the snapshot is otherwise fully fetched.
    let order = json!({
        "cashAccountId": {"depotId":{"id":"I1"},"subDepotNumber":"1"},
        "orderOrTransactionId": {"orderId": {"orderDate":"2025-01-05","orderNumber":"O-1"},
            "transactionId": null},
        "bookingDate": "2025-01-05", "valutaDate": "2025-01-05",
        "amount": {"value":"-99.00","currencyId":{"id":"EUR"},"estimatedValueFlag":false},
        "transactionType": "Kauf (vorgemerkt)"
    });
    let mut f = fixture();
    let mut cash = f["details"][1].clone(); // C1's cash detail
    let mut txs = cash["transactions"].as_array().unwrap().clone();
    txs.push(order.clone());
    cash["transactions"] = Value::Array(txs);
    f["details"][1] = cash;

    let dir = crate::test_support::TempDir::new("girocrab-fnz-orders");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![3u8; 32],
    )
    .unwrap();
    let conn = v
        .add_bank_connection(
            crate::models::ConnectorKind::Fnz,
            "FNZ Orders".into(),
            "test".into(),
        )
        .unwrap();
    let orders = |v: &Vault| {
        let db = v.db().unwrap();
        let mut q = db
            .prepare("SELECT external_id FROM transactions WHERE external_id LIKE 'fnz:order:%' AND deleted_ms IS NULL")
            .unwrap();
        q.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    // First sync: the order is stored.
    v.clone().import_fnz_snapshot(conn, f.to_string()).unwrap();
    assert_eq!(orders(&v).len(), 1);
    // The account's detail failed (notFetched): the stored order stays,
    // although the fetch no longer lists it.
    let mut g = fixture();
    g["details"][1]["kind"] = json!("notFetched");
    v.clone().import_fnz_snapshot(conn, g.to_string()).unwrap();
    assert_eq!(
        orders(&v).len(),
        1,
        "notFetched cash account keeps its orders"
    );
    // Complete fetch without the order: it was executed and is removed.
    v.clone()
        .import_fnz_snapshot(conn, fixture().to_string())
        .unwrap();
    assert_eq!(orders(&v).len(), 0);
    std::fs::remove_file(dir.join("v.db")).ok();
}

/// One row of the depot journal; `pay` is amount and currency.
fn journal(date: &str, name: &str, isin: &str, pay: Option<(&str, &str)>, units: &str) -> Value {
    json!({"depotId":{"id":"I1"},
        "orderTransactionId":{"orderId":{"orderDate":date,"orderNumber":"1"},"orderTransactionKindId":isin},
        "bookingDate":date,"transactionTypeName":name,
        "fund":{"isin":isin,"wkn":"123456","fundName":"Test Fund"},
        "paymentAmount":pay.map(|(v, c)| json!({"value":v,"currencyId":{"id":c},"estimatedValueFlag":false})),
        "pieces":(!units.is_empty()).then(|| json!({"value":units,"estimatedValueFlag":false})),
        "numberSign":if pay.is_none() {"0"} else {"1"}})
}

const FUND: &str = "DE0001234567";
const REINVESTED: &str = "Wiederanlage Fondsertrag";

struct Fnz {
    dir: crate::test_support::TempDir,
    v: Arc<Vault>,
    conn: i64,
}

impl Fnz {
    fn open(dir: &crate::test_support::TempDir) -> Arc<Vault> {
        Vault::open(dir.join("v.db").to_string_lossy().into(), vec![3u8; 32]).unwrap()
    }

    fn new(tag: &str) -> Self {
        let dir = crate::test_support::TempDir::new(tag);
        let v = Self::open(&dir);
        let conn = v
            .add_bank_connection(
                crate::models::ConnectorKind::Fnz,
                "FNZ Test".into(),
                "test".into(),
            )
            .unwrap();
        Self { dir, v, conn }
    }

    /// Fetches the journal `rows` for depot D1.
    fn fetch(&self, rows: Value) {
        let mut f = fixture();
        f["details"][0]["transactions"] = rows;
        self.v
            .clone()
            .import_fnz_snapshot(self.conn, f.to_string())
            .unwrap();
    }

    fn rows(&self, direction: SecurityDirection) -> Vec<SecurityTransaction> {
        let accounts = self.v.list_accounts().unwrap();
        let depot = accounts.iter().find(|a| a.account_number == "D1").unwrap();
        let mut rows = self.v.list_security_transactions(depot.id).unwrap();
        rows.retain(|t| t.direction == direction);
        rows
    }

    /// (date, amount, currency) of the distributions, newest first.
    fn distributions(&self) -> Vec<(String, i64, String)> {
        self.rows(SecurityDirection::Dividend)
            .into_iter()
            .map(|t| (t.booking_date, t.value_cents, t.currency))
            .collect()
    }
}

fn got(date: &str, cents: i64, currency: &str) -> (String, i64, String) {
    (date.into(), cents, currency.into())
}

#[test]
fn a_reinvestment_counts_as_distribution_beside_its_purchase() {
    let f = Fnz::new("girocrab-fnz-reinvest");
    let journal_rows = json!([
        journal(
            "2025-01-06",
            REINVESTED,
            FUND,
            Some(("100.00", "USD")),
            "0.5"
        ),
        journal(
            "2025-01-15",
            "Ansparplan",
            FUND,
            Some(("50.00", "EUR")),
            "0.3"
        ),
        journal("2025-04-03", "Fondsertrag (Ausschüttung)", FUND, None, ""),
        journal(
            "2025-04-04",
            REINVESTED,
            FUND,
            Some(("80.00", "USD")),
            "0.4"
        ),
        journal(
            "2025-05-02",
            "Depotführungsentgelt",
            FUND,
            Some(("-9.00", "EUR")),
            "0"
        ),
    ]);
    // a repeated fetch adds nothing
    for _ in 0..2 {
        f.fetch(journal_rows.clone());
        assert_eq!(
            f.distributions(),
            [
                got("2025-04-04", 8000, "USD"),
                got("2025-01-06", 10000, "USD")
            ]
        );
    }
    let first = &f.rows(SecurityDirection::Dividend)[1];
    assert_eq!((first.isin.as_str(), first.quantity), (FUND, 0.0));
    assert!(first.net_only, "gross amount and tax are unknown");
    let buys: Vec<_> = f
        .rows(SecurityDirection::Buy)
        .iter()
        .map(|t| (t.quantity, t.value_cents))
        .collect();
    assert_eq!(buys, [(0.4, 8000), (0.3, 5000), (0.5, 10000)]);
    let year =
        f.v.distribution_summary(vec![], "2025-01-01".into(), "2025-12-31".into())
            .unwrap();
    assert_eq!(year.len(), 1);
    assert_eq!(
        (year[0].amounts.net_cents, year[0].amounts.count),
        (18000, 2)
    );
    assert_eq!(year[0].securities[0].key, FUND);
}

#[test]
fn a_distribution_stated_with_its_amount_counts_alone() {
    let f = Fnz::new("girocrab-fnz-stated");
    let again = journal("2025-02-04", REINVESTED, FUND, Some(("4.00", "EUR")), "0.5");
    let other = "LU0001234567";
    let of_other = journal("2025-02-04", REINVESTED, other, Some(("7.00", "EUR")), "1");
    let info = |pay| journal("2025-02-03", "Fondsertrag", FUND, pay, "");
    f.fetch(json!([info(None), again, of_other]));
    let mut before: Vec<_> = f.distributions().iter().map(|d| d.1).collect();
    before.sort_unstable();
    assert_eq!(before, [400, 700]);
    // the portal adds the amount later: the derived row goes, the other fund's stays
    f.fetch(json!([info(Some(("5.00", "EUR"))), again, of_other]));
    let mut after: Vec<_> = f.distributions().iter().map(|d| d.1).collect();
    after.sort_unstable();
    assert_eq!(after, [500, 700]);
}

/// What an earlier version stored: the purchase alone, read with the rules of that version.
#[test]
fn reinvestments_already_stored_count_when_the_vault_is_opened() {
    let f = Fnz::new("girocrab-fnz-stored");
    let row = journal(
        "2025-01-06",
        REINVESTED,
        FUND,
        Some(("100.00", "USD")),
        "0.5",
    );
    f.fetch(json!([row]));
    f.v.db()
        .unwrap()
        .execute_batch(
            "DELETE FROM security_transactions WHERE direction = 'dividend';
             UPDATE settings SET value = '1' WHERE key = 'activities.version'",
        )
        .unwrap();
    assert!(f.distributions().is_empty());
    let Fnz { dir, v, conn } = f;
    drop(v);
    let v = Fnz::open(&dir);
    let f = Fnz { dir, v, conn };
    assert_eq!(f.distributions(), [got("2025-01-06", 10000, "USD")]);
    assert_eq!(f.rows(SecurityDirection::Buy).len(), 1);
    // and the next fetch does not double it
    f.fetch(json!([row]));
    assert_eq!(f.distributions().len(), 1);
}
