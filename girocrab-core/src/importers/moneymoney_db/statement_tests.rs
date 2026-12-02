//! Statement PDFs at their place in MoneyMoney's folder (#2260). Only the
//! interface that existed before, so the test also runs against that code.

use super::tests::{PW, fake_db_with};
use crate::Vault;

fn pdf(text: &str) -> Vec<u8> {
    format!("%PDF-1.4\n{text}\n%%EOF").into_bytes()
}

/// MoneyMoney's `directory` can name nested folders (`Bank/2026`); a document
/// there is found at its place, also without a checksum to look for it by.
/// A `..` in it never leaves the statements folder.
#[test]
fn statements_in_nested_bank_folders_are_found_at_their_place() {
    let folder = crate::test_support::thread_temp_path("mmdb-nested");
    let nested = folder.join("Statements").join("Musterbank").join("2026");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir_all(folder.join("Database")).unwrap();
    std::fs::write(folder.join("Outside.pdf"), pdf("O")).unwrap();
    std::fs::rename(
        fake_db_with(
            false,
            "INSERT INTO statements (rowid, account_key, name, directory, filename, created_tsp, deleted, digest) VALUES
               (1, 1, 'Girokonto', 'Musterbank/2026', 'Kontoauszug_2026_001.pdf', 1767225600, 0, ''),
               (2, 1, 'Girokonto', '../..', 'Outside.pdf', 1767225600, 0, '');",
        ),
        folder.join("Database").join("MoneyMoney.sqlite"),
    )
    .unwrap();
    std::fs::write(nested.join("Kontoauszug_2026_001.pdf"), pdf("A")).unwrap();
    let vault = Vault::open(
        folder.join("vault.db").to_string_lossy().into_owned(),
        vec![7u8; 32],
    )
    .unwrap();
    let p = vault
        .preview_moneymoney_database(folder.to_string_lossy().into(), PW.into(), None)
        .unwrap();
    assert_eq!((p.statement_count, p.statements_found), (2, 1));
}

#[test]
fn name_key_composes_every_accent_and_ignores_case() {
    use super::name_key;
    assert_eq!(
        name_key("Abrechnung_î.pdf"),
        name_key("Abrechnung_i\u{302}.PDF")
    );
    assert_eq!(name_key("Übersicht.pdf"), name_key("U\u{308}bersicht.pdf"));
    assert_eq!(name_key("Łódź.pdf"), name_key("Łódź.pdf"));
    assert_ne!(name_key("a.pdf"), name_key("b.pdf"));
}

#[test]
fn oversized_extra_file_without_checksum_does_not_hide_a_valid_one() {
    use super::{MAX_PDF_BYTES, SrcDoc, StatementFiles};
    let dir = crate::test_support::thread_temp_path("mmdb-extra-size");
    let (big_dir, ok_dir) = (dir.join("a"), dir.join("b"));
    std::fs::create_dir_all(&big_dir).unwrap();
    std::fs::create_dir_all(&ok_dir).unwrap();
    let big = big_dir.join("Auszug.pdf");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(MAX_PDF_BYTES + 1)
        .unwrap();
    let ok = ok_dir.join("Auszug.pdf");
    std::fs::write(&ok, pdf("A")).unwrap();
    let files: Vec<String> = [&big, &ok]
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let mut sf = StatementFiles::new(None, &files, false);
    let doc = SrcDoc {
        account_key: 1,
        directory: String::new(),
        filename: "Auszug.pdf".into(),
        created_ts: None,
        digest: String::new(),
    };
    assert_eq!(sf.find(&doc), Some(ok));
}
