use super::*;
use crate::test_support::TempDir;

fn vault() -> (std::sync::Arc<Vault>, TempDir) {
    let dir = TempDir::new("girocrab-mandates");
    let v = Vault::open(
        dir.join("v.db").to_string_lossy().to_string(),
        vec![5u8; 32],
    )
    .unwrap();
    v.seed_demo_data().unwrap();
    // the demo has mandates of its own; the tests start from nothing
    for m in v.list_mandates(None).unwrap() {
        v.delete_mandate(m.id).unwrap();
    }
    for a in v.list_accounts().unwrap() {
        v.set_creditor_id(a.id, String::new()).unwrap();
    }
    (v, dir)
}

fn input(account_id: i64, reference: &str) -> MandateInput {
    MandateInput {
        account_id,
        debtor_name: "Mia Beispiel".into(),
        debtor_iban: "DE89 3704 0044 0532 0130 00".into(),
        debtor_bic: "".into(),
        reference: reference.into(),
        signed_date: "2025-01-15".into(),
        scheme: MandateScheme::Core,
        one_off: false,
        default_amount_cents: 1500,
        default_purpose: "Beitrag".into(),
        note: String::new(),
        active: true,
    }
}

#[test]
fn sequence_follows_the_mandate() {
    assert_eq!(next_sequence(false, None), SequenceType::First);
    assert_eq!(next_sequence(false, Some("")), SequenceType::First);
    assert_eq!(
        next_sequence(false, Some("2026-10-01")),
        SequenceType::Recurring
    );
    assert_eq!(next_sequence(true, None), SequenceType::OneOff);
    assert_eq!(
        next_sequence(true, Some("2026-10-01")),
        SequenceType::OneOff
    );
}

#[test]
fn mandates_are_saved_listed_changed_and_deleted() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let m = v.save_mandate(None, input(acc, "M-1")).unwrap();
    assert_eq!(m.debtor_iban, "DE89370400440532013000"); // normalised
    assert_eq!(m.next_sequence, "FRST");
    assert_eq!(v.list_mandates(Some(acc)).unwrap().len(), 1);
    assert!(v.list_mandates(Some(acc + 9999)).unwrap().is_empty());

    let mut changed = input(acc, "M-1");
    changed.scheme = MandateScheme::B2b;
    changed.active = false;
    let m2 = v.save_mandate(Some(m.id), changed).unwrap();
    assert_eq!(m2.scheme, MandateScheme::B2b);
    assert!(!m2.active);

    v.delete_mandate(m.id).unwrap();
    assert!(v.list_mandates(None).unwrap().is_empty());
}

#[test]
fn reference_is_unique_per_account_and_input_is_checked() {
    let (v, _dir) = vault();
    let accounts = v.list_accounts().unwrap();
    let (a, b) = (accounts[0].id, accounts[1].id);
    let first = v.save_mandate(None, input(a, "M-1")).unwrap();
    assert!(v.save_mandate(None, input(a, "M-1")).is_err());
    assert!(v.save_mandate(None, input(b, "M-1")).is_ok()); // other creditor account
    assert!(v.save_mandate(Some(first.id), input(a, "M-1")).is_ok()); // itself

    let mut bad = input(a, "M-2");
    bad.debtor_iban = "DE00".into();
    assert!(v.save_mandate(None, bad).is_err());
    let mut bad = input(a, "M-2");
    bad.signed_date = "15.01.2025".into();
    assert!(v.save_mandate(None, bad).is_err());
    let mut bad = input(a, "");
    bad.reference = "  ".into();
    assert!(v.save_mandate(None, bad).is_err());
    let mut bad = input(a, "Müller_2");
    assert!(v.save_mandate(None, bad.clone()).is_err()); // umlaut and underscore
    bad.reference = "/M-2".into();
    assert!(v.save_mandate(None, bad.clone()).is_err());
    let mut bad = input(a, "M-2");
    bad.debtor_bic = "XX".into();
    assert!(v.save_mandate(None, bad).is_err());
}

#[test]
fn creditor_id_is_per_account_with_a_suggestion() {
    let (v, _dir) = vault();
    let accounts = v.list_accounts().unwrap();
    let (a, b) = (accounts[0].id, accounts[1].id);
    assert_eq!(v.creditor_id(a).unwrap(), "");
    assert_eq!(v.suggested_creditor_id().unwrap(), "");
    v.set_creditor_id(a, " de98zzz09999999999 ".into()).unwrap();
    assert_eq!(v.creditor_id(a).unwrap(), "DE98ZZZ09999999999");
    assert_eq!(v.creditor_id(b).unwrap(), "");
    assert_eq!(v.suggested_creditor_id().unwrap(), "DE98ZZZ09999999999");
    assert!(v.set_creditor_id(b, "DE00ZZZ00000000000".into()).is_err());
    v.set_creditor_id(a, "".into()).unwrap();
    assert_eq!(v.creditor_id(a).unwrap(), "");
}

#[test]
fn csv_import_reads_a_member_list_and_reports_faulty_lines() {
    let text = "\u{feff}Name;IBAN;Mandatsreferenz;Datum;Art;Betrag;Zweck;Einmalig\n\
Mia Beispiel;DE89 3704 0044 0532 0130 00;M-1;15.01.2025;CORE;12,50;Beitrag;nein\n\
Jan Muster;DE00;M-2;2025-02-01;;;;\n\
Eva Probe;DE02120300000000202051;M-3;2025-03-01;B2B;;;ja\n";
    let imp = parse_mandate_csv(text.into());
    assert!(imp.problems.is_empty(), "{:?}", imp.problems);
    assert_eq!(imp.rows.len(), 3);
    let a = &imp.rows[0];
    assert_eq!(
        (a.signed_date.as_str(), a.default_amount_cents),
        ("2025-01-15", 1250)
    );
    assert!(a.errors.is_empty());
    assert!(!imp.rows[1].errors.is_empty()); // IBAN
    assert_eq!(imp.rows[2].scheme, MandateScheme::B2b);
    assert!(imp.rows[2].one_off);

    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let r = v.import_mandate_rows(acc, imp.rows.clone()).unwrap();
    assert_eq!((r.created, r.updated, r.failed.len()), (2, 0, 1));
    assert!(r.failed[0].starts_with("3:"), "{:?}", r.failed);
    // importing again updates by reference
    let r = v.import_mandate_rows(acc, imp.rows).unwrap();
    assert_eq!((r.created, r.updated), (0, 2));
    assert_eq!(v.list_mandates(Some(acc)).unwrap().len(), 2);
}

