//! Invented accounts and file names only (#2379).

use std::sync::Arc;

use rusqlite::params;

use super::*;

/// German IBANs of bank code 10077777 (invented account numbers).
const GIRO: &str = "DE86100777770123456700";
const TOPZINS: &str = "DE59100777770123456701";

fn vault_with_login(bank_code: &str) -> (Arc<Vault>, i64) {
    let dir = crate::test_support::thread_temp_path("gc-norisbank-postbox").join(bank_code);
    std::fs::create_dir_all(&dir).unwrap();
    let _ = std::fs::remove_file(dir.join("v.db"));
    let vault = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    let c = vault
        .add_bank_connection(
            ConnectorKind::FinTsGeneric,
            "norisbank".into(),
            "login".into(),
        )
        .unwrap();
    {
        let db = vault.db().unwrap();
        db.execute(
            "UPDATE bank_connections SET bank_code = ?1 WHERE id = ?2",
            params![bank_code, c],
        )
        .unwrap();
        db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
            .unwrap();
        for (iban, number, kind) in [
            (GIRO, "123456700", "checking"),
            (TOPZINS, "123456701", "savings"),
        ] {
            db.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, iban, account_number, kind)
                 VALUES (?1, (SELECT MIN(id) FROM account_groups), ?2, ?3, ?2, ?4, ?3)",
                params![c, iban, kind, number],
            )
            .unwrap();
        }
    }
    (vault, c)
}

