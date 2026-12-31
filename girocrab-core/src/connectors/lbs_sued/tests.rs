//! Pages with the portal's structure (2026-12); every name, number and amount is made up.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use super::*;
use crate::secret::SecretString;

const LOGIN: &str = r#"<html><head><title>LBS Online-Vertragsauskunft</title></head><body>
<form class="form" name="loginForm" action="guiServlet" method="post">
<input type="hidden" name="REQ_ID" value="LOGIN" /><input type="hidden" name="CSRF_TOKEN"
 value="T0" /><input type="text" value="" id="IN_ID" name="IN_ID">
<input type="password" value="" id="IN_PIN" name="IN_PIN"><input type="submit" value="Login"></form></body></html>"#;

const OVERVIEW: &str = r#"<html><body><a href="guiServlet?REQ_ID=BSVUEB&amp;CSRF_TOKEN=T1">Übersicht</a><a href="guiServlet?REQ_ID=LOGOFF&amp;CSRF_TOKEN=T1">Logoff</a>
<form action="guiServlet" method="post"><input type="hidden" name="CSRF_TOKEN" value="T1">
<table summary="Konten"><thead><tr class="tableHeadline"><th colspan="6">Ihre Konten</th></tr></thead><tbody>
<tr class="tableSection"><th class="radio"></th><th>Vertragsnummer</th><th>Bausparsumme / Darlehen</th><th>Kontostand am 24.12.2026</th><th>Kontoart</th><th>Ihr Tarif</th></tr>
<tr class="odd"><td class="radio"><input type="radio" name="REQ_BO_ID" value="0000000001" checked /></td>
<td style="x">1000000001</td><td class="rightalign">33.000,00 EUR</td><td class="rightalign">-12.345,67 EUR</td><td>Darlehen</td><td class="last">Musterkredit</td></tr>
<tr class="even"><td class="radio"><input type="radio" name="REQ_BO_ID" value="0000000002"
 /></td><td style="x">1000000002 x</td><td class="rightalign">10.000,00 EUR</td><td class="rightalign">&nbsp </td><td>Sparkonto</td><td class="last">Mustertarif</td></tr>
<!-- <tr class="odd"><td><input type="radio" name="REQ_BO_ID" value="3"></td><td><span>0,00</span></td></tr> --></tbody>
</table><input type="submit" name="REQ_ID.BSVKTD" value="Kontodetails anzeigen">
<input type="submit" name="REQ_ID.BSVUMS" value="Kontoums&auml;tze anzeigen"></form>
<table><tr><td>Einzahlungen im laufenden Jahr</td><td>1.234,00 EUR</td></tr></table></body></html>"#;

/// The overview again, later in the session: new token, new radio values.
const OVERVIEW_2: &str = r#"<html><body><a href="guiServlet?REQ_ID=BSVUEB&amp;CSRF_TOKEN=T2">Übersicht</a><a href="guiServlet?REQ_ID=LOGOFF&amp;CSRF_TOKEN=T2">Logoff</a><form action="guiServlet" method="post"><input type="hidden" name="CSRF_TOKEN" value="T2">
<table><tr class="odd"><td><input type="radio" name="REQ_BO_ID" value="700000001" checked /></td><td>1000000001</td><td>33.000,00 EUR</td><td>-12.345,67 EUR</td><td>Darlehen</td><td>Musterkredit</td></tr>
<tr class="even"><td><input type="radio" name="REQ_BO_ID" value="700000002" /></td><td>1000000002 x</td><td>10.000,00 EUR</td><td>&nbsp </td><td>Sparkonto</td><td>Mustertarif</td></tr></table></form></body></html>"#;