/// A list without some of the columns updates the others and leaves the rest of a known mandate alone.
#[test]
fn csv_import_keeps_what_the_file_does_not_say() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let import = |text: &str| {
        let r = v
            .import_mandate_rows(acc, parse_mandate_csv(text.into()).rows)
            .unwrap();
        assert_eq!((r.created, r.updated, r.failed.len()), (0, 1, 0));
        v.list_mandates(Some(acc)).unwrap().remove(0)
    };
    let old = v
        .save_mandate(
            None,
            MandateInput {
                account_id: acc,
                debtor_name: "Mia Beispiel".into(),
                debtor_iban: "DE89370400440532013000".into(),
                debtor_bic: "COBADEFFXXX".into(),
                reference: "M-1".into(),
                signed_date: "2025-01-15".into(),
                scheme: MandateScheme::B2b,
                one_off: true,
                default_amount_cents: 1250,
                default_purpose: "Beitrag".into(),
                note: "zahlt halbjährlich".into(),
                active: false,
            },
        )
        .unwrap();
    // used up: an import must not make it collectable again
    v.mark_collected(vec![old.id], "2025-02-01".into()).unwrap();
    for header in ["Name;IBAN;Mandatsreferenz;Datum\n", ""] {
        let m = import(&format!(
            "{header}Mia Neu;DE89370400440532013000;M-1;2025-01-15"
        ));
        assert_eq!(m.debtor_name, "Mia Neu");
        assert_eq!(
            (m.debtor_bic, m.scheme),
            (old.debtor_bic.clone(), old.scheme)
        );
        assert!(m.one_off && !m.active && m.last_collected.is_some());
        assert_eq!(
            (m.default_amount_cents, m.default_purpose, m.note),
            (1250, old.default_purpose.clone(), old.note.clone())
        );
    }
    // a new account at another bank: not with the old BIC
    let m =
        import("Name;IBAN;Mandatsreferenz;Datum\nMia Neu;DE02120300000000202051;M-1;2025-01-15");
    assert_eq!(m.debtor_bic, "");
    // what the file says counts, also an empty cell; there is no column for the note
    let m = import(
        "Name;IBAN;BIC;Mandatsreferenz;Datum;Art;Betrag;Zweck;Einmalig;Aktiv\n\
         Mia Neu;DE02120300000000202051;;M-1;2025-01-15;CORE;;;nein;ja",
    );
    assert_eq!(
        (
            m.scheme,
            m.one_off,
            m.active,
            m.default_amount_cents,
            m.default_purpose.as_str(),
            m.note
        ),
        (MandateScheme::Core, false, true, 0, "", old.note)
    );
}

#[test]
fn csv_without_header_uses_the_default_order_and_flags_a_missing_file() {
    let imp = parse_mandate_csv("Mia;DE89370400440532013000;M-1;2025-01-15".into());
    assert_eq!(imp.rows.len(), 1);
    assert!(imp.rows[0].errors.is_empty());
    assert!(!parse_mandate_csv(String::new()).problems.is_empty());
    let bad = parse_mandate_csv("Name;IBAN\nMia;DE89370400440532013000".into());
    assert!(!bad.problems.is_empty());
}

#[test]
fn collection_files_are_grouped_by_scheme_and_sequence() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let a = v.save_mandate(None, input(acc, "M-A")).unwrap();
    let b = v.save_mandate(None, input(acc, "M-B")).unwrap();
    let mut oneoff = input(acc, "M-C");
    oneoff.one_off = true;
    let c = v.save_mandate(None, oneoff).unwrap();
    let items = |ids: &[i64]| {
        ids.iter()
            .map(|&mandate_id| CollectionItem {
                mandate_id,
                amount_cents: 1500,
                purpose: String::new(),
                last_collection: false,
            })
            .collect::<Vec<_>>()
    };

    // no creditor ID yet
    assert!(
        v.build_collection_files(acc, items(&[a.id]), "2026-12-01".into())
            .is_err()
    );
    v.set_creditor_id(acc, "DE98ZZZ09999999999".into()).unwrap();
    assert!(
        v.build_collection_files(acc, vec![], "2026-12-01".into())
            .is_err()
    );
    assert!(
        v.build_collection_files(acc, items(&[a.id]), "01.12.2026".into())
            .is_err()
    );

    let files = v
        .build_collection_files(acc, items(&[a.id, b.id, c.id]), "2026-12-01".into())
        .unwrap();
    assert_eq!(files.len(), 2); // CORE/FRST (a, b) and CORE/OOFF (c)
    let frst = files.iter().find(|f| f.sequence == "FRST").unwrap();
    assert_eq!((frst.count, frst.total_cents), (2, 3000));
    assert!(frst.xml.contains("<SeqTp>FRST</SeqTp>") && frst.xml.contains("<MndtId>M-A</MndtId>"));
    assert!(frst.xml.contains("<EndToEndId>M-A-20261201</EndToEndId>"));
    assert_eq!(frst.file_name, "lastschrift-CORE-FRST-2026-12-01.xml");
    assert!(files.iter().any(|f| f.sequence == "OOFF" && f.count == 1));

    // after the run the next collection of a recurring mandate is RCUR
    v.mark_collected(frst.mandate_ids.clone(), "2026-12-01".into())
        .unwrap();
    assert_eq!(v.mandate(a.id).unwrap().unwrap().next_sequence, "RCUR");
    assert_eq!(v.mandate(c.id).unwrap().unwrap().next_sequence, "OOFF");
    let again = v
        .build_collection_files(acc, items(&[a.id]), "2027-01-02".into())
        .unwrap();
    assert_eq!(again[0].sequence, "RCUR");
    // an earlier due date never moves the last collection back
    v.mark_collected(vec![a.id], "2026-06-01".into()).unwrap();
    assert_eq!(
        v.mandate(a.id).unwrap().unwrap().last_collected.as_deref(),
        Some("2026-12-01")
    );

    // inactive and foreign mandates are refused
    let mut off = input(acc, "M-D");
    off.active = false;
    let d = v.save_mandate(None, off).unwrap();
    assert!(
        v.build_collection_files(acc, items(&[d.id]), "2027-01-02".into())
            .is_err()
    );
    assert!(
        v.build_collection_files(acc + 1, items(&[a.id]), "2027-01-02".into())
            .is_err()
    );
}

