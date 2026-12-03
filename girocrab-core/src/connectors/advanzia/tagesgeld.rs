//! Strict parser for the Advanzia overnight savings portal
//! (`mein.advanziakonto.com`). Errors contain no bank-provided values.
use super::super::RemoteTransaction;
use super::*;
use crate::iban::{normalize_iban, validate_iban};
use crate::money::json_number_to_cents;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub(super) const ACCOUNT_PREFIX: &str = "advanzia-tagesgeld:";
pub(super) const TX_PREFIX: &str = "advanzia-tagesgeld-";
pub(super) const STATEMENT_PREFIX: &str = "advanzia-tagesgeld-statement:";
const MAX_DETAILS_BYTES: usize = 512 * 1024;
const MAX_TRANSACTIONS_BYTES: usize = 8 * 1024 * 1024;
const MAX_TRANSACTIONS: usize = 5000;
const MAX_AMOUNT_CENTS: i64 = 10_000_000_000;

pub(super) fn account_ref(iban: &str) -> String {
    format!("{ACCOUNT_PREFIX}{iban}")
}

/// The portal's IBAN is the stable account reference. Validate it strictly so
/// a malformed response can never bind an account to an arbitrary string.
pub(super) fn normalize_account(raw: &str) -> CoreResult<String> {
    let iban = normalize_iban(raw);
    if !validate_iban(&iban) {
        return Err(invalid("Ungültige IBAN."));
    }
    Ok(iban)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    advanzia_iban: String,
    currency_iso3: String,
    current_balance: Value,
    #[serde(default)]
    beneficiary: String,
    #[serde(default)]
    core_banking_account_number: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Transaction {
    amount: Value,
    currency: String,
    transaction_date: String,
    unique_reference: String,
    #[serde(default)]
    reference_number: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Deserialize)]
struct TransactionResponse {
    transactions: Vec<Transaction>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Entry {
    date: String,
    cents: i64,
    name: String,
    purpose: String,
    booking_text: String,
    pub(super) id: String,
}

impl Entry {
    pub(super) fn remote(self, account_ref: &str) -> RemoteTransaction {
        RemoteTransaction {
            account_ref: account_ref.into(),
            external_id: self.id,
            booking_date: self.date.clone(),
            value_date: self.date,
            amount_cents: self.cents,
            currency: "EUR".into(),
            counterparty: self.name,
            purpose: self.purpose,
            booking_text: self.booking_text,
            ..Default::default()
        }
    }
}

#[derive(Debug)]
pub(super) struct Capture {
    pub(super) iban: String,
    pub(super) owner: String,
    pub(super) account_number: String,
    pub(super) balance_cents: i64,
    pub(super) transactions: Vec<Entry>,
}

fn text(value: &str, message: &'static str) -> CoreResult<String> {
    let value = value.trim();
    if value.len() > 512 || value.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return Err(invalid(message));
    }
    Ok(value.to_string())
}

fn booking_text(kind: &str) -> CoreResult<&'static str> {
    if kind.len() > 32
        || !kind
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(invalid("Ungültige Tagesgeld-Buchung."));
    }
    Ok(match kind {
        "credit" => "Gutschrift",
        "debit" => "Lastschrift",
        "interest" => "Zinsen",
        _ => "Tagesgeld",
    })
}

fn entry(item: Transaction) -> CoreResult<Entry> {
    let schema = || invalid("Ungültige Tagesgeld-Buchung.");
    if item.currency != "EUR" {
        return Err(schema());
    }
    let date = item
        .transaction_date
        .get(..10)
        .filter(|date| crate::dates::parse_iso(date).is_some())
        .ok_or_else(schema)?;
    let reference = text(&item.unique_reference, "Ungültige Tagesgeld-Buchung.")?;
    if reference.is_empty() {
        return Err(schema());
    }
    let cents = json_number_to_cents(&item.amount).map_err(|_| schema())?;
    if !(-MAX_AMOUNT_CENTS..=MAX_AMOUNT_CENTS).contains(&cents) {
        return Err(schema());
    }
    let kind = booking_text(&item.kind)?;
    let purpose = text(&item.reference_number, "Ungültige Tagesgeld-Buchung.")?;
    let label = text(&item.text, "Ungültige Tagesgeld-Buchung.")?;
    let name = if label.is_empty() {
        kind.to_string()
    } else {
        label
    };
    let purpose = if purpose.is_empty() {
        name.clone()
    } else {
        purpose
    };
    Ok(Entry {
        date: date.into(),
        cents,
        name,
        purpose,
        booking_text: kind.into(),
        id: format!(
            "{TX_PREFIX}{}",
            hex::encode(Sha256::digest(reference.as_bytes()))
        ),
    })
}

