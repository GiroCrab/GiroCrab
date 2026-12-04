//! Scalable cash summaries (distributions, fees, taxes) and reinvestments become depot
//! activities. Its own file, so the fix-proof can run it against the code before the fix.

use serde_json::json;

use crate::connectors::scalable::map_security_transaction;
use crate::i18n::tr;
use crate::models::SecurityDirection;

#[test]
fn maps_cash_distributions_fees_taxes_and_reinvestments_as_security_transactions() {
    use SecurityDirection as D;
    const ISIN: &str = "IE00BK5BQT80";
    const ETF: &str = "Synthetic World ETF";
    let names: std::collections::HashMap<String, String> =
        [(ISIN.to_string(), ETF.to_string())].into();
    let cash_item = |id: &str, kind: &str, desc: &str, related_isin: &str, amount: &str| {
        json!({
            "__typename": "BrokerCashTransactionSummary",
            "id": id, "currency": "EUR", "type": "CASH_TRANSACTION",
            "cashTransactionType": kind, "status": "SETTLED",
            "isCancellation": false, "lastEventDateTime": "2026-11-11T09:00:00Z",
            "description": desc, "relatedIsin": related_isin, "amount": amount
        })
    };

    // Mapped cash summaries: DISTRIBUTION, FEE (signed/unsigned/ISIN/fallback), TAX (plain/ISIN)
    for (i, (kind, desc, isin, amount, dir, value, exp_name)) in [
        ("DISTRIBUTION", "", ISIN, "14.25", D::Dividend, 14_25, ETF),
        (
            "FEE",
            "Ordergebühr",
            "",
            "-4.99",
            D::Fee,
            4_99,
            "Ordergebühr",
        ),
        (
            "FEE",
            "Ordergebühr",
            "",
            "4.99",
            D::Fee,
            4_99,
            "Ordergebühr",
        ),
        ("FEE", "", ISIN, "-4.99", D::Fee, 4_99, ETF),
        ("FEE", "", "", "-4.99", D::Fee, 4_99, tr("Gebühr")),
        ("TAX", "", "", "-18.40", D::Tax, 18_40, tr("Steuer")),
        ("TAX", "", ISIN, "-18.40", D::Tax, 18_40, ETF),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("tx-case-{i}");
        let tx = map_security_transaction(
            "sc:depot:p1",
            &cash_item(&id, kind, desc, isin, amount),
            &names,
        )
        .unwrap_or_else(|| panic!("{id} ({kind}) must map"))
        .transaction;
        assert_eq!(
            (
                tx.direction,
                tx.value_cents,
                tx.price_cents,
                tx.isin.as_str(),
                tx.name.as_str()
            ),
            (dir, value, 0, isin, exp_name),
            "case {id} ({kind})"
        );
    }

    // Rejected: DISTRIBUTION without ISIN, zero-amount FEE/TAX, plain cash movements
    for (id, kind, amount) in [
        ("tx-dist-no-isin", "DISTRIBUTION", "14.25"),
        ("tx-fee-zero", "FEE", "0.00"),
        ("tx-tax-zero", "TAX", "0.00"),
        ("tx-INTEREST", "INTEREST", "50.00"),
        ("tx-DEPOSIT", "DEPOSIT", "50.00"),
        ("tx-CASH_TRANSFER_IN", "CASH_TRANSFER_IN", "50.00"),
        ("tx-CASH_TRANSFER_OUT", "CASH_TRANSFER_OUT", "50.00"),
    ] {
        assert!(
            map_security_transaction("sc:depot:p1", &cash_item(id, kind, "", "", amount), &names)
                .is_none(),
            "{id} must not map to a security transaction"
        );
    }

    // REINVESTMENT trade -> Buy
    let reinvest = json!({
        "__typename": "BrokerSecurityTransactionSummary",
        "id": "tx-reinv-1", "currency": "EUR", "type": "SECURITY_TRANSACTION",
        "securityTransactionType": "REINVESTMENT", "status": "SETTLED",
        "isCancellation": false, "lastEventDateTime": "2026-11-15T09:00:00Z",
        "isin": "IE00BK5BQT80", "quantity": "0.5", "amount": "-50.00"
    });
    let tx = map_security_transaction("sc:depot:p1", &reinvest, &names)
        .expect("REINVESTMENT must map")
        .transaction;
    assert_eq!(
        (tx.direction, tx.value_cents, tx.booking_text.as_str()),
        (SecurityDirection::Buy, 50_00, "REINVESTMENT")
    );
}