/// A vault with a run of four files (`FNAL`, `RCUR`, `FRST`, `OOFF`), all due on 2026-12-01.
fn run_of_four() -> (std::sync::Arc<Vault>, TempDir, Vec<DebitFile>) {
    let (v, dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    v.set_creditor_id(acc, "DE98ZZZ09999999999".into()).unwrap();
    let mut items = Vec::new();
    for reference in ["M-FNAL", "M-RCUR", "M-FRST", "M-OOFF"] {
        let mut m = input(acc, reference);
        m.one_off = reference == "M-OOFF";
        let mandate_id = v.save_mandate(None, m).unwrap().id;
        if matches!(reference, "M-FNAL" | "M-RCUR") {
            v.mark_collected(vec![mandate_id], "2026-11-01".into())
                .unwrap();
        }
        items.push(CollectionItem {
            mandate_id,
            amount_cents: 1500,
            purpose: String::new(),
            last_collection: reference != "M-RCUR",
        });
    }
    let files = v
        .build_collection_files(acc, items, "2026-12-01".into())
        .unwrap();
    (v, dir, files)
}

/// (reference, active, last collection) of every mandate.
fn states(v: &Vault) -> Vec<(String, bool, Option<String>)> {
    let mut all = v.list_mandates(None).unwrap();
    all.sort_by(|a, b| a.reference.cmp(&b.reference));
    let state = |m: Mandate| (m.reference, m.active, m.last_collected);
    all.into_iter().map(state).collect()
}

#[test]
fn marking_files_switches_off_only_the_mandate_of_the_last_collection() {
    let (v, _dir, files) = run_of_four();
    let due = Some("2026-12-01".to_string());
    let marked = ["M-FNAL", "M-FRST", "M-OOFF", "M-RCUR"]
        .map(|r| (r.to_string(), r != "M-FNAL", due.clone()));
    // a second click, or a mandate switched off by hand before, changes nothing
    for _ in 0..2 {
        v.mark_files_collected(files.clone(), "2026-12-01".into())
            .unwrap();
        assert_eq!(states(&v), marked);
    }
}

#[test]
fn marking_files_stores_all_or_nothing() {
    let (v, _dir, files) = run_of_four();
    let before = states(&v);
    // the switch-off fails after the dates were written
    v.db()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER full BEFORE UPDATE OF active ON mandates
             BEGIN SELECT RAISE(ABORT, 'disk full'); END",
        )
        .unwrap();
    for order in [files.iter().rev().cloned().collect(), files] {
        assert!(v.mark_files_collected(order, "2026-12-01".into()).is_err());
        assert_eq!(states(&v), before);
    }
}

#[test]
fn a_pain008_file_is_imported_as_mandates_with_their_sequence() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].clone();
    let iban = acc.iban.clone();
    let acc = acc.id;
    let xml = |seq: &str, iban: &str| {
        format!(
            "<Document><CstmrDrctDbtInitn><PmtInf><PmtTpInf><LclInstrm><Cd>CORE</Cd></LclInstrm><SeqTp>{seq}</SeqTp></PmtTpInf>\
<ReqdColltnDt>2026-11-30</ReqdColltnDt><CdtrAcct><Id><IBAN>{iban}</IBAN></Id></CdtrAcct>\
<CdtrSchmeId><Id><PrvtId><Othr><Id>DE98ZZZ09999999999</Id></Othr></PrvtId></Id></CdtrSchmeId>\
<DrctDbtTxInf><PmtId><EndToEndId>E1</EndToEndId></PmtId><InstdAmt Ccy=\"EUR\">12.50</InstdAmt>\
<DrctDbtTx><MndtRltdInf><MndtId>M-IMP</MndtId><DtOfSgntr>2024-03-01</DtOfSgntr></MndtRltdInf></DrctDbtTx>\
<Dbtr><Nm>Mia Beispiel</Nm></Dbtr><DbtrAcct><Id><IBAN>DE89370400440532013000</IBAN></Id></DbtrAcct>\
<RmtInf><Ustrd>Beitrag</Ustrd></RmtInf></DrctDbtTxInf></PmtInf></CstmrDrctDbtInitn></Document>"
        )
    };
    // a file of another creditor account is refused
    assert!(
        v.import_pain008(acc, xml("RCUR", "DE02120300000000202051"))
            .is_err()
    );
    assert!(v.import_pain008(acc, "<Document/>".into()).is_err());

    let r = v.import_pain008(acc, xml("RCUR", &iban)).unwrap();
    assert_eq!(
        (r.created, r.updated, r.failed.len()),
        (1, 0, 0),
        "{:?}",
        r.failed
    );
    let m = &v.list_mandates(Some(acc)).unwrap()[0];
    assert_eq!(
        (m.reference.as_str(), m.default_amount_cents),
        ("M-IMP", 1250)
    );
    assert_eq!(m.next_sequence, "RCUR"); // taken over from the file
    assert_eq!(v.creditor_id(acc).unwrap(), "DE98ZZZ09999999999");
    // importing it again updates the mandate
    let r = v.import_pain008(acc, xml("RCUR", &iban)).unwrap();
    assert_eq!((r.created, r.updated), (0, 1));
    // a first collection stays FRST
    v.delete_mandate(m.id).unwrap();
    v.import_pain008(acc, xml("FRST", &iban)).unwrap();
    assert_eq!(v.list_mandates(Some(acc)).unwrap()[0].next_sequence, "FRST");
}

/// A `pain.008` file with the one mandate M-IMP, signed on 2024-03-01.
fn file_due(iban: &str, sequence: &str, due: &str) -> String {
    format!(
        "<Document><CstmrDrctDbtInitn><PmtInf><PmtTpInf><LclInstrm><Cd>CORE</Cd></LclInstrm><SeqTp>{sequence}</SeqTp></PmtTpInf>\
{due}<CdtrAcct><Id><IBAN>{iban}</IBAN></Id></CdtrAcct>\
<DrctDbtTxInf><PmtId><EndToEndId>E1</EndToEndId></PmtId><InstdAmt Ccy=\"EUR\">12.50</InstdAmt>\
<DrctDbtTx><MndtRltdInf><MndtId>M-IMP</MndtId><DtOfSgntr>2024-03-01</DtOfSgntr></MndtRltdInf></DrctDbtTx>\
<Dbtr><Nm>Mia Beispiel</Nm></Dbtr><DbtrAcct><Id><IBAN>DE89370400440532013000</IBAN></Id></DbtrAcct>\
</DrctDbtTxInf></PmtInf></CstmrDrctDbtInitn></Document>"
    )
}

/// Sequence of the next collection, last collection and unclear due date after importing files that
/// are due `due` days from today (`None`: the file names no date).
fn after_import(sequence: &str, due: &[Option<i64>], collected: Option<i64>) -> [String; 3] {
    let day = |n| crate::dates::iso(crate::dates::today() + crate::dates::days(n));
    let relative = |date: Option<String>| match date {
        Some(d) if d == "2024-03-01" => "signed".to_string(),
        Some(d) => (-40..40)
            .find(|n| day(*n) == d)
            .map_or(d, |n| n.to_string()),
        None => "-".into(),
    };
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].clone();
    for (n, due) in due.iter().enumerate() {
        let due = due.map_or(String::new(), |n| {
            format!("<ReqdColltnDt>{}</ReqdColltnDt>", day(n))
        });
        v.import_pain008(acc.id, file_due(&acc.iban, sequence, &due))
            .unwrap();
        if let (0, Some(c)) = (n, collected) {
            let id = v.list_mandates(Some(acc.id)).unwrap()[0].id;
            v.mark_collected(vec![id], day(c)).unwrap();
        }
    }
    let m = v.list_mandates(Some(acc.id)).unwrap().remove(0);
    [
        m.next_sequence,
        relative(m.last_collected),
        relative(m.unclear_due),
    ]
}