pub(super) fn parse(
    details_json: &str,
    transactions_json: &str,
    expected_iban: &str,
) -> CoreResult<Capture> {
    if details_json.len() > MAX_DETAILS_BYTES || transactions_json.len() > MAX_TRANSACTIONS_BYTES {
        return Err(invalid("Ungültige Tagesgeld-Kontodaten."));
    }
    let details: Details = serde_json::from_str(details_json)
        .map_err(|_| invalid("Ungültige Tagesgeld-Kontodaten."))?;
    if details.currency_iso3 != "EUR" {
        return Err(invalid("Ungültige Tagesgeld-Kontodaten."));
    }
    let iban = normalize_account(&details.advanzia_iban)?;
    if iban != normalize_account(expected_iban)? {
        return Err(invalid("Ungültige Konto-Zuordnung."));
    }
    let balance_cents = json_number_to_cents(&details.current_balance)
        .map_err(|_| invalid("Ungültiger Tagesgeld-Kontostand."))?;
    if !(-MAX_AMOUNT_CENTS..=MAX_AMOUNT_CENTS).contains(&balance_cents) {
        return Err(invalid("Ungültiger Tagesgeld-Kontostand."));
    }
    let owner = text(&details.beneficiary, "Ungültige Tagesgeld-Kontodaten.")?;
    let account_number = text(
        &details.core_banking_account_number,
        "Ungültige Tagesgeld-Kontodaten.",
    )?;
    if account_number.len() > 32 {
        return Err(invalid("Ungültige Tagesgeld-Kontodaten."));
    }
    let response: TransactionResponse = serde_json::from_str(transactions_json)
        .map_err(|_| invalid("Ungültige Tagesgeld-Umsatzdaten."))?;
    if response.transactions.len() > MAX_TRANSACTIONS {
        return Err(invalid("Ungültige Tagesgeld-Umsatzdaten."));
    }
    let mut entries: HashMap<String, Entry> = HashMap::new();
    for item in response.transactions {
        let entry = entry(item)?;
        if let Some(old) = entries.get(&entry.id) {
            if old != &entry {
                return Err(invalid("Widersprüchliche Buchungsreferenz."));
            }
        } else {
            entries.insert(entry.id.clone(), entry);
        }
    }
    let mut transactions: Vec<_> = entries.into_values().collect();
    transactions.sort_by(|a, b| a.date.cmp(&b.date).then(a.id.cmp(&b.id)));
    Ok(Capture {
        iban,
        owner,
        account_number,
        balance_cents,
        transactions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::advanzia::tests::setup;

    const IBAN: &str = "LU620012345678901234";
    const OTHER: &str = "LU580098765432109876";

    fn details(iban: &str, balance: &str) -> String {
        format!(
            r#"{{"advanziaIban":"{iban}","coreBankingAccountNumber":"0012345678901234","currencyIso3":"EUR","currentBalance":{balance},"beneficiary":"FICTIONAL OWNER","advanziaBic":"FICTIONALBIC","status":"active","isBlocked":false}}"#
        )
    }

    fn transaction(reference: &str, amount: &str, kind: &str, date: &str) -> String {
        format!(
            r#"{{"amount":{amount},"currency":"EUR","referenceNumber":"FICTIONAL-REF","text":"FICTIONAL TEXT","transactionCode":"1002","transactionDate":"{date}T10:00:00","transactionDateTime":"{date}T10:00:00","type":"{kind}","uniqueReference":"{reference}"}}"#
        )
    }

    fn transactions(items: &[String]) -> String {
        format!(
            r#"{{"accountId":"fictional","months":[],"mostRecent":true,"transactions":[{}]}}"#,
            items.join(",")
        )
    }

    #[test]
    fn parses_details_and_signed_euro_transactions() {
        let details = details(IBAN, "1234.56");
        let body = transactions(&[
            transaction("reference-a", "-12.34", "debit", "2026-11-12"),
            transaction("reference-b", "78.89", "interest", "2026-12-01"),
            transaction("reference-c", "2500", "credit", "2026-10-05"),
        ]);
        let capture = parse(&details, &body, IBAN).unwrap();
        assert_eq!(capture.iban, IBAN);
        assert_eq!(capture.owner, "FICTIONAL OWNER");
        assert_eq!(capture.account_number, "0012345678901234");
        assert_eq!(capture.balance_cents, 123456);
        assert_eq!(
            capture
                .transactions
                .iter()
                .map(|e| (e.date.as_str(), e.cents, e.booking_text.as_str()))
                .collect::<Vec<_>>(),
            [
                ("2026-10-05", 250000, "Gutschrift"),
                ("2026-11-12", -1234, "Lastschrift"),
                ("2026-12-01", 7889, "Zinsen"),
            ]
        );
        let again = parse(&details, &body, IBAN).unwrap();
        assert_eq!(
            capture
                .transactions
                .iter()
                .map(|e| e.id.clone())
                .collect::<Vec<_>>(),
            again
                .transactions
                .iter()
                .map(|e| e.id.clone())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn rejects_malformed_details_and_transactions() {
        let good = transactions(&[transaction("a", "-1.00", "debit", "2026-11-12")]);
        for body in [
            "{}".into(),
            details(OTHER, "1").replace("EUR", "USD"),
            details(OTHER, "1.001"),
            details(OTHER, "1e30"),
            details(OTHER, "1").replace("FICTIONAL OWNER", "bad\u{1f}owner"),
        ] {
            assert!(parse(&body, &good, IBAN).is_err());
        }
        for body in [
            "{}".into(),
            transactions(&[transaction("", "-1.00", "debit", "2026-11-12")]),
            transactions(&[transaction("a", "-1.00", "debit", "2026-02-30")]),
            transactions(&[transaction("a", "-1.00", "debit", "2026-11-12")])
                .replace("\"currency\":\"EUR\"", "\"currency\":\"USD\""),
            transactions(&[transaction("a", "-1.00", "debit", "2026-11-12")])
                .replace("\"amount\":-1.00", "\"amount\":1.001"),
            transactions(&[transaction("a", "-1.00", "debit", "2026-11-12")])
                .replace("\"type\":\"debit\"", "\"type\":\"bad type!\""),
            transactions(&[
                transaction("same", "-1.00", "debit", "2026-11-12"),
                transaction("same", "-2.00", "debit", "2026-11-12"),
            ]),
        ] {
            assert!(parse(&details(IBAN, "1"), &body, IBAN).is_err());
        }
        assert!(parse(&details(IBAN, "1"), &good, OTHER).is_err());
        assert!(parse(&details(OTHER, "1"), &good, IBAN).is_err());
    }

    #[test]
    fn errors_never_repeat_bank_values() {
        let error = parse(
            &details(OTHER, "1"),
            &transactions(&[transaction(
                "secret-reference",
                "-1.00",
                "debit",
                "2026-11-12",
            )]),
            IBAN,
        )
        .unwrap_err()
        .to_string();
        assert!(!error.contains(OTHER));
        assert!(!error.contains(IBAN));
        assert!(!error.contains("secret-reference"));
        assert!(!error.contains("FICTIONAL OWNER"));
    }

    #[test]
    fn import_binds_an_eur_savings_account_once() {
        let (v, id, _directory) = setup();
        v.set_advanzia_portal(id, "tagesgeld".into()).unwrap();
        let profile = v.advanzia_profile(id).unwrap();
        assert_eq!(profile.portal, "tagesgeld");
        let details_json = details(IBAN, "100.50");
        let body = transactions(&[
            transaction("a", "-12.34", "debit", "2026-11-12"),
            transaction("b", "78.89", "interest", "2026-12-01"),
        ]);
        let import = |profile: &str| {
            v.clone().import_advanzia_tagesgeld_capture(
                id,
                IBAN.into(),
                profile.into(),
                details_json.clone(),
                body.clone(),
                None,
            )
        };
        let summary = import(&profile.profile_id).unwrap();
        assert_eq!(summary.accounts_updated, 1);
        assert_eq!(summary.transactions_imported, 2);
        let accounts = v.list_accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].kind, AccountKind::Savings);
        assert_eq!(accounts[0].currency, "EUR");
        assert_eq!(accounts[0].balance_cents, 10050);
        assert!(v.advanzia_profile(id).unwrap().has_account);
        assert_eq!(
            import(&profile.profile_id).unwrap().transactions_imported,
            0
        );
        assert_eq!(v.list_accounts().unwrap().len(), 1);
        // A bound portal must not be switched to the card portal.
        assert!(v.set_advanzia_portal(id, "card".into()).is_err());
        // Wrong namespace or a different IBAN is refused.
        assert!(import("00000000-0000-4000-8000-000000000009").is_err());
        let other = v.clone().import_advanzia_tagesgeld_capture(
            id,
            OTHER.into(),
            profile.profile_id,
            details(OTHER, "1"),
            body,
            None,
        );
        assert!(other.is_err());
    }

    #[test]
    fn a_card_connection_cannot_import_the_savings_portal() {
        let (v, id, _directory) = setup();
        let profile = v.advanzia_profile(id).unwrap();
        let body = transactions(&[transaction("a", "-1.00", "debit", "2026-11-12")]);
        assert!(
            v.clone()
                .import_advanzia_tagesgeld_capture(
                    id,
                    IBAN.into(),
                    profile.profile_id,
                    details(IBAN, "1"),
                    body,
                    None,
                )
                .is_err()
        );
        assert!(v.list_accounts().unwrap().is_empty());
    }
}