const LOAN: &str = r#"<html><body><a href="guiServlet?REQ_ID=BSVUEB&amp;CSRF_TOKEN=L1">Übersicht</a><a href="guiServlet?REQ_ID=LOGOFF&amp;CSRF_TOKEN=L1">Logoff</a><h1>Ihre Ums&auml;tze</h1><p>Vertragsnr. 1000000001&nbsp;</p><table><tr><td>Ihre Ums&auml;tze</td></tr>
<tr><td>Buchungsdatum</td><td>Wertstellungsdatum</td><td>Betrag</td><td>Buchungstext</td></tr>
<tr><td>17.11.2026</td><td>18.11.2026</td><td>-20,15 EUR</td><td>Zinsen</td></tr>
<tr><td>02.11.2026</td><td>01.11.2026</td><td>321,00 EUR</td><td>Tilgungsleistung</td></tr>
<tr><td>07.03.2023</td><td>07.03.2023</td><td>-20.000,00 EUR</td><td>Darlehensauszahlung</td></tr>
</table></body></html>"#;

const SAVINGS: &str = r#"<html><body><a href="guiServlet?REQ_ID=BSVUEB&amp;CSRF_TOKEN=S2">Übersicht</a><a href="guiServlet?REQ_ID=LOGOFF&amp;CSRF_TOKEN=S2">Logoff</a><h1>Ihre Ums&auml;tze</h1><p>Vertragsnr. 1000000002</p><table>
<tr><td>16.11.2026</td><td>16.11.2026</td><td>-1.000,00 EUR</td><td>Auszahlung</td></tr>
</table></body></html>"#;

fn context() -> ConnectContext {
    ConnectContext {
        connection_id: 1,
        login_name: "muster".into(),
        secret: SecretString::new("ge heim&ä".into()),
        since: "2019-01-01".into(),
        ..Default::default()
    }
}

/// A portal answering `answers` in turn; records the request line and body of each request.
fn portal(answers: Vec<&'static str>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/lbs-sued/guiServlet",
        listener.local_addr().unwrap().port()
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for answer in answers {
            let (mut s, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            let (head, body) = loop {
                let n = s.read(&mut buf).unwrap();
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let len = head
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")?
                                .trim()
                                .parse()
                                .ok()
                        })
                        .unwrap_or(0usize);
                    if body.len() >= len {
                        break (head.to_string(), body.to_string());
                    }
                }
                if n == 0 {
                    return;
                }
            };
            let line = head
                .lines()
                .next()
                .unwrap_or_default()
                .replace(" HTTP/1.1", "");
            log.lock()
                .unwrap()
                .push(format!("{line} {body}").trim().to_string());
            // the real pages are ISO-8859-1
            let bytes: Vec<u8> = answer.chars().map(|c| c as u8).collect();
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=ISO-8859-1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            let _ = s.write_all(&bytes);
        }
    });
    (url, seen)
}

#[test]
fn the_overview_lists_loan_and_savings_contract() {
    let c = parse_contracts(&clean(OVERVIEW)).unwrap();
    assert_eq!(c.len(), 2);
    assert_eq!(
        (
            c[0].number.as_str(),
            c[0].name.as_str(),
            c[0].kind,
            c[0].balance_cents
        ),
        (
            "1000000001",
            "Darlehen Musterkredit",
            AccountKind::Loan,
            Some(-12_345_67)
        )
    );
    // terminated: marked behind the number, no balance shown, which is not a balance of 0
    assert_eq!(
        (
            c[1].number.as_str(),
            c[1].name.as_str(),
            c[1].kind,
            c[1].balance_cents
        ),
        (
            "1000000002",
            "Bausparvertrag Mustertarif",
            AccountKind::BuildingSavings,
            None
        )
    );
    assert_eq!(
        balance_date(&clean(OVERVIEW)).as_deref(),
        Some("2026-12-24")
    );
}

#[test]
fn a_contract_that_cannot_be_read_is_an_error() {
    for broken in [
        OVERVIEW.replace("-12.345,67 EUR", "unbekannt"),
        OVERVIEW.replace(">1000000001</td>", "></td>"),
        OVERVIEW.replace("<td class=\"last\">Musterkredit</td>", ""),
        OVERVIEW.replace("1000000002 x", "1000000001"),
        "<html><body>Wartung</body></html>".to_string(),
    ] {
        assert_ne!(broken, OVERVIEW);
        assert!(parse_contracts(&clean(&broken)).is_err());
    }
}

