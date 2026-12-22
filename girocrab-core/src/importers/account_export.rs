//! CSV of one account from another banking app (Outbank): „Konto“ is the own IBAN, „Nummer“ the
//! counterparty's account and „SEPA Referenz“ the end-to-end reference (#3654). Everything else
//! is read and merged like any other CSV export.

use rusqlite::{Connection, OptionalExtension};

use super::moneymoney_import::{Field, MmRow};
use crate::error::{CoreError, CoreResult};
use crate::i18n::trf;
use crate::iban::normalize_iban;

pub(super) struct Layout {
    own_iban: usize,
    today: String,
}

impl Layout {
    /// Recognises the export by its header and corrects the meaning of its columns.
    pub(super) fn detect(headers: &[String], cols: &mut [Option<Field>]) -> Option<Self> {
        let at = |name: &str| headers.iter().position(|h| h == name);
        at("kategoriepfad")?;
        let (own_iban, number) = (at("konto")?, at("nummer")?);
        cols[own_iban] = None;
        cols[number] = Some(Field::Iban);
        if let Some(reference) = at("separeferenz") {
            cols[reference] = Some(Field::EndToEnd);
        }
        Some(Self {
            own_iban,
            today: crate::dates::today_iso(),
        })
    }

    /// Fills in what only this export has; `false` for a row dated after today: a hold.
    pub(super) fn complete(&self, row: &mut MmRow, cells: &[String]) -> bool {
        let own = normalize_iban(cells.get(self.own_iban).map_or("", |c| c));
        // „Konto“ also holds a login or a plain account number: nothing to compare with an IBAN
        let b = own.as_bytes();
        if b.len() > 4
            && b[..2].iter().all(u8::is_ascii_alphabetic)
            && b[2..4].iter().all(u8::is_ascii_digit)
        {
            row.own_iban = own;
        }
        row.one_currency_only = true;
        row.booking_date <= self.today
    }
}