#[test]
fn an_imported_file_that_is_due_later_makes_its_mandates_unclear() {
    for (sequence, next, last) in [
        ("RCUR", "RCUR", "signed"),
        ("FNAL", "RCUR", "signed"),
        ("FRST", "FRST", "-"),
        ("OOFF", "OOFF", "-"),
    ] {
        for due in [0, 5] {
            let got = after_import(sequence, &[Some(due)], None);
            assert_eq!(got, [next, last, &due.to_string()], "{sequence}, due {due}");
        }
        let past = if sequence == "FRST" { "-" } else { "-30" };
        let got = after_import(sequence, &[Some(-30)], None);
        assert_eq!(got, [next, past, "-"], "{sequence}, past");
        let got = after_import(sequence, &[None], None);
        assert_eq!(got, [next, last, "-"], "{sequence}, without a date");
    }
}

#[test]
fn an_import_does_not_touch_what_is_known_for_certain() {
    // the file of a collection already marked as collected
    assert_eq!(
        after_import("RCUR", &[Some(5), Some(5)], Some(5)),
        ["RCUR", "5", "-"]
    );
    // the file of one before the last
    assert_eq!(
        after_import("RCUR", &[Some(-30), Some(5)], Some(9)),
        ["RCUR", "9", "-"]
    );
    // imported before the later one was marked: that says nothing about this one
    assert_eq!(
        after_import("RCUR", &[Some(5), Some(5)], Some(9)),
        ["RCUR", "9", "5"]
    );
    // the file of the next one
    assert_eq!(
        after_import("RCUR", &[Some(5), Some(9)], Some(5)),
        ["RCUR", "5", "9"]
    );
    // an older file
    assert_eq!(
        after_import("RCUR", &[Some(-3), Some(-30)], None),
        ["RCUR", "-3", "-"]
    );
    assert_eq!(
        after_import("RCUR", &[Some(9), Some(5)], None),
        ["RCUR", "signed", "9"]
    );
}

#[test]
fn csv_export_is_read_back_by_the_import() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let mut tricky = input(acc, "M-1");
    tricky.debtor_name = "Muster; \"Bau\" GmbH".into();
    tricky.active = false;
    v.save_mandate(None, tricky).unwrap();
    let mut b2b = input(acc, "M-2");
    b2b.scheme = MandateScheme::B2b;
    b2b.one_off = true;
    v.save_mandate(None, b2b).unwrap();
    let csv = v.export_mandates_csv(acc).unwrap();
    let back = parse_mandate_csv(csv);
    assert!(back.problems.is_empty(), "{:?}", back.problems);
    assert!(
        back.rows.iter().all(|r| r.errors.is_empty()),
        "{:?}",
        back.rows
    );
    let m1 = back.rows.iter().find(|r| r.reference == "M-1").unwrap();
    assert_eq!(m1.debtor_name, "Muster; \"Bau\" GmbH");
    assert!(!m1.active);
    let m2 = back.rows.iter().find(|r| r.reference == "M-2").unwrap();
    assert!(m2.one_off && m2.scheme == MandateScheme::B2b && m2.active);
    assert_eq!(m2.default_amount_cents, 1500);
}

#[test]
fn the_last_collection_is_final() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    v.set_creditor_id(acc, "DE98ZZZ09999999999".into()).unwrap();
    let m = v.save_mandate(None, input(acc, "M-F")).unwrap();
    v.mark_collected(vec![m.id], "2026-10-01".into()).unwrap();
    let item = |last| {
        vec![CollectionItem {
            mandate_id: m.id,
            amount_cents: 1500,
            purpose: String::new(),
            last_collection: last,
        }]
    };
    let f = v
        .build_collection_files(acc, item(true), "2026-12-01".into())
        .unwrap();
    assert_eq!(f[0].sequence, "FNAL");
    assert!(f[0].xml.contains("<SeqTp>FNAL</SeqTp>"));
    // a first collection cannot be final
    let m2 = v.save_mandate(None, input(acc, "M-G")).unwrap();
    let it = vec![CollectionItem {
        mandate_id: m2.id,
        amount_cents: 1500,
        purpose: String::new(),
        last_collection: true,
    }];
    assert_eq!(
        v.build_collection_files(acc, it, "2026-12-01".into())
            .unwrap()[0]
            .sequence,
        "FRST"
    );
}

fn book(
    v: &Vault,
    account_id: i64,
    ext: &str,
    date: &str,
    cents: i64,
    purpose: &str,
    mandate: &str,
    e2e: &str,
) {
    let db = v.db().unwrap();
    db.execute(
        "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents, currency,
                counterparty, counterparty_iban, purpose, booking_text, mandate_id, end_to_end_id)
         VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', 'Mia Beispiel', 'DE89370400440532013000', ?5, 'Lastschrift', ?6, ?7)",
        rusqlite::params![account_id, ext, date, cents, purpose, mandate, e2e],
    )
    .unwrap();
}

#[test]
fn returns_flag_the_mandate_until_acknowledged() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let m = v.save_mandate(None, input(acc, "M-RET")).unwrap();
    let other = v.save_mandate(None, input(acc, "M-OTHER")).unwrap();
    // collected via the EndToEndId, returned via the mandate reference
    book(
        &v,
        acc,
        "c1",
        "2026-10-05",
        1500,
        "Beitrag",
        "",
        "M-RET-20261005",
    );
    book(
        &v,
        acc,
        "r1",
        "2026-10-09",
        -1500,
        "Rückgabe Lastschrift MS03 Beitrag",
        "M-RET",
        "",
    );
    // unrelated booking and a different mandate
    book(&v, acc, "x1", "2026-10-09", -999, "Miete", "", "");
    book(&v, acc, "o1", "2026-10-06", 1500, "Beitrag", "M-OTHER", "");

    let all = v.mandate_bookings(m.id).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all[0].is_return && !all[0].acknowledged);
    assert_eq!(all[0].reason_code, "MS03");
    assert!(!all[1].is_return);
    assert!(
        v.mandate_bookings(other.id)
            .unwrap()
            .iter()
            .all(|b| !b.is_return)
    );

    let open = v.open_mandate_returns(Some(acc)).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].mandate_id, m.id);

    v.acknowledge_mandate_returns(m.id).unwrap();
    assert!(v.open_mandate_returns(Some(acc)).unwrap().is_empty());
    // a later return flags it again
    book(
        &v,
        acc,
        "r2",
        "2026-11-09",
        -1500,
        "Rücklastschrift AC04",
        "M-RET",
        "",
    );
    let open = v.open_mandate_returns(None).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].reason_code, "AC04");
}

