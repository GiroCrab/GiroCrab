//! Tests of the file lookup (`name_key`, `StatementFiles`): they need items that only exist with
//! #2260, so they live apart from `statement_tests.rs`, which builds against the older code too.

fn pdf(text: &str) -> Vec<u8> {
    super::statement_tests::pdf(text)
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