/// The rows of such an export that belong into `target`; other formats pass unchanged.
/// Refuses a file that names another own IBAN than the target account has. Of a file with
/// several currencies (a payment service) only the rows in the account's currency stay, so it
/// can be imported into each currency's account in turn; a file without any row in it is
/// imported as it is (#2884).
pub(super) fn select_rows(
    conn: &Connection,
    mut rows: Vec<MmRow>,
    target: Option<i64>,
) -> CoreResult<Vec<MmRow>> {
    let Some(id) = target else { return Ok(rows) };
    let Some((iban, currency)) = conn
        .query_row(
            "SELECT iban, currency FROM accounts WHERE id = ?1 AND deleted_ms IS NULL",
            [id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(rows);
    };
    let iban = normalize_iban(&iban);
    let other = rows
        .iter()
        .map(|r| &r.own_iban)
        .find(|own| !own.is_empty() && **own != iban);
    if let Some(own) = other.filter(|_| !iban.is_empty()) {
        // by characters: a damaged IBAN may hold more than ASCII
        let skip = own.chars().count().saturating_sub(4);
        let tail: String = own.chars().skip(skip).collect();
        return Err(CoreError::invalid(trf(
            "Die Datei gehört zu einem anderen Konto (IBAN endet auf {0}). Es wurde nichts importiert.",
            &[&tail],
        )));
    }
    let named = |r: &MmRow| r.currency.eq_ignore_ascii_case(&currency);
    if rows.iter().any(named) {
        rows.retain(|r| !r.one_currency_only || r.currency.is_empty() || named(r));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::importers::moneymoney_import::parse_csv_export;
    use crate::models::AccountKind;
    use crate::vault::Vault;

    // Made-up rows in the column order of the export.
    const HEAD: &str = "#;Konto;Datum;Valuta;Betrag;Währung;Name;Nummer;Bank;Zweck;Hauptkategorie;Kategorie;Kategoriepfad;Tags;Notiz;Abweichender Zahlungsempfänger;Buchungsschlüssel;Buchungstext;Art der Zahlung;SEPA Referenz;Mandatsreferenz;Gläubiger ID\n";
    const OWN: &str = "DE89370400440532013000";
    const OTHER: &str = "DE02120300000000202051";

    fn line(own: &str, date: &str, amount: &str, currency: &str, name: &str) -> String {
        format!(
            "1;{own};{date};{date};{amount};{currency};{name};{OTHER};BYLADEM1001;Zweck {name};;;;;;;005;;;E2E-1;;\n"
        )
    }

    fn vault(iban: &str) -> (crate::test_support::TempDir, Arc<Vault>, i64) {
        let dir = crate::test_support::TempDir::new("account-export");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().into_owned(),
            vec![5u8; 32],
        )
        .unwrap();
        let id = v
            .create_offline_account("Giro".into(), AccountKind::Checking, "EUR".into(), 0)
            .unwrap();
        if !iban.is_empty() {
            v.set_account_iban(id, iban.into()).unwrap();
        }
        (dir, v, id)
    }

    /// New bookings, first in the preview, then of the import.
    fn import(v: &Vault, id: i64, rows: &str) -> Result<(u32, u32), CoreError> {
        let data = format!("{HEAD}{rows}").into_bytes();
        let preview = v.preview_moneymoney_import(data.clone(), "x.csv".into(), Some(id));
        let done = v.import_moneymoney_data(data, "x.csv".into(), Some(id), false, false);
        assert_eq!(preview.is_ok(), done.is_ok(), "preview and import disagree");
        Ok((preview?.new_bookings, done?.imported))
    }

    #[test]
    fn the_columns_are_read_and_rows_after_today_left_out() {
        let csv = format!(
            "{HEAD}{}{}",
            line(OWN, "02.01.2026", "-850,00", "EUR", "Vermieter"),
            line(OWN, "01.01.2999", "-1,00", "EUR", "Vorgemerkt")
        );
        let rows = parse_csv_export(&csv).unwrap();
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!((r.own_iban.as_str(), r.iban.as_str()), (OWN, OTHER));
        assert_eq!((r.end_to_end.as_str(), r.amount_cents), ("E2E-1", -85_000));
    }

    #[test]
    fn another_csv_keeps_its_own_reading_of_konto() {
        let csv = format!("Datum;Name;Konto;Betrag\n01.01.2999;Laden;{OTHER};-1,00\n");
        let rows = parse_csv_export(&csv).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].own_iban.as_str(), rows[0].iban.as_str()),
            ("", OTHER)
        );
    }

    #[test]
    fn a_file_of_another_account_is_refused() {
        let (_dir, v, id) = vault(OWN);
        let mine = line(OWN, "02.01.2026", "-5,00", "EUR", "Laden");
        // another account, also further down in the file, and a damaged IBAN
        for own in [OTHER, "DE02ä120"] {
            let rows = format!("{mine}{}", line(own, "03.01.2026", "-6,00", "EUR", "Kiosk"));
            let got = import(&v, id, &rows);
            assert!(
                matches!(got, Err(CoreError::InvalidInput { .. })),
                "got {got:?}"
            );
        }
        assert_eq!(import(&v, id, &mine).unwrap(), (1, 1));
        // a login in „Konto“ names no account
        let login = line("ich@example.com", "04.01.2026", "-7,00", "EUR", "Shop");
        assert_eq!(import(&v, id, &login).unwrap(), (1, 1));
    }

    #[test]
    fn an_account_without_iban_takes_the_file() {
        let (_dir, v, id) = vault("");
        let row = line(OWN, "02.01.2026", "-5,00", "EUR", "Laden");
        assert_eq!(import(&v, id, &row).unwrap(), (1, 1));
    }

    #[test]
    fn of_several_currencies_only_the_account_s_is_taken() {
        let (_dir, v, id) = vault("");
        let eur = line("", "02.01.2026", "-5,00", "EUR", "Laden");
        let usd = line("", "03.01.2026", "-7,00", "USD", "Shop");
        assert_eq!(import(&v, id, &format!("{eur}{usd}")).unwrap(), (1, 1));
        // no row in the account's currency: imported as before (#2884)
        assert_eq!(import(&v, id, &usd).unwrap(), (1, 1));
    }

    #[test]
    fn the_reference_finds_the_fetched_booking() {
        use crate::connectors::{FetchResult, RemoteAccount, RemoteTransaction, store_fetch};
        use crate::models::ConnectorKind;
        let (_dir, v, _) = vault("");
        let kind = ConnectorKind::FinTsGeneric;
        let conn = v
            .add_bank_connection(kind, String::new(), "login".into())
            .unwrap();
        // two equal payments on one day: only the reference tells them apart
        let booking = |external_id: &str, reference: &str| RemoteTransaction {
            account_ref: "x".into(),
            external_id: external_id.into(),
            booking_date: "2026-01-02".into(),
            value_date: "2026-01-02".into(),
            amount_cents: -500,
            currency: "EUR".into(),
            counterparty: "Laden".into(),
            counterparty_iban: OTHER.into(),
            purpose: format!("Zahlung {external_id}"),
            end_to_end_id: reference.into(),
            ..Default::default()
        };
        let fetch = FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "x".into(),
                name: "Giro".into(),
                kind: AccountKind::Checking,
                currency: "EUR".into(),
                owner: String::new(),
                iban: OWN.into(),
                account_number: String::new(),
                balance_cents: 0,
                balance_date: "2026-01-02".into(),
            }],
            transactions: vec![booking("a", "E2E-2"), booking("b", "E2E-1")],
            ..Default::default()
        };
        store_fetch(&v, kind, conn, fetch).unwrap();
        let id: i64 = v
            .db()
            .unwrap()
            .query_row(
                "SELECT id FROM accounts WHERE external_ref = 'x'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let row = line(OWN, "02.01.2026", "-5,00", "EUR", "Laden");
        let row = row.replace(";;;;;;;005;", ";;;;;Quittung;;005;");
        let data = format!("{HEAD}{row}").into_bytes();
        let done = v
            .import_moneymoney_data(data, "x.csv".into(), Some(id), false, true)
            .unwrap();
        assert_eq!(done.imported, 0);
        let merged: String = v
            .db()
            .unwrap()
            .query_row(
                "SELECT external_id FROM transactions WHERE note = 'Quittung'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(merged, "b");
    }
}