#[test]
fn iban_match_needs_the_reference_in_the_purpose() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let m = v.save_mandate(None, input(acc, "M-IBAN")).unwrap();
    book(
        &v,
        acc,
        "a",
        "2026-10-09",
        -1500,
        "Rücklastschrift zu M-IBAN",
        "",
        "",
    );
    book(
        &v,
        acc,
        "b",
        "2026-10-10",
        -1500,
        "Rücklastschrift ohne Bezug",
        "",
        "",
    );
    assert_eq!(v.mandate_bookings(m.id).unwrap().len(), 1);
}

#[test]
fn long_references_still_match_their_collections() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let long = "MITGLIED-2025-ABTEILUNG-JUGEND-0042";
    let m = v.save_mandate(None, input(acc, long)).unwrap();
    // the EndToEndId keeps only the first 26 characters of the reference
    book(
        &v,
        acc,
        "c",
        "2026-10-05",
        1500,
        "Beitrag",
        "",
        "MITGLIED-2025-ABTEILUNG-JU-20261005",
    );
    book(
        &v,
        acc,
        "r",
        "2026-10-09",
        -1500,
        "Rücklastschrift MS02",
        "",
        "MITGLIED-2025-ABTEILUNG-JU-20261005",
    );
    let b = v.mandate_bookings(m.id).unwrap();
    assert_eq!(b.len(), 2);
    assert_eq!(v.open_mandate_returns(None).unwrap().len(), 1);
}

#[test]
fn a_run_rejects_duplicates_and_collected_one_off_mandates() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    v.set_creditor_id(acc, "DE98ZZZ09999999999".into()).unwrap();
    let a = v.save_mandate(None, input(acc, "M-A")).unwrap();
    let item = |id| CollectionItem {
        mandate_id: id,
        amount_cents: 1000,
        purpose: String::new(),
        last_collection: false,
    };
    let date = "2026-12-01".to_string();
    let e = v
        .build_collection_files(acc, vec![item(a.id), item(a.id)], date.clone())
        .unwrap_err();
    assert!(
        e.to_string().contains("mehrfach") || e.to_string().contains("more than once"),
        "{e}"
    );

    let mut one = input(acc, "M-ONE");
    one.one_off = true;
    let o = v.save_mandate(None, one).unwrap();
    assert!(
        v.build_collection_files(acc, vec![item(o.id)], date.clone())
            .is_ok()
    );
    v.mark_collected(vec![o.id], date.clone()).unwrap();
    assert!(
        v.build_collection_files(acc, vec![item(o.id)], date)
            .is_err()
    );
}

#[test]
fn bulk_import_is_one_pass_and_updates_known_references() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let mut text = String::from("Name;IBAN;Mandatsreferenz;Datum\n");
    for i in 0..3000 {
        text.push_str(&format!(
            "Mitglied {i};DE89370400440532013000;M-{i};2025-01-15\n"
        ));
    }
    let t = std::time::Instant::now();
    let parsed = parse_mandate_csv(text.clone());
    let r = v.import_mandate_rows(acc, parsed.rows).unwrap();
    assert_eq!((r.created, r.updated, r.failed.len()), (3000, 0, 0));
    let r = v
        .import_mandate_rows(acc, parse_mandate_csv(text).rows)
        .unwrap();
    assert_eq!((r.created, r.updated), (0, 3000));
    assert!(
        t.elapsed().as_secs() < 20,
        "import too slow: {:?}",
        t.elapsed()
    );
}

#[test]
fn csv_export_guards_formulas_and_import_takes_the_guard_off() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let mut m = input(acc, "M-F");
    m.debtor_name = "=HYPERLINK(\"x\")".into();
    v.save_mandate(None, m).unwrap();
    let csv = v.export_mandates_csv(acc).unwrap();
    assert!(csv.contains("'=HYPERLINK"), "{csv}");
    let back = parse_mandate_csv(csv);
    assert_eq!(back.rows[0].debtor_name, "=HYPERLINK(\"x\")");
}

#[test]
fn amounts_above_the_sepa_limit_are_refused() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    let mut m = input(acc, "M-BIG");
    m.default_amount_cents = 100_000_000_000;
    assert!(v.save_mandate(None, m).is_err());
}

// --- vault merge (iCloud peer snapshot) ---

fn tick() {
    // stamps are milliseconds: let the next edit be strictly newer
    std::thread::sleep(std::time::Duration::from_millis(3));
}

fn merge(into: &Vault, from: &Vault) {
    into.merge_other_vault(from.file_path(), vec![5u8; 32])
        .unwrap();
}

fn first_account(v: &Vault) -> i64 {
    v.list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Musterbank Girokonto")
        .unwrap()
        .id
}

#[test]
fn merge_carries_uncertain_collection_locks_with_mapped_account_ids() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    // Shift a's account ids so b's numeric id cannot accidentally be the local target.
    for i in 0..3 {
        a.create_offline_account(
            format!("Lokal {i}"),
            crate::models::AccountKind::Checking,
            "EUR".into(),
            0,
        )
        .unwrap();
    }
    let theirs = b
        .create_offline_account(
            "Geteilt".into(),
            crate::models::AccountKind::Checking,
            "EUR".into(),
            0,
        )
        .unwrap();
    b.set_setting("collection.uncertain".into(), theirs.to_string())
        .unwrap();
    let local = a
        .create_offline_account(
            "Lokal gesperrt".into(),
            crate::models::AccountKind::Checking,
            "EUR".into(),
            0,
        )
        .unwrap();
    a.set_setting("collection.uncertain".into(), local.to_string())
        .unwrap();

    merge(&a, &b);

    let shared = a
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|account| account.name == "Geteilt")
        .unwrap()
        .id;
    assert_ne!(
        shared, theirs,
        "the other vault's account id must be remapped"
    );
    let stored = a
        .get_setting("collection.uncertain".into())
        .unwrap()
        .unwrap();
    let ids: Vec<i64> = stored.split(',').map(|id| id.parse().unwrap()).collect();
    assert!(ids.contains(&local), "local lock survives: {stored}");
    assert!(
        ids.contains(&shared),
        "remote lock survives under the local id: {stored}"
    );
    assert!(
        !ids.contains(&theirs),
        "never keep the other vault's raw id: {stored}"
    );
}

