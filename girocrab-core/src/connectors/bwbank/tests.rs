use super::*;

// Invented entries in the shape of the portal's API; no real data.
fn booking(card: &str, bought: Value, booked: Value, text: &str, betrag: Value) -> Value {
    json!({ "kaufdatum": bought, "buchungsTag": booked, "kreditkartennummer": card,
            "verwendungszweck": text, "betrag": betrag, "betragWaehrung": "EUR" })
}

const REF: &str = "bwbank-kso:4999 XXXX XXXX 0001";

#[test]
fn login_takes_only_a_16_digit_card_number() {
    assert_eq!(
        card_number("4999 1234 5678 0001"),
        Some(4_999_123_456_780_001)
    );
    assert_eq!(card_number("4999123456780001"), Some(4_999_123_456_780_001));
    assert_eq!(card_number("499912345678000"), None);
    assert_eq!(card_number("4999-1234-5678-0001"), None);
    assert_eq!(card_number(""), None);
}

#[test]
fn days_come_as_iso_german_or_epoch_milliseconds() {
    assert_eq!(day(&json!("2026-11-19")).as_deref(), Some("2026-11-19"));
    assert_eq!(
        day(&json!("2026-11-19T00:00:00")).as_deref(),
        Some("2026-11-19")
    );
    assert_eq!(day(&json!("19.11.2026")).as_deref(), Some("2026-11-19"));
    // noon UTC: the same calendar day in every time zone the tests run in
    assert_eq!(
        day(&json!(1_795_089_600_000_i64)).as_deref(),
        Some("2026-11-19")
    );
    assert_eq!(day(&json!("")), None);
    assert_eq!(day(&Value::Null), None);
}

#[test]
fn booking_keeps_sign_dates_and_text() {
    let b = parse_booking(
        REF,
        &booking(
            "4999 XXXX XXXX 0001",
            json!("2026-11-11"),
            json!("2026-11-12"),
            "BEISPIEL  SHOP   BERLIN",
            json!(-23.4),
        ),
    )
    .unwrap();
    assert_eq!(b.account_ref, REF);
    assert_eq!(b.booking_date, "2026-11-12");
    assert_eq!(b.value_date, "2026-11-11");
    assert_eq!(b.amount_cents, -2340);
    assert_eq!(b.currency, "EUR");
    assert_eq!(b.purpose, "BEISPIEL SHOP BERLIN");
    assert_eq!(b.counterparty, "BEISPIEL SHOP BERLIN");
    // no bank id: the vault derives one from the content
    assert!(b.external_id.is_empty());

    // a credit (payment of the bill, refund) stays positive
    let credit = parse_booking(
        REF,
        &booking(
            "",
            json!("2026-11-02"),
            json!("2026-11-02"),
            "GUTSCHRIFT",
            json!(67),
        ),
    )
    .unwrap();
    assert_eq!(credit.amount_cents, 6700);
}

#[test]
fn booking_without_day_or_amount_is_refused() {
    let no_day = booking("", Value::Null, Value::Null, "X", json!(-1));
    assert!(parse_booking(REF, &no_day).is_none());
    let no_amount = booking(
        "",
        json!("2026-11-02"),
        json!("2026-11-02"),
        "X",
        Value::Null,
    );
    assert!(parse_booking(REF, &no_amount).is_none());
    // a missing purchase day falls back to the booking day
    let b = parse_booking(
        REF,
        &booking("", Value::Null, json!("2026-11-02"), "X", json!("-5,00")),
    )
    .unwrap();
    assert_eq!(
        (b.value_date.as_str(), b.amount_cents),
        ("2026-11-02", -500)
    );
}

#[test]
fn card_list_keeps_partner_cards_under_their_main_card() {
    let list = json!([
        { "id": 7, "kreditkartennummer": "4999 XXXX XXXX 0001",
          "unterkarten": [{ "id": 8, "kreditkartennummer": "4999 XXXX XXXX 0002" }] },
        { "id": 9, "kreditkartennummer": "" }
    ]);
    let cards = cards(&list).unwrap();
    assert_eq!(cards.len(), 1, "a card without a number is skipped");
    assert_eq!(cards[0].number, "4999 XXXX XXXX 0001");
    assert_eq!(cards[0].id, json!(7));
    assert_eq!(
        cards[0].partners,
        vec![(json!(8), "4999 XXXX XXXX 0002".to_string())]
    );
    assert!(super::cards(&json!({})).is_none());
}

#[test]
fn partner_bookings_listed_under_the_main_card_are_not_doubled() {
    let main = "4999 XXXX XXXX 0001";
    let partner = "4999 XXXX XXXX 0002";
    let known = vec![main.to_string(), partner.to_string()];
    let d = json!("2026-11-12");
    let items = vec![
        // two identical purchases on one day are two bookings
        booking(main, d.clone(), d.clone(), "A", json!(-76)),
        booking(main, d.clone(), d.clone(), "A", json!(-76)),
        booking(partner, d.clone(), d.clone(), "B", json!(-15)),
        booking("", d.clone(), d.clone(), "C", json!(-1)),
    ];
    let texts = |queried: &str| -> Vec<String> {
        own_bookings(&items, queried, &known)
            .map(|t| t["verwendungszweck"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(texts(main), ["A", "A", "C"]);
    assert_eq!(texts(partner), ["B", "C"]);
}

#[test]
fn error_text_reads_the_portal_message() {
    let v = json!({ "messages": { "errors": [{ "key": "x", "text": "PIN falsch." }] } });
    assert_eq!(error_text(&v).as_deref(), Some("PIN falsch."));
    assert_eq!(
        error_text(&json!({ "status": 400, "detail": "Ungültig" })).as_deref(),
        Some("Ungültig")
    );
    assert_eq!(error_text(&json!({})), None);
    assert_eq!(error_text(&Value::Null), None);
}