#[test]
fn bookings_keep_their_sign_and_start_at_since() {
    let loan = &parse_contracts(&clean(OVERVIEW)).unwrap()[0];
    let b = parse_bookings(LOAN, loan, "2026-11-02").unwrap();
    let got: Vec<_> = b
        .iter()
        .map(|b| {
            (
                b.booking_date.as_str(),
                b.value_date.as_str(),
                b.amount_cents,
                b.counterparty.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("2026-11-17", "2026-11-18", -20_15, "Zinsen"),
            ("2026-11-02", "2026-11-01", 321_00, "Tilgungsleistung"),
        ]
    );
    assert_eq!(parse_bookings(LOAN, loan, "2019-01-01").unwrap().len(), 3);
}

#[test]
fn bookings_of_another_contract_or_with_gaps_are_refused() {
    let contracts = parse_contracts(&clean(OVERVIEW)).unwrap();
    assert!(parse_bookings(LOAN, &contracts[1], "2019-01-01").is_err());
    let gap = LOAN.replace("321,00 EUR", "");
    assert!(parse_bookings(&gap, &contracts[0], "2019-01-01").is_err());
}

#[test]
fn weekday_prefixed_or_truncated_dates_are_refused_instead_of_skipped() {
    let loan = &parse_contracts(&clean(OVERVIEW)).unwrap()[0];
    for bad_date in ["Di 17.11.2026", "17.11.", "17/11"] {
        let page = LOAN.replace("17.11.2026", bad_date);
        assert!(
            parse_bookings(&page, loan, "2019-01-01").is_err(),
            "{bad_date} must not be silently skipped"
        );
    }
}

#[test]
fn booking_rows_with_malformed_numeric_dates_are_refused_instead_of_skipped() {
    let loan = &parse_contracts(&clean(OVERVIEW)).unwrap()[0];
    for bad_date in [
        "17112026",
        "17. 11. 2026",
        "17. November 2026",
        "17 Nov 2026",
        "17–11–2026",
    ] {
        let page = LOAN.replace(
            "<td>17.11.2026</td><td>18.11.2026</td><td>-20,15 EUR</td><td>Zinsen</td>",
            &format!("<td>{bad_date}</td><td></td><td>-20,15 EUR</td><td>Zinsen</td>"),
        );
        assert_ne!(page, LOAN);
        assert!(
            parse_bookings(&page, loan, "2019-01-01").is_err(),
            "{bad_date} must not be skipped as a header"
        );
    }
}

#[test]
fn form_values_are_sent_in_the_portal_charset() {
    assert_eq!(
        form_body(&[("a", "ä &="), ("b", "€")]).as_str(),
        "a=%E4+%26%3D&b=%26%238364%3B"
    );
}

#[tokio::test]
async fn login_fetch_and_logout() {
    let (url, seen) = portal(vec![LOGIN, OVERVIEW, LOAN, OVERVIEW_2, SAVINGS, "bye"]);
    let mut c = LbsSuedConnector::with_portal(url);
    let ctx = context();
    assert!(matches!(c.begin(&ctx).await.unwrap(), Phase::Ready));
    let r = c.fetch(&ctx).await.unwrap();
    c.finish(&ctx).await;
    assert_eq!((r.accounts.len(), r.transactions.len()), (2, 4));
    assert!(r.warnings.is_empty() && r.accounts_complete);
    assert_eq!(r.balances_reported, ["lbs-sued-1000000001"]);
    assert_eq!(r.balances_unknown, ["lbs-sued-1000000002"]);
    assert_eq!(
        *seen.lock().unwrap(),
        [
            "GET /lbs-sued/guiServlet",
            "POST /lbs-sued/guiServlet REQ_ID=LOGIN&CSRF_TOKEN=T0&IN_ID=muster&IN_PIN=ge+heim%26%E4",
            "POST /lbs-sued/guiServlet CSRF_TOKEN=T1&REQ_BO_ID=0000000001&REQ_ID.BSVUMS=Kontoums%E4tze+anzeigen",
            "GET /lbs-sued/guiServlet?REQ_ID=BSVUEB&CSRF_TOKEN=L1",
            "POST /lbs-sued/guiServlet CSRF_TOKEN=T2&REQ_BO_ID=700000002&REQ_ID.BSVUMS=Kontoums%E4tze+anzeigen",
            "GET /lbs-sued/guiServlet?REQ_ID=LOGOFF&CSRF_TOKEN=S2",
        ]
    );
}

#[tokio::test]
async fn a_refused_login_is_tried_only_once() {
    let (url, seen) = portal(vec![LOGIN, LOGIN]);
    let mut c = LbsSuedConnector::with_portal(url);
    let r = c.begin(&context()).await;
    assert!(matches!(r, Err(CoreError::Authentication { .. })));
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn an_ended_session_stops_the_fetch() {
    let (url, _) = portal(vec![LOGIN, OVERVIEW, LOGIN]);
    let mut c = LbsSuedConnector::with_portal(url);
    c.begin(&context()).await.unwrap();
    let r = c.fetch(&context()).await;
    assert!(matches!(r, Err(CoreError::Authentication { .. })));
}

#[tokio::test]
async fn one_unreadable_booking_page_keeps_the_other_contract() {
    let (url, _) = portal(vec![LOGIN, OVERVIEW, "Fehler", OVERVIEW_2, SAVINGS]);
    let mut c = LbsSuedConnector::with_portal(url);
    c.begin(&context()).await.unwrap();
    let r = c.fetch(&context()).await.unwrap();
    assert_eq!((r.accounts.len(), r.transactions.len()), (2, 1));
    assert_eq!(r.warnings.len(), 1);
}

/// A contract kept as a MoneyMoney import (text as counterparty) is taken over with its
/// bookings, also those with a text as short as "VL" and several alike in one month.
#[test]
fn an_imported_contract_is_taken_over_without_duplicates() {
    use crate::connectors::store_fetch;
    use crate::models::ConnectorKind;

    let dir = crate::test_support::TempDir::new("lbs-import");
    let v = crate::vault::Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![5u8; 32],
    )
    .unwrap();
    let csv = "Datum;Name;Verwendungszweck;Betrag;Kategorie;Notiz\n\
        08.10.2026;VL;;40,00;;\n08.09.2026;VL;;40,00;;\n19.10.2026;Zinsen;;-20,15;;\n";
    let imported = v
        .import_moneymoney_data(csv.into(), "t.csv".into(), None, true, true)
        .unwrap()
        .account_id;
    v.db()
        .unwrap()
        .execute(
            "UPDATE accounts SET account_number = '1000000001' WHERE id = ?1",
            [imported],
        )
        .unwrap();

    let contract = parse_contracts(&clean(OVERVIEW)).unwrap().remove(0);
    let page = "<h1>Ihre Ums&auml;tze</h1><p>1000000001</p><table>\
        <tr><td>08.11.2026</td><td>08.11.2026</td><td>40,00 EUR</td><td>VL</td></tr>\
        <tr><td>19.10.2026</td><td>19.10.2026</td><td>-20,15 EUR</td><td>Zinsen</td></tr>\
        <tr><td>08.10.2026</td><td>08.10.2026</td><td>40,00 EUR</td><td>VL</td></tr>\
        <tr><td>08.09.2026</td><td>08.09.2026</td><td>40,00 EUR</td><td>VL</td></tr></table>";
    let conn = v
        .add_bank_connection(ConnectorKind::LbsSued, String::new(), "muster".into())
        .unwrap();
    for _ in 0..2 {
        let fetch = FetchResult {
            accounts: vec![contract.account("2026-12-24")],
            transactions: parse_bookings(page, &contract, "2019-01-01").unwrap(),
            ..Default::default()
        };
        store_fetch(&v, ConnectorKind::LbsSued, conn, fetch).unwrap();
        let count =
            |sql: &str| -> i64 { v.db().unwrap().query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(
            count("SELECT count(*) FROM accounts WHERE deleted_ms IS NULL"),
            1
        );
        assert_eq!(
            count("SELECT count(*) FROM transactions WHERE deleted_ms IS NULL"),
            4
        );
    }
}

#[test]
fn a_contract_row_without_its_selector_is_an_error() {
    let broken = OVERVIEW.replace(
        r#"<input type="radio" name="REQ_BO_ID" value="0000000001" checked />"#,
        "",
    );
    assert_ne!(broken, OVERVIEW);
    assert!(parse_contracts(&clean(&broken)).is_err());
}

#[test]
fn the_number_in_a_booking_text_does_not_name_the_contract() {
    let savings = &parse_contracts(&clean(OVERVIEW)).unwrap()[1];
    let page = LOAN.replace("Tilgungsleistung", "Umbuchung 1000000002");
    assert_ne!(page, LOAN);
    assert!(parse_bookings(&page, savings, "2019-01-01").is_err());
}

#[tokio::test]
async fn a_page_without_logout_is_no_login() {
    let (url, _) = portal(vec![LOGIN, "<html><body>Wartungsarbeiten</body></html>"]);
    let mut c = LbsSuedConnector::with_portal(url);
    let r = c.begin(&context()).await;
    assert!(matches!(r, Err(e) if !matches!(e, CoreError::Authentication { .. })));
}

#[tokio::test]
async fn a_cancelled_fetch_does_not_ask_for_bookings() {
    let (url, seen) = portal(vec![LOGIN, OVERVIEW, LOAN]);
    let mut c = LbsSuedConnector::with_portal(url);
    let ctx = context();
    c.begin(&ctx).await.unwrap();
    let contract = parse_contracts(&clean(OVERVIEW)).unwrap().remove(0);
    ctx.cancelled.set();
    let r = c.bookings(&ctx, &contract).await;
    assert!(matches!(r, Err(CoreError::SessionClosed)));
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[test]
fn a_number_outside_title_and_table_does_not_name_the_contract() {
    let savings = &parse_contracts(&clean(OVERVIEW)).unwrap()[1];
    assert!(parse_bookings(SAVINGS, savings, "2019-01-01").is_ok());
    let other = LOAN.replace("<h1>", "<p>Ihre Auswahl: 1000000002</p><h1>");
    assert!(parse_bookings(&other, savings, "2019-01-01").is_err());
    let other = LOAN.replace("</table>", "</table><p>1000000002</p>");
    assert!(parse_bookings(&other, savings, "2019-01-01").is_err());
}

#[tokio::test]
async fn a_cancelled_login_does_not_send_the_pin() {
    let (url, seen) = portal(vec![LOGIN, OVERVIEW]);
    let mut c = LbsSuedConnector::with_portal(url);
    let ctx = context();
    ctx.cancelled.set();
    let r = c.begin(&ctx).await;
    assert!(matches!(r, Err(CoreError::SessionClosed)));
    assert_eq!(*seen.lock().unwrap(), ["GET /lbs-sued/guiServlet"]);
}

#[test]
fn a_booking_with_an_unreadable_date_is_an_error() {
    let loan = &parse_contracts(&clean(OVERVIEW)).unwrap()[0];
    for date in ["31.02.2026", "2026/11/02", "32.13.2026"] {
        let page = LOAN.replace("<td>02.11.2026</td>", &format!("<td>{date}</td>"));
        assert_ne!(page, LOAN);
        let err = parse_bookings(&page, loan, "2019-01-01").unwrap_err();
        assert!(
            matches!(err, CoreError::InvalidInput { .. }),
            "{date}: {err:?}"
        );
    }
}

#[test]
fn non_booking_rows_with_numbers_are_skipped() {
    let loan = &parse_contracts(&clean(OVERVIEW)).unwrap()[0];
    let page = LOAN.replace(
        "</table>",
        "<tr><td>Summe 2026</td><td></td><td>300,85 EUR</td></tr>\
         <tr><td>Buchungsdatum 2026</td><td>Wertstellung</td><td>Betrag</td><td>Text</td></tr>\
         </table>",
    );
    assert_ne!(page, LOAN);
    assert_eq!(parse_bookings(&page, loan, "2019-01-01").unwrap().len(), 3);
}

#[test]
fn an_unknown_balance_stays_unknown_on_a_new_account_and_clears_when_reported() {
    use crate::connectors::store_fetch;
    use crate::models::ConnectorKind;

    let dir = crate::test_support::TempDir::new("lbs-unknown-balance");
    let v = crate::vault::Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![7u8; 32],
    )
    .unwrap();
    let conn = v
        .add_bank_connection(ConnectorKind::LbsSued, String::new(), "muster".into())
        .unwrap();
    let contracts = parse_contracts(&clean(OVERVIEW)).unwrap();
    let reported = &contracts[0];
    let unknown = &contracts[1];
    assert!(unknown.balance_cents.is_none());

    let account_of = |r: &str| -> crate::models::Account {
        let db = v.db().unwrap();
        let id: i64 = db
            .query_row(
                "SELECT id FROM accounts WHERE external_ref = ?1 AND deleted_ms IS NULL",
                [r],
                |r| r.get(0),
            )
            .unwrap();
        drop(db);
        v.list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap()
    };

    // First fetch: the terminated contract has no balance at all, not a dated zero.
    store_fetch(
        &v,
        ConnectorKind::LbsSued,
        conn,
        FetchResult {
            accounts: vec![
                reported.account("2026-12-24"),
                unknown.account("2026-12-24"),
            ],
            balances_reported: vec![reported.account_ref()],
            balances_unknown: vec![unknown.account_ref()],
            ..Default::default()
        },
    )
    .unwrap();
    let of = |r: &str| account_of(r);
    assert!(!of(&reported.account_ref()).balance_unknown);
    assert_eq!(of(&reported.account_ref()).balance_cents, -12_345_67);
    assert_eq!(of(&reported.account_ref()).balance_date, "2026-12-24");
    let missing = of(&unknown.account_ref());
    assert!(missing.balance_unknown);
    assert_eq!(missing.balance_cents, 0);
    assert_eq!(missing.balance_date, "");
    let db = v.db().unwrap();
    let observations: i64 = db
        .query_row(
            "SELECT count(*) FROM bank_balance_observations b JOIN accounts a ON a.id = b.account_id
             WHERE a.external_ref = ?1",
            [unknown.account_ref()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(observations, 0);
    drop(db);

    // A later balance replaces the unknown state, including a real reported zero.
    let mut with_balance = unknown.clone();
    with_balance.balance_cents = Some(42_00);
    store_fetch(
        &v,
        ConnectorKind::LbsSued,
        conn,
        FetchResult {
            accounts: vec![
                reported.account("2026-12-24"),
                with_balance.account("2026-12-24"),
            ],
            balances_reported: vec![reported.account_ref(), unknown.account_ref()],
            ..Default::default()
        },
    )
    .unwrap();
    let known = account_of(&unknown.account_ref());
    assert!(!known.balance_unknown);
    assert_eq!(known.balance_cents, 42_00);
    assert_eq!(known.balance_date, "2026-12-24");

    // A later fetch without a balance preserves the existing one and its date.
    store_fetch(
        &v,
        ConnectorKind::LbsSued,
        conn,
        FetchResult {
            accounts: vec![
                reported.account("2026-12-24"),
                unknown.account("2026-12-24"),
            ],
            balances_reported: vec![reported.account_ref()],
            balances_unknown: vec![unknown.account_ref()],
            ..Default::default()
        },
    )
    .unwrap();
    let preserved = account_of(&unknown.account_ref());
    assert!(!preserved.balance_unknown);
    assert_eq!(preserved.balance_cents, 42_00);
    assert_eq!(preserved.balance_date, "2026-12-24");
}

#[test]
fn date_fragment_in_a_later_cell_is_refused_instead_of_skipped() {
    let loan = &parse_contracts(&clean(OVERVIEW)).unwrap()[0];
    let page = LOAN.replace(
        "<td>17.11.2026</td><td>18.11.2026</td>",
        "<td>ohne Datum</td><td>Di 17.11.2026</td>",
    );
    assert!(parse_bookings(&page, loan, "2019-01-01").is_err());
}