fn by_ref(v: &Vault, reference: &str) -> Option<Mandate> {
    v.list_mandates(None)
        .unwrap()
        .into_iter()
        .find(|m| m.reference == reference)
}

#[test]
fn merge_brings_over_new_mandates_and_the_creditor_id() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let acc = first_account(&b);
    b.save_mandate(None, input(acc, "M-1")).unwrap();
    b.set_creditor_id(acc, "DE98ZZZ09999999999".into()).unwrap();
    merge(&a, &b);
    let m = by_ref(&a, "M-1").unwrap();
    assert_eq!(m.account_id, first_account(&a));
    assert_eq!(
        a.creditor_id(first_account(&a)).unwrap(),
        "DE98ZZZ09999999999"
    );
    // merging again changes nothing
    merge(&a, &b);
    assert_eq!(a.list_mandates(None).unwrap().len(), 1);
}

#[test]
fn merge_newest_edit_wins_but_collections_are_never_taken_back() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let (acc_a, acc_b) = (first_account(&a), first_account(&b));
    let m = a.save_mandate(None, input(acc_a, "M-1")).unwrap();
    merge(&b, &a);
    tick();
    // b edits the mandate, a collects it later
    let mb = by_ref(&b, "M-1").unwrap();
    let mut edit = input(acc_b, "M-1");
    edit.default_amount_cents = 2500;
    b.save_mandate(Some(mb.id), edit).unwrap();
    tick();
    a.mark_collected(vec![m.id], "2026-10-01".into()).unwrap();
    merge(&a, &b);
    let got = by_ref(&a, "M-1").unwrap();
    assert_eq!(got.default_amount_cents, 2500, "b's later edit wins");
    assert_eq!(got.last_collected.as_deref(), Some("2026-10-01"));
    merge(&b, &a);
    let got = by_ref(&b, "M-1").unwrap();
    assert_eq!(got.last_collected.as_deref(), Some("2026-10-01"));
    assert_eq!(got.default_amount_cents, 2500);
}

/// A mandate both devices have, collected before.
fn shared_mandate(a: &Vault, b: &Vault) {
    let id = a
        .save_mandate(None, input(first_account(a), "M-1"))
        .unwrap()
        .id;
    a.mark_collected(vec![id], "2026-09-01".into()).unwrap();
    merge(b, a);
    tick();
}

/// The last collection (`FNAL`) of `M-1` on `v`.
fn end_mandate(v: &Vault) {
    let file = DebitFile {
        file_name: String::new(),
        scheme: MandateScheme::Core,
        sequence: "FNAL".into(),
        count: 1,
        total_cents: 1500,
        xml: String::new(),
        mandate_ids: vec![by_ref(v, "M-1").unwrap().id],
    };
    v.mark_files_collected(vec![file], "2026-10-01".into())
        .unwrap();
    tick();
}

/// Edits note and switch of `M-1` on `v`.
fn edit(v: &Vault, note: &str, active: bool) {
    let mut m = input(first_account(v), "M-1");
    m.note = note.into();
    m.active = active;
    v.save_mandate(Some(by_ref(v, "M-1").unwrap().id), m)
        .unwrap();
    tick();
}

/// (note, active, last collection) of `M-1`.
fn seen(v: &Vault) -> (String, bool, Option<String>) {
    let m = by_ref(v, "M-1").unwrap();
    (m.note, m.active, m.last_collected)
}

#[test]
fn an_edit_that_did_not_know_of_the_last_collection_does_not_switch_the_mandate_on() {
    for ended_merges_first in [true, false] {
        let (a, _da) = vault();
        let (b, _db) = vault();
        let (c, _dc) = vault();
        shared_mandate(&a, &b);
        end_mandate(&a);
        edit(&b, "neu", true);
        // a third device has the edit, and the collection without the end (marked by hand, or an older app)
        merge(&c, &b);
        c.mark_collected(vec![by_ref(&c, "M-1").unwrap().id], "2026-10-01".into())
            .unwrap();
        let (first, second) = if ended_merges_first {
            (&a, &b)
        } else {
            (&b, &a)
        };
        merge(first, second);
        // an edit made before the other device answers is not lost
        if ended_merges_first {
            edit(&b, "neuer", true);
        }
        for _ in 0..2 {
            merge(second, first);
            merge(first, second);
            merge(&c, first);
            merge(first, &c);
            merge(second, &c);
        }
        let note = if ended_merges_first { "neuer" } else { "neu" };
        for v in [&a, &b, &c] {
            assert_eq!(
                seen(v),
                (note.into(), false, Some("2026-10-01".into())),
                "ended merges first: {ended_merges_first}"
            );
        }
        // switched on again by someone who knows of it
        edit(&b, "doch", true);
        for (into, from) in [(&a, &b), (&c, &a), (&b, &c)] {
            merge(into, from);
            assert!(seen(into).1, "ended merges first: {ended_merges_first}");
        }
    }
}

/// `b` had deleted it before the end, which therefore wins over the deletion, and entered another one after it.
#[test]
fn a_mandate_entered_after_the_end_of_another_one_is_active() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    shared_mandate(&a, &b);
    b.delete_mandate(by_ref(&b, "M-1").unwrap().id).unwrap();
    tick();
    end_mandate(&a);
    b.save_mandate(None, input(first_account(&b), "M-1"))
        .unwrap();
    merge(&a, &b);
    merge(&b, &a);
    assert!(seen(&a).1 && seen(&b).1);
}

#[test]
fn merge_keeps_a_deleted_mandate_deleted_unless_it_was_edited_afterwards() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let acc_a = first_account(&a);
    let m = a.save_mandate(None, input(acc_a, "M-1")).unwrap();
    merge(&b, &a);
    tick();
    a.delete_mandate(m.id).unwrap();
    // the older copy on b does not bring it back, and b learns the deletion
    merge(&a, &b);
    assert!(by_ref(&a, "M-1").is_none());
    merge(&b, &a);
    assert!(by_ref(&b, "M-1").is_none());
    // an edit made after the deletion wins
    tick();
    let acc_b = first_account(&b);
    b.save_mandate(None, input(acc_b, "M-1")).unwrap();
    merge(&a, &b);
    assert!(by_ref(&a, "M-1").is_some());
}

/// A one-off mandate known on both devices, collected on the first one only.
fn used_one_off(a: &Vault, b: &Vault) -> i64 {
    let mut one_off = input(first_account(a), "M-1");
    one_off.one_off = true;
    let id = a.save_mandate(None, one_off).unwrap().id;
    merge(b, a);
    tick();
    a.mark_collected(vec![id], "2026-10-01".into()).unwrap();
    id
}

