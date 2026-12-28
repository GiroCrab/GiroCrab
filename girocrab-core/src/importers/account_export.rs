//! CSV of one account from another banking app (Outbank): „Konto“ is the own IBAN, „Nummer“ the
//! counterparty's account and „SEPA Referenz“ the end-to-end reference (#3654). Everything else
//! is read and merged like any other CSV export.

use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension};

use super::moneymoney_import::{Field, MmRow};
use crate::error::{CoreError, CoreResult};
use crate::i18n::trf;
use crate::iban::normalize_iban;

pub(super) struct Layout {
    own_ibans: Arc<[String]>,
    today: String,
}

/// „Konto“ also holds a login or a plain account number: nothing to compare with an IBAN.
/// A damaged IBAN (any letter) still counts, it names some account.
fn own_iban(cell: &str) -> Option<String> {
    let own = normalize_iban(cell);
    let mut c = own.chars();
    let start = c.by_ref().take(2).all(|c| c.is_ascii_alphabetic())
        && c.by_ref().take(2).all(|c| c.is_ascii_digit())
        && c.all(char::is_alphanumeric);
    (start && (15..=34).contains(&own.chars().count())).then_some(own)
}

impl Layout {
    /// Recognises the export by its header and corrects the meaning of its columns.
    /// `rows`: the lines below the header; the own IBAN counts even in one that is no booking.
    pub(super) fn detect(
        headers: &[String],
        cols: &mut [Option<Field>],
        rows: &[Vec<String>],
    ) -> Option<Self> {
        let at = |name: &str| headers.iter().position(|h| h == name);
        at("kategoriepfad").and(at("hauptkategorie"))?;
        let (own, number) = (at("konto")?, at("nummer")?);
        cols[own] = None;
        cols[number] = Some(Field::Iban);
        if let Some(reference) = at("separeferenz") {
            cols[reference] = Some(Field::EndToEnd);
        }
        let mut own_ibans: Vec<String> =
            rows.iter().filter_map(|r| own_iban(r.get(own)?)).collect();
        own_ibans.sort();
        own_ibans.dedup();
        Some(Self {
            own_ibans: own_ibans.into(),
            today: crate::dates::today_iso(),
        })
    }

    /// Fills in what only this export has; `false` for a row dated after today: a hold.
    pub(super) fn complete(&self, row: &mut MmRow) -> bool {
        row.own_ibans = Arc::clone(&self.own_ibans);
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
    // the same list in every row
    let other = rows
        .first()
        .and_then(|r| r.own_ibans.iter().find(|own| **own != iban));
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
        assert_eq!(
            (&r.own_ibans[..], r.iban.as_str()),
            (&[OWN.to_string()][..], OTHER)
        );
        assert_eq!((r.end_to_end.as_str(), r.amount_cents), ("E2E-1", -85_000));
    }

    #[test]
    fn another_csv_keeps_its_own_reading_of_konto() {
        let csv = format!("Datum;Name;Konto;Betrag\n01.01.2999;Laden;{OTHER};-1,00\n");
        let rows = parse_csv_export(&csv).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].own_ibans.is_empty());
        assert_eq!(rows[0].iban, OTHER);
        // the export's columns without its main category: another format
        let csv = format!(
            "Datum;Name;Konto;Nummer;Kategoriepfad;Betrag\n01.01.2999;Laden;{OTHER};7;;-1,00\n"
        );
        let rows = parse_csv_export(&csv).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].own_ibans.is_empty());
    }

    #[test]
    fn a_file_of_another_account_is_refused() {
        let (_dir, v, id) = vault(OWN);
        let mine = line(OWN, "02.01.2026", "-5,00", "EUR", "Laden");
        // another account, also further down in the file, and a damaged IBAN
        for own in [OTHER, "DE02ä20300000000202051"] {
            let rows = format!("{mine}{}", line(own, "03.01.2026", "-6,00", "EUR", "Kiosk"));
            let got = import(&v, id, &rows);
            assert!(
                matches!(got, Err(CoreError::InvalidInput { .. })),
                "got {got:?}"
            );
        }
        assert_eq!(import(&v, id, &mine).unwrap(), (1, 1));
        // the other account only in a row left out: a hold, a line without a date
        for date in ["01.01.2999", ""] {
            let rows = format!("{mine}{}", line(OTHER, date, "-6,00", "EUR", "Kiosk"));
            assert!(import(&v, id, &rows).is_err(), "date {date:?}");
        }
        // a login in „Konto“ names no account, even one that starts like an IBAN
        for (login, amount) in [
            ("ich@example.com", "-7,00"),
            ("de12.kontakt@example.com", "-8,00"),
            ("de12ich", "-9,00"),
        ] {
            let row = line(login, "04.01.2026", amount, "EUR", "Shop");
            assert_eq!(import(&v, id, &row).unwrap(), (1, 1), "login {login}");
        }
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
