use super::parse_hikaz;
use crate::depot_debug::captured;

const ACCOUNT: &str = "example-account";
const INPUT: &str = ":20:PRIVATE\r\n:25:52090000/0012345678\r\n\
    :61:broken\r\n:86:105?00NEVER\r\n\
    :61:2501011231DR7,43NDDTNONREF//BANK456\r\n:86:105?00OVERWRITE?20Secret?32Store\r\n\
    :61:241231CR7,43NTRFNONREF\r\n\
    :61:2412311231RCR7,43NTRFCLIENT789\r\n:86:\r\n\
    :61:2412311231RDR7,43NTRFNOTPROVIDED\r\n\
    :61:241231D8,04NTRF\r\n\
    :61:241231D8,04NTRF\r\n\
    :61:2412310101C7,43NTRFNONREF\r\n\
    :61:241231D7.43NTRFNONREF\r\n:86:Secret\r\n";

#[test]
fn probe_matches_the_parsed_booking_day_and_both_signs_without_exposing_values() {
    let log = captured(|| {
        let (txs, stmt) = parse_hikaz(INPUT, ACCOUNT, "EUR", Some(ACCOUNT), || {
            Some("2024-12-31:743,804,902".into())
        });
        assert!(stmt.unreadable);
        assert_eq!(txs.len(), 7);
        assert_eq!(txs[0].booking_text, "OVERWRITE");
        assert_eq!(txs[0].booking_date, "2024-12-31");
        assert_eq!(txs[0].value_date, "2025-01-01");
        assert_eq!(txs[6].booking_date, "2025-01-01");
        let (ordinary, _) = super::mt940::parse(INPUT, ACCOUNT, "EUR");
        assert_eq!(ordinary.len(), txs.len());
        for (a, b) in ordinary.iter().zip(&txs) {
            assert_eq!(a.amount_cents, b.amount_cents);
            assert_eq!(a.external_id, b.external_id);
            assert_eq!(a.booking_text, b.booking_text);
        }
    });
    // :86: may replace the displayed text. The reference type comes from :61:.
    assert_eq!(
        log,
        [
            "fints HIKAZ probe=1 entries=4 1x[C ref=NONREF details=no sign=positive] \
             1x[D ref=NONREF details=yes sign=negative] 1x[RC ref=set details=yes sign=negative] \
             1x[RD ref=NOTPROVIDED details=no sign=positive]",
            "fints HIKAZ probe=2 entries=2 2x[D ref=none details=no sign=negative]",
            "fints HIKAZ probe=3 entries=0",
        ]
    );
}

#[test]
fn probe_is_opt_in_and_limited_to_the_selected_euro_account() {
    let never = || panic!("must not read the probe");
    if std::env::var(crate::depot_debug::ENV).is_err() {
        parse_hikaz(INPUT, ACCOUNT, "EUR", Some(ACCOUNT), never);
    }
    let log = captured(|| {
        parse_hikaz(INPUT, ACCOUNT, "EUR", None, never);
        parse_hikaz(INPUT, ACCOUNT, "EUR", Some("other"), never);
        parse_hikaz(INPUT, "", "EUR", Some(""), never);
        parse_hikaz(INPUT, ACCOUNT, "USD", Some(ACCOUNT), never);
        parse_hikaz(INPUT, ACCOUNT, "EUR", Some(ACCOUNT), || None);
    });
    assert!(log.is_empty());
}

#[test]
fn malformed_probe_never_falls_back_to_matching_everything() {
    for spec in [
        "",
        "2024-02-31:743",
        "2024-12-31x:743",
        "2024-12-31:",
        "2024-12-31:743,bad",
        "2024-12-31:-743",
        "2024-12-31:7.43",
        "2024-12-31:0",
        "2024-12-31:743,743",
        "2024-12-31:743,",
        "2024-12-31:18446744073709551616",
        "2024-12-31:1,2,3,4,5,6,7,8,9",
    ] {
        let log = captured(|| {
            let (txs, _) = parse_hikaz(INPUT, ACCOUNT, "EUR", Some(ACCOUNT), || Some(spec.into()));
            assert_eq!(txs.len(), 7);
        });
        assert_eq!(log, ["fints HIKAZ probe=invalid"]);
    }
}