fn edit_note(v: &Vault, reference: &str) {
    let mut edit = input(first_account(v), reference);
    edit.one_off = true;
    edit.note = "neu".into();
    let id = by_ref(v, reference).unwrap().id;
    v.save_mandate(Some(id), edit).unwrap();
}

fn collected(v: &Vault, reference: &str) -> Option<String> {
    by_ref(v, reference).unwrap().last_collected
}

#[test]
fn a_used_mandate_edited_elsewhere_after_its_deletion_comes_back_as_used() {
    for deleting_device_merges_first in [true, false] {
        let (a, _da) = vault();
        let (b, _db) = vault();
        let id = used_one_off(&a, &b);
        a.delete_mandate(id).unwrap();
        tick();
        edit_note(&b, "M-1");
        if deleting_device_merges_first {
            merge(&a, &b);
            merge(&b, &a);
        } else {
            merge(&b, &a);
            merge(&a, &b);
        }
        for v in [&a, &b] {
            assert_eq!(by_ref(v, "M-1").unwrap().note, "neu");
            assert_eq!(collected(v, "M-1").as_deref(), Some("2026-10-01"));
        }
    }
}

#[test]
fn a_used_mandate_with_a_new_reference_does_not_free_the_old_one() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let id = used_one_off(&a, &b);
    let mut renamed = input(first_account(&a), "M-2");
    renamed.one_off = true;
    a.save_mandate(Some(id), renamed).unwrap();
    tick();
    edit_note(&b, "M-1");
    merge(&a, &b);
    assert_eq!(collected(&a, "M-1").as_deref(), Some("2026-10-01"));
    assert_eq!(collected(&a, "M-2").as_deref(), Some("2026-10-01"));
}

/// The device that deletes the mandate does not know of the collection.
#[test]
fn a_collection_survives_a_deletion_by_a_device_that_did_not_know_it() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let (c, _dc) = vault();
    used_one_off(&a, &b);
    merge(&c, &b);
    b.delete_mandate(by_ref(&b, "M-1").unwrap().id).unwrap();
    merge(&b, &a); // b learns of the collection after its deletion
    merge(&a, &b); // and a, which collected, deletes the mandate
    tick();
    edit_note(&c, "M-1");
    for v in [&a, &b] {
        merge(v, &c);
        assert_eq!(collected(v, "M-1").as_deref(), Some("2026-10-01"));
    }
}

#[test]
fn a_mandate_entered_again_or_renamed_to_a_deleted_reference_is_unused() {
    for rename in [false, true] {
        let (a, _da) = vault();
        let (b, _db) = vault();
        let other = a
            .save_mandate(None, input(first_account(&a), "M-9"))
            .unwrap();
        let id = used_one_off(&a, &b);
        a.delete_mandate(id).unwrap();
        merge(&b, &a);
        let mut again = input(first_account(&a), "M-1");
        again.one_off = true;
        a.save_mandate(rename.then_some(other.id), again).unwrap();
        merge(&a, &b);
        merge(&b, &a);
        for v in [&a, &b] {
            assert_eq!(collected(v, "M-1"), None);
        }
    }
}

fn enter_again(v: &Vault, reference: &str) {
    let mut again = input(first_account(v), reference);
    again.one_off = true;
    v.save_mandate(None, again).unwrap();
}

/// `a` still remembers the collection of the first mandate when the second one is deleted.
#[test]
fn a_collection_is_not_handed_to_the_next_mandate_with_the_reference() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let (c, _dc) = vault();
    let id = used_one_off(&a, &b);
    a.delete_mandate(id).unwrap();
    merge(&b, &a);
    enter_again(&b, "M-1");
    merge(&c, &b);
    b.delete_mandate(by_ref(&b, "M-1").unwrap().id).unwrap();
    merge(&a, &b);
    tick();
    edit_note(&c, "M-1");
    merge(&a, &c);
    assert_eq!(by_ref(&a, "M-1").unwrap().note, "neu");
    assert_eq!(collected(&a, "M-1"), None);
}

/// `a` still has the first mandate when it learns of the second one.
#[test]
fn a_mandate_entered_again_stays_unused_where_the_first_one_was_never_deleted() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let (c, _dc) = vault();
    let id = used_one_off(&b, &a);
    b.delete_mandate(id).unwrap();
    merge(&c, &b);
    enter_again(&b, "M-1");
    merge(&a, &b);
    merge(&a, &c);
    assert_eq!(collected(&a, "M-1"), None);
}

/// `b` entered it again, but a later edit of the first mandate on `c` wins: it is the first one.
#[test]
fn an_edit_of_the_used_mandate_that_wins_over_one_entered_again_stays_used() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let (c, _dc) = vault();
    let id = used_one_off(&a, &b);
    merge(&c, &b);
    a.delete_mandate(id).unwrap();
    b.delete_mandate(by_ref(&b, "M-1").unwrap().id).unwrap();
    enter_again(&b, "M-1");
    tick();
    edit_note(&c, "M-1");
    merge(&b, &c);
    merge(&a, &b);
    assert_eq!(by_ref(&a, "M-1").unwrap().note, "neu");
    assert_eq!(collected(&a, "M-1").as_deref(), Some("2026-10-01"));
}

/// Due date of the unclear collection of `M-IMP`.
fn unclear(v: &Vault) -> Option<String> {
    by_ref(v, "M-IMP").unwrap().unclear_due
}

/// A mandate on all three devices, whose collection is unclear on the first one only.
fn unclear_mandate() -> ([(std::sync::Arc<Vault>, TempDir); 3], i64, String) {
    let devices = [vault(), vault(), vault()];
    let a = &devices[0].0;
    let account = a.list_accounts().unwrap()[0].clone();
    let id = a.save_mandate(None, input(account.id, "M-IMP")).unwrap().id;
    devices[1..].iter().for_each(|(v, _)| merge(v, a));
    tick();
    let due = (crate::dates::today() + crate::dates::days(5)).to_string();
    let date = format!("<ReqdColltnDt>{due}</ReqdColltnDt>");
    a.import_pain008(account.id, file_due(&account.iban, "RCUR", &date))
        .unwrap();
    assert_eq!(unclear(a).as_ref(), Some(&due), "control");
    tick();
    (devices, id, due)
}