fn stored(vault: &Vault) -> Vec<(Option<i64>, String, String, String)> {
    let db = vault.db().unwrap();
    let mut q = db
        .prepare(
            "SELECT d.account_id, a.iban, d.title, d.doc_date FROM booking_documents d
             LEFT JOIN accounts a ON a.id = d.account_id ORDER BY d.id",
        )
        .unwrap();
    q.query_map([], |r| {
        Ok((
            r.get(0)?,
            r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            r.get(2)?,
            r.get(3)?,
        ))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

const PDF: &[u8] = b"%PDF-1.4\n%invented statement\n";

#[test]
fn file_name_gives_kind_account_and_date() {
    assert_eq!(
        parse_file_name(&format!(
            "Kontoauszug_{TOPZINS}EUR_2026-10-30_KK_0000000042.pdf"
        )),
        FileName {
            kind: "Kontoauszug".into(),
            account: Some(TOPZINS.into()),
            date: Some("2026-10-30".into()),
        }
    );
    let f = parse_file_name("Mitteilung.pdf");
    assert_eq!(
        (f.kind.as_str(), f.account, f.date),
        ("Mitteilung", None, None)
    );
}

#[test]
fn postbox_available_after_adding_fints_connection() {
    let dir = crate::test_support::TempDir::new("norisbank-fints");
    let vault = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    let id = vault
        .add_fints_connection(
            "10077777".into(),
            "https://fints.norisbank.de/".into(),
            "norisbank".into(),
            "login".into(),
            String::new(),
        )
        .unwrap();
    assert_eq!(
        vault.postbox_web_url(id).unwrap().as_deref(),
        Some("https://meine.norisbank.de/")
    );
}

#[test]
fn only_norisbank_logins_have_a_postbox() {
    let (vault, c) = vault_with_login("10077777");
    assert_eq!(
        vault.clone().postbox_web_url(c).unwrap().as_deref(),
        Some("https://meine.norisbank.de/")
    );
    let (other, d) = vault_with_login("20041155");
    assert_eq!(other.clone().postbox_web_url(d).unwrap(), None);
    assert!(
        other
            .import_postbox_download(d, "Kontoauszug.pdf".into(), PDF.to_vec())
            .is_err()
    );
}

#[test]
fn statement_lands_on_the_account_its_file_name_names_once() {
    let (vault, c) = vault_with_login("10077777");
    let name = format!("Kontoauszug_{TOPZINS}EUR_2026-10-30_KK_0000000042.pdf");
    assert!(
        vault
            .clone()
            .import_postbox_download(c, name.clone(), PDF.to_vec())
            .unwrap()
    );
    // the same download again stores nothing
    assert!(
        !vault
            .clone()
            .import_postbox_download(c, name, PDF.to_vec())
            .unwrap()
    );
    // the account number instead of the IBAN
    let by_number = "Kontoauszug_0123456700EUR_2026-11-30_KK_0000000043.pdf";
    assert!(
        vault
            .clone()
            // another statement: other bytes (the same content is one document, #4111)
            .import_postbox_download(c, by_number.into(), [PDF, b"\n%43"].concat())
            .unwrap()
    );
    assert_eq!(
        stored(&vault),
        vec![
            (
                Some(2),
                TOPZINS.into(),
                "Kontoauszug 30.10.2026".into(),
                "2026-10-30".into()
            ),
            (
                Some(1),
                GIRO.into(),
                "Kontoauszug 30.11.2026".into(),
                "2026-11-30".into()
            ),
        ]
    );
}

#[test]
fn a_download_already_in_the_vault_is_not_stored_again() {
    // #4111: the same PDF came in through a file import, without an account
    let (vault, c) = vault_with_login("10077777");
    crate::documents::insert_doc(
        &vault.db().unwrap(),
        None,
        None,
        "Import",
        "kontoauszug",
        "application/pdf",
        "import.pdf",
        PDF,
        "import:1",
        "",
    )
    .unwrap()
    .unwrap();
    let name = format!("Kontoauszug_{TOPZINS}EUR_2026-10-30_KK_0000000042.pdf");
    let download = || {
        vault
            .clone()
            .import_postbox_download(c, name.clone(), PDF.to_vec())
            .unwrap()
    };
    // not counted as stored (#4111), though the copy gets its account below
    assert!(!download());
    assert!(!download());
    // one document, now on the account the file name names
    assert_eq!(
        stored(&vault),
        vec![(Some(2), TOPZINS.into(), "Import".into(), String::new())]
    );
}

#[test]
fn not_a_pdf_is_refused() {
    let (vault, c) = vault_with_login("10077777");
    let html = b"<html>Sitzung abgelaufen</html>".to_vec();
    assert!(
        vault
            .clone()
            .import_postbox_download(c, "Kontoauszug.pdf".into(), html)
            .is_err()
    );
    assert!(stored(&vault).is_empty());
}

#[test]
fn without_an_account_in_the_name_only_one_iban_in_the_pdf_text_decides() {
    let accounts = [(1, GIRO), (2, TOPZINS)]
        .map(|(id, iban)| LoginAccount {
            id,
            iban: iban.into(),
            number: String::new(),
        })
        .into_iter()
        .collect::<Vec<_>>();
    let unnamed = parse_file_name("Kontoauszug_2026-10-30.pdf");
    let text = "IBAN DE59 1007 7777 0123 4567 01 Kontoauszug";
    assert_eq!(document_account(&accounts, &unnamed, text), Some(2));
    // nothing to go by: stored without an account, not on the only Girokonto (#4112)
    assert_eq!(document_account(&accounts, &unnamed, ""), None);
    // two IBANs in the text (a TopZins statement naming its reference Girokonto): unassigned
    let both = format!("{GIRO} {TOPZINS}");
    assert_eq!(document_account(&accounts, &unnamed, &both), None);
    // a name that matches no account falls back like an unnamed one
    let foreign = parse_file_name("Kontoauszug_DE02100777779999999999EUR_2026-10-30_KK_1.pdf");
    assert_eq!(document_account(&accounts, &foreign, text), Some(2));
}

#[test]
fn a_name_without_a_date_leaves_the_document_date_empty() {
    // nor an account: none, though the login has one Girokonto (#4112)
    let (vault, c) = vault_with_login("10077777");
    assert!(
        vault
            .clone()
            .import_postbox_download(c, "Mitteilung.pdf".into(), PDF.to_vec())
            .unwrap()
    );
    assert_eq!(
        stored(&vault),
        vec![(None, String::new(), "Mitteilung".into(), String::new())]
    );
}