/// The device that knows of the unclear collection, or one that does not, deletes the mandate or changes its
/// reference. A copy edited elsewhere after that brings it back.
#[test]
fn a_mandate_that_comes_back_still_has_its_unclear_collection() {
    for (deleted_by_a, renamed) in [(true, false), (true, true), (false, false)] {
        for first in [0, 1] {
            let case = format!("{deleted_by_a} {renamed} {first}");
            let ([(a, _da), (b, _db), (c, _dc)], id, due) = unclear_mandate();
            if renamed {
                a.save_mandate(Some(id), input(first_account(&a), "M-2"))
                    .unwrap();
            } else if deleted_by_a {
                a.delete_mandate(id).unwrap();
            } else {
                c.delete_mandate(by_ref(&c, "M-IMP").unwrap().id).unwrap();
                merge(&a, &c);
                assert!(by_ref(&a, "M-IMP").is_none(), "control");
            }
            tick();
            edit_note(&b, "M-IMP");
            let [x, y] = [[&a, &b], [&b, &a]][first];
            for (into, from) in [(x, y), (y, x), (&c, x), (x, &c), (y, &c)].repeat(2) {
                merge(into, from);
            }
            for v in [&a, &b, &c] {
                assert_eq!(by_ref(v, "M-IMP").unwrap().note, "neu", "{case}");
                assert_eq!(unclear(v).as_ref(), Some(&due), "{case}");
            }
            // certain on one device: the kept marker does not open it again
            b.mark_collected(vec![by_ref(&b, "M-IMP").unwrap().id], due.clone())
                .unwrap();
            for (into, from) in [(&a, &b), (&c, &a), (&b, &c)] {
                merge(into, from);
                assert_eq!(unclear(into), None, "{case}");
            }
        }
    }
}

/// The device that deleted it learns of the unclear collection later, from the copy it does not take over.
#[test]
fn a_deleted_mandate_learns_of_its_unclear_collection() {
    let ([(a, _da), (b, _db), (c, _dc)], _, due) = unclear_mandate();
    c.delete_mandate(by_ref(&c, "M-IMP").unwrap().id).unwrap();
    merge(&c, &a);
    assert!(by_ref(&c, "M-IMP").is_none(), "control");
    tick();
    edit_note(&b, "M-IMP");
    merge(&c, &b);
    assert_eq!(unclear(&c), Some(due));
}

/// Together or not at all: after an aborted change or merge the next one brings the warning, also after reopening.
#[test]
fn a_mandate_never_changes_without_its_marker() {
    let ([(mut a, _da), (mut b, _db), _], id, due) = unclear_mandate();
    let sql = |v: &Vault, sql: &str| v.db().unwrap().execute_batch(sql).unwrap();
    let full = "CREATE TEMP TRIGGER full BEFORE INSERT ON settings
         WHEN NEW.key GLOB 'mandate.unclear.*' BEGIN SELECT RAISE(ABORT, 'disk full'); END";
    sql(&a, full);
    assert!(a.delete_mandate(id).is_err());
    let renamed = input(first_account(&a), "M-2");
    assert!(a.save_mandate(Some(id), renamed).is_err());
    assert!(by_ref(&a, "M-IMP").is_some() && by_ref(&a, "M-2").is_none());
    sql(&a, "DROP TRIGGER full");
    a.delete_mandate(id).unwrap();
    tick();
    edit_note(&b, "M-IMP");
    for (into, from) in [(&a, &b), (&b, &a)] {
        sql(into, full);
        let aborted = into.merge_other_vault(from.file_path(), vec![5u8; 32]);
        assert!(aborted.is_err());
        sql(into, "DROP TRIGGER full");
    }
    assert!(by_ref(&a, "M-IMP").is_none(), "not without its marker");
    for _ in 0..2 {
        merge(&a, &b);
        merge(&b, &a);
        let paths = [a.file_path(), b.file_path()];
        drop((a, b));
        [a, b] = paths.map(|path| Vault::open(path, vec![5u8; 32]).unwrap());
        assert_eq!(unclear(&a).as_ref(), Some(&due));
        assert_eq!(unclear(&b).as_ref(), Some(&due));
    }
}

#[test]
fn a_mandate_entered_again_has_no_unclear_collection() {
    let ([(a, _da), (b, _db), (c, _dc)], id, _) = unclear_mandate();
    a.delete_mandate(id).unwrap();
    enter_again(&a, "M-IMP");
    for (into, from) in [(&b, &a), (&a, &b), (&c, &b), (&a, &c)] {
        merge(into, from);
        assert_eq!(unclear(into), None);
    }
}

#[test]
fn renaming_the_reference_does_not_leave_the_old_one_behind() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let acc_a = first_account(&a);
    let m = a.save_mandate(None, input(acc_a, "M-OLD")).unwrap();
    merge(&b, &a);
    tick();
    a.save_mandate(Some(m.id), input(acc_a, "M-NEW")).unwrap();
    merge(&b, &a);
    assert!(by_ref(&b, "M-OLD").is_none());
    assert!(by_ref(&b, "M-NEW").is_some());
}

#[test]
fn merge_creditor_id_newest_wins_and_a_removal_travels() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let (acc_a, acc_b) = (first_account(&a), first_account(&b));
    tick();
    a.set_creditor_id(acc_a, "DE98ZZZ09999999999".into())
        .unwrap();
    merge(&b, &a);
    assert_eq!(b.creditor_id(acc_b).unwrap(), "DE98ZZZ09999999999");
    tick();
    a.set_creditor_id(acc_a, String::new()).unwrap();
    merge(&b, &a);
    assert_eq!(b.creditor_id(acc_b).unwrap(), "");
    assert_eq!(b.suggested_creditor_id().unwrap(), "");
}

#[test]
fn merge_keeps_the_later_acknowledgement_of_returns() {
    let (a, _da) = vault();
    let (b, _db) = vault();
    let acc_a = first_account(&a);
    let m = a.save_mandate(None, input(acc_a, "M-1")).unwrap();
    merge(&b, &a);
    a.db()
        .unwrap()
        .execute(
            "UPDATE mandates SET returns_ack = '2026-10-05' WHERE id = ?1",
            [m.id],
        )
        .unwrap();
    merge(&b, &a);
    let on_b = by_ref(&b, "M-1").unwrap();
    let ack: String = b
        .db()
        .unwrap()
        .query_row(
            "SELECT returns_ack FROM mandates WHERE id = ?1",
            [on_b.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ack, "2026-10-05");
}

#[test]
fn active_mandates_are_counted_over_all_accounts() {
    let (v, _dir) = vault();
    let acc = v.list_accounts().unwrap()[0].id;
    assert_eq!(v.count_active_mandates().unwrap(), 0);
    v.save_mandate(None, input(acc, "M-1")).unwrap();
    let off = v.save_mandate(None, input(acc, "M-2")).unwrap();
    assert_eq!(v.count_active_mandates().unwrap(), 2);
    let mut changed = input(acc, "M-2");
    changed.active = false;
    v.save_mandate(Some(off.id), changed).unwrap();
    assert_eq!(v.count_active_mandates().unwrap(), 1);
}
